//! Product data onto the model's elements (`bim.products`, Q6136).
//!
//! Once the model's objects are made and the submittals are on them (`bim.submittals`), each
//! device, fixture and piece of equipment gets a `product` record: what the specifications require
//! for its kind (approved makers and whether others may be offered, rating, configuration,
//! colour, features: each with its section and page), what a submittal approved for it (maker,
//! catalog number and which submittal; or that no submittal covers its kind), and what that
//! resolves to. Kinds no section and no submittal speak for are listed with why.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet};

use cadaddy_doc::Handle;
use cadaddy_doc::props::{self, Prop, Source, SourceKind};
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

const CMD: &str = "bim.products";
/// Specification PDFs read in one call.
const MAX_SPEC_FILES: usize = 400;
/// Elements given a record, at most.
const MAX_ELEMENTS: usize = 500_000;
/// Requirements kept from one section.
const MAX_REQUIREMENTS: usize = 400;
/// Pages read of a file holding many sections (a project manual), at most.
const MAX_BOOK_PAGES: u32 = 3_000;
/// Divisions pointing to drawing sheets kept from the specifications, at most.
const MAX_POINTERS: usize = 200;
/// A section title printed under its header is no longer than this.
const MAX_TITLE_CHARS: usize = 120;
/// Pages read of a file to tell whether it is a specification.
const SNIFF_PAGES: u32 = 12;
/// Files opened to tell whether they are specifications, at most (a job's search).
const MAX_SNIFFED: usize = 40;
/// Bigger files aren't opened to tell what they are (drawings; a manual is named or smaller).
const MAX_SNIFF_BYTES: u64 = 64 * 1024 * 1024;
/// Folder entries a job's search looks at, at most.
const MAX_SEARCHED: usize = 5_000;
/// The biggest page a book is printed on, inches (short side, long side): legal paper with a
/// margin (letter and A4 fit; a drawing sheet, even a half-size one, doesn't).
const BOOK_PAGE_MAX_IN: (f64, f64) = (9.5, 14.5);
/// A folder holding more entries than this is no project's folder (a downloads or temporary
/// folder): the search beside a folder in it goes by the names beside it only.
const MAX_BESIDE: usize = 60;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new(CMD, "Apply Product Data", run)
        .params("{specs: [path] (specification section PDFs or text, a project manual, or folders of them, searched below), sections?: [\"26 27 26\"…] (only these), submittals?: [path] (the plumbing submittals, files or folders; default the job's), plumbing?: bool (default true: the plumbing fixtures' records first), sheets?: [{number, file, page}] (where the print set's sheets are: a division the manual points to a drawing sheet for, `DIVISION 26 -- ELECTRICAL` over `Refer Sheet E4.1`, is read from that sheet's page as its specification)} → {sections: [{section, file, requirements}] (those with products), sections_read: [\"26 27 26 WIRING DEVICES\"…] (every section read: a project manual's sections of every division, by their SECTION headings, and each pointed sheet as `26 ELECTRICAL (sheet E4.1)`), product_sections: n (those of the product divisions, or the ones asked for, read for products), division_sheets: [{division, title, sheet, read, requirements?, why?}] (the manual's divisions that point to drawing sheets), files: n, requirements: n, elements: n, by_kind: {kind: {elements, with_spec, with_submittal}}, no_product_data: {kind: why}, unread: [{file, error}], plumbing: {schedule: {sheet, rows, headers, rough_in_rows}, submittals: [{file, revision, reviewed, items, approved, sent_back, catalogs}], fixtures, elements, with_product, no_product_data, no_product_data_by_tag: {tag: {elements, why}}, maker_from, catalog_from, rough_in_from, water_derived, powered, connection_boxes, connections_by, conflicts, conflicts_by_topic, types}}: first each plumbing fixture and piece of plumbing equipment gets its product from the documents, each field with its source: the plumbing fixture schedule's row (fixture, maker, model, description, remarks, parts; connection sizes from its columns, else the rough-in table by the fixture's name), the latest plumbing submittal not sent back (its product list's maker and description, the review letter's response, the cut sheet's catalog number and electrical data), then the Division 22 makers; where they disagree the submittal is kept, the schedule's value beside it (design_manufacturer, design_catalog) and a conflict review item raised; one with no document data says why (product_gap); a powered one (pump; sensor, line-voltage or power-burner by its documents; rules data) gets its electrical_connection and an equipment connection box in the spec for the electrical takeoff; water on a level whose water lines are proposed is marked derived. Then each device, fixture and equipment element gets a `product` record (JSON text) {required (spec: makers, substitution, rating, configuration, colour, features; section + page), approved (submittal maker/catalog + which, or \"no submittal for this kind\"), resolved}, and its approved_makers, color, configuration, rating and required_features as properties with their sources; a person's values stay")
        .menu(&["Tools", "Building", "Apply Product Data"])]
}

/// What a specification section requires of one product.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Requirement {
    /// The element kind it is for (`receptacle`, `gfci_receptacle`, `switch`, `ptac`…).
    pub kind: String,
    /// The product as the section names it (`TOGGLE SWITCHES: Switches, 120/277 V, 20 A: Three Way`).
    pub product: String,
    /// `26 27 26 WIRING DEVICES`.
    pub section: String,
    /// Where in the section (`262726 - 2`, the page's footer; else the file's page).
    pub page: String,
    pub makers: Vec<String>,
    /// Whether others may be offered (`listed makers only`, `listed makers or equal`).
    pub substitution: String,
    pub rating: Option<String>,
    pub config: Option<String>,
    pub features: Vec<String>,
    pub color: Option<String>,
    /// The colour rule as printed (`white unless otherwise indicated or required by NFPA 70`).
    pub color_rule: Option<String>,
}

/// A heading's level in a section's outline: `2.2`, `A.`, `1.`, `a.`, `1)`.
fn outline_level(line: &str) -> Option<(usize, &str)> {
    let t = line.trim();
    let (head, rest) = t.split_once(char::is_whitespace)?;
    let rest = rest.trim();
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let level = if let Some((a, b)) = head.split_once('.').filter(|(a, b)| digits(a) && digits(b)) {
        let _ = (a, b);
        0
    } else if let Some(x) = head.strip_suffix('.') {
        if x.len() == 1 && x.chars().all(|c| c.is_ascii_uppercase()) {
            1
        } else if digits(x) && x.len() <= 2 {
            2
        } else if x.len() == 1 && x.chars().all(|c| c.is_ascii_lowercase()) {
            3
        } else {
            return None;
        }
    } else if head.strip_suffix(')').is_some_and(|x| digits(x) && x.len() <= 2) {
        4
    } else {
        return None;
    };
    Some((level, rest))
}

/// `125 V, 20 A` (or `120/277 V, 20 A`) in a text.
fn rating_in(t: &str) -> Option<String> {
    let u = t.to_ascii_uppercase();
    let words: Vec<&str> = u.split([',', ';', ':']).map(str::trim).collect();
    let volts = words.iter().position(|w| w.ends_with(" V") && w.trim_end_matches(" V").chars().all(|c| c.is_ascii_digit() || c == '/'))?;
    let amps = words.get(volts + 1).filter(|w| w.ends_with(" A") && w.trim_end_matches(" A").chars().all(|c| c.is_ascii_digit()))?;
    Some(format!("{}, {}", words.get(volts)?, amps))
}

/// The features a product's text requires.
fn features_in(t: &str) -> Vec<String> {
    let u = t.to_ascii_uppercase();
    let mut out = Vec::new();
    for (key, name) in [
        ("TAMPER-RESISTANT", "tamper-resistant"),
        ("TAMPER RESISTANT", "tamper-resistant"),
        ("WEATHER-RESISTANT", "weather-resistant"),
        ("GFCI", "GFCI"),
        ("GROUND-FAULT", "GFCI"),
        ("NON-FEED-THROUGH", "non-feed-through"),
        ("LED-LIGHTED", "lighted handle"),
        ("USB", "USB"),
        ("DUAL TECHNOLOGY", "dual technology"),
        ("PASSIVE INFRARED", "passive infrared"),
        ("DIMMER", "dimmer"),
    ] {
        if u.contains(key) && !out.iter().any(|o: &String| o == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// A product's configuration from its name (`duplex`, `three way`…).
fn config_in(t: &str) -> Option<String> {
    let u = t.to_ascii_uppercase();
    [
        ("THREE WAY", "three way"),
        ("3-WAY", "three way"),
        ("FOUR WAY", "four way"),
        ("TWO POLE", "two pole"),
        ("SINGLE POLE", "single pole"),
        ("QUAD", "quad"),
        ("DUPLEX", "duplex"),
        ("SIMPLEX", "simplex"),
        ("SINGLE RECEPTACLE", "single"),
    ]
    .iter()
    .find(|(k, _)| u.contains(k))
    .map(|(_, v)| (*v).to_string())
}

/// The element kind a specified product is for, from its name (its article's and its own).
pub(crate) fn kind_of_product(name: &str) -> Option<&'static str> {
    let u = name.to_ascii_uppercase();
    let has = |w: &str| u.contains(w);
    // A short word whole (or its plural): `LED` is no part of `COUPLED`, `TUB` of `TUBING`.
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let word = |w: &str| words.iter().any(|x| *x == w || x.strip_suffix('S') == Some(w));
    Some(if has("GFCI") && has("RECEPTACLE") {
        "gfci_receptacle"
    } else if has("RECEPTACLE") {
        "receptacle"
    } else if has("SENSOR") || has("OCCUPANCY") {
        "occupancy_sensor"
    } else if has("DIMMER") {
        "dimmer"
    } else if has("SWITCH") && !has("ENCLOSED") && !has("DISCONNECT") && !has("TRANSFER") {
        "switch"
    } else if has("WALL PLATE") || has("COVER PLATE") {
        "wall_plate"
    } else if has("PACKAGED TERMINAL") || has("PTAC") {
        "ptac"
    } else if has("POWER VENTILATOR") || has("EXHAUST FAN") || has("CEILING-MOUNTED VENTILATOR") || has("CEILING MOUNTED VENTILATOR") {
        "exhaust_fan"
    } else if has("REGISTER") || has("GRILLE") {
        "grille"
    } else if has("DIFFUSER") {
        "diffuser"
    } else if has("WATER CLOSET") || has("TOILET") {
        "water_closet"
    } else if has("LAVATOR") {
        "lavatory"
    } else if word("SINK") {
        "sink"
    } else if has("SHOWER") || has("BATHTUB") || word("TUB") {
        "shower"
    } else if has("SMOKE") {
        "smoke_detector"
    } else if has("HEAT DETECTOR") {
        "heat_detector"
    } else if has("NOTIFICATION") || has("HORN") || has("STROBE") {
        "fire_alarm_notification"
    } else if has("PANELBOARD") {
        "panel"
    } else if has("LUMINAIRE") || word("LED") || has("LIGHTING FIXTURE") {
        "luminaire"
    } else if has("WATER HEATER") {
        "water_heater"
    } else {
        return None;
    })
}

/// The section's number and title from its header (`SECTION 262726 - WIRING DEVICES`).
fn section_header(line: &str) -> Option<String> {
    // `SECTION26 2726`: a PDF's lettering may lose the space after the word.
    let rest = line.trim().strip_prefix("SECTION")?;
    if !rest.starts_with(|c: char| c.is_whitespace() || c.is_ascii_digit()) {
        return None;
    }
    let rest = rest.trim_start();
    let (num, title) = rest.split_once(" - ").unwrap_or((rest, ""));
    let digits: String = num.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
    let main: String = digits.chars().take_while(char::is_ascii_digit).collect();
    if main.len() != 6 {
        return None;
    }
    let tail = digits.get(6..).unwrap_or("");
    Some(format!("{} {} {}{tail} {}", &main[..2], &main[2..4], &main[4..6], title.trim()).trim().to_string())
}

/// A specification text's sections in order: each one's number and title (as
/// [`section_header`] gives it) and its lines. A project manual holds hundreds; a section file
/// one. The text before the first header (a cover, the contents) is no section; a header printed
/// again (a page header) goes on with its section.
pub(crate) fn split_sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    // A page break seen before a header: it goes with the section the header starts.
    let mut pending = String::new();
    // The last section's header gave no title (`SECTION 09 9123` over `INTERIOR
    // PAINTING`): its next line is the title.
    let mut untitled = false;
    let num = |s: &str| s.split(' ').take(3).collect::<Vec<_>>().join(" ");
    for line in text.lines() {
        if line.trim_start().starts_with("--- page ") {
            pending.push_str(line);
            pending.push('\n');
            continue;
        }
        if let Some(sec) = section_header(line.trim()) {
            if out.last().is_none_or(|(cur, _)| num(cur) != num(&sec)) {
                untitled = sec.split(' ').count() <= 3;
                out.push((sec, std::mem::take(&mut pending)));
            }
        } else if untitled && !line.trim().is_empty() {
            untitled = false;
            if let Some((cur, _)) = out.last_mut()
                && let Some(title) = section_title_line(line)
            {
                cur.push(' ');
                cur.push_str(&title);
            }
        }
        if let Some((_, body)) = out.last_mut() {
            body.push_str(&pending);
            pending.clear();
            body.push_str(line);
            body.push('\n');
        } else {
            pending.clear();
        }
    }
    out
}

/// A section's title printed on the line under its header: capital letters (a title), not the
/// section's first article (`PART 1 GENERAL`) nor a sentence.
fn section_title_line(line: &str) -> Option<String> {
    let t = line.trim();
    let up = t.to_ascii_uppercase();
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    (letters >= 3 && t == up && t.chars().count() <= MAX_TITLE_CHARS && !up.starts_with("PART ") && !up.starts_with("SECTION "))
        .then(|| t.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// A division of a project manual that points to a drawing sheet for its specification
/// (`DIVISION 26 -- ELECTRICAL` over `A. Refer Sheet E4.1 for Electrical Specifications`): the
/// sheet is that division's specification, read as such and not as a plan.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DivisionSheet {
    /// `26`.
    pub division: String,
    /// `ELECTRICAL`, as the manual titles the division.
    pub title: String,
    /// The sheet number as printed (`E4.1`, `EL-4.1`).
    pub sheet: String,
}

/// A division heading (`DIVISION 26 -- ELECTRICAL`, `2.19 DIVISION 26 - ELECTRICAL`,
/// `DIVISION 23: HVAC`): its two-digit number and title. Only a heading in capitals (a sentence
/// that names a division is no heading), after at most an outline number.
fn division_heading(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let at = t.find("DIVISION ")?;
    let before = t.get(..at)?.trim();
    // At most an outline number before it (`2.19`, `A.`).
    let outline = before.chars().count() <= 6 && !before.contains(' ') && (before.ends_with('.') || before.chars().any(|c| c.is_ascii_digit()));
    if !before.is_empty() && !outline {
        return None;
    }
    let rest = t.get(at + "DIVISION ".len()..)?.trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let title = rest.get(digits.len()..)?.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | '—' | ':' | '.'));
    if title.chars().any(|c| c.is_lowercase()) {
        return None;
    }
    Some((format!("{digits:0>2}"), title.trim().to_string()))
}

/// The sheets a line points to (`Refer Sheet E4.1 for Electrical Specifications`, `See Sheets
/// ME-4.1 and ME-4.2`): a pointing word and a sheet word (rules data `specs.sheet_pointer_words`,
/// `specs.sheet_words`), then the sheet numbers after it.
fn pointed_sheets(line: &str) -> Vec<String> {
    let up = line.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|w| !w.is_empty()).collect();
    let is_word = |w: &str, list: &[&str]| list.iter().any(|x| w.trim_matches(|c: char| !c.is_ascii_alphanumeric()) == *x);
    if !words.iter().any(|w| is_word(w, cadaddy_mepfix::wordrules::words("specs.sheet_pointer_words"))) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let sheet_words = cadaddy_mepfix::wordrules::words("specs.sheet_words");
    let mut i = 0usize;
    while i < words.len() {
        let w = words.get(i).copied().unwrap_or_default();
        i += 1;
        if !is_word(w, sheet_words) {
            continue;
        }
        // The numbers after it: `E4.1`, `EL-4.1, EL-4.2 and EL-4.3`.
        while let Some(next) = words.get(i).copied() {
            let n = next.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.').trim_end_matches('.');
            if cadaddy_mepfix::sheet_facts::is_sheet_number(n) {
                if !out.iter().any(|o| o == n) {
                    out.push(n.to_string());
                }
            } else if !matches!(n, "AND" | "&" | "THROUGH" | "THRU" | "TO") {
                break;
            }
            i += 1;
        }
    }
    out.truncate(20);
    out
}

/// The divisions of a project manual's text that point to drawing sheets for their
/// specification: each division heading with the sheets the lines under it name (up to its next
/// heading, a few lines at most).
pub(crate) fn division_sheets(text: &str) -> Vec<DivisionSheet> {
    let mut out: Vec<DivisionSheet> = Vec::new();
    let mut open: Option<(String, String, usize)> = None;
    for line in text.lines() {
        if line.trim_start().starts_with("--- page ") {
            continue;
        }
        if let Some((division, title)) = division_heading(line) {
            open = Some((division, title, 0));
            continue;
        }
        let Some((division, title, seen)) = open.as_mut() else { continue };
        *seen += 1;
        if *seen > 6 {
            open = None;
            continue;
        }
        for sheet in pointed_sheets(line) {
            if out.len() < MAX_POINTERS && !out.iter().any(|d| d.division == *division && d.sheet == sheet) {
                out.push(DivisionSheet { division: division.clone(), title: title.clone(), sheet });
            }
        }
    }
    out
}

/// A specification file's text: a PDF's pages (all of a book's: a project manual), else the file
/// as text.
fn spec_text(f: &str, pages: u32) -> std::result::Result<String, String> {
    if f.to_ascii_lowercase().ends_with(".pdf") {
        crate::readfile::read(f).map_err(|e| e.to_string()).and_then(|b| super::spec_import::pdf_text_pages(&b, f, pages).map_err(|e| e.to_string()))
    } else {
        crate::readfile::read(f).map_err(|e| e.to_string()).and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))
    }
}

/// The divisions of the specifications under `paths` (a project manual's) that point to drawing
/// sheets for their specification ([`division_sheets`]).
pub(crate) fn manual_division_sheets(paths: &[String]) -> Vec<DivisionSheet> {
    let mut out: Vec<DivisionSheet> = Vec::new();
    for f in spec_files(paths, &[]) {
        let name = std::path::Path::new(&f).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        // A file named for one section is no manual.
        if section_of_name(&name).is_some() {
            continue;
        }
        if let Ok(text) = spec_text(&f, MAX_BOOK_PAGES) {
            for d in division_sheets(&text) {
                if !out.contains(&d) && out.len() < MAX_POINTERS {
                    out.push(d);
                }
            }
        }
    }
    out
}

/// A drawing sheet's page read as specification text: the page's lettering in reading order
/// (a PDF's page `page`; a text file whole).
fn sheet_spec_text(file: &str, page: u32) -> std::result::Result<String, String> {
    if file.to_ascii_lowercase().ends_with(".pdf") {
        crate::readfile::read(file)
            .map_err(|e| e.to_string())
            .and_then(|b| super::spec_import::pdf_page_text(&b, file, page).map_err(|e| e.to_string()))
    } else {
        spec_text(file, 1)
    }
}

/// Whether a file or folder name says it is a specification or a project manual: a word that
/// starts `spec` (`03_Specifications`, `Spec Book`, `ProjectSpecs`; not `Inspection`), or
/// `project manual`.
pub(crate) fn names_a_spec(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    let up = name.to_uppercase();
    if up.contains("PROJECT MANUAL") || up.contains("PROJECT_MANUAL") || up.contains("PROJECTMANUAL") {
        return true;
    }
    (0..chars.len()).any(|i| {
        let word = chars.get(i..i + 4).is_some_and(|w| w.iter().collect::<String>().eq_ignore_ascii_case("spec"));
        let starts = match i.checked_sub(1).and_then(|j| chars.get(j)) {
            None => true,
            Some(prev) if !prev.is_alphabetic() => true,
            // `ProjectSpecs`: a capital after a small letter starts a word.
            Some(prev) => prev.is_lowercase() && chars.get(i).is_some_and(|c| c.is_uppercase()),
        };
        word && starts
    })
}

/// A file name's section number when it starts with one (`26 27 26 - Wiring Devices.pdf`,
/// `262726.pdf`, `26-27-26`, `26 2726` → `26 27 26`): six digits in a section number's own
/// grouping (2+2+2, 2+4, 4+2 or 6, one space, dash, dot or underscore between groups), not run on
/// into more digits. A date or a project number before a name (`20230915_…`, `123-45-6789-…`)
/// is no section number (Q6681: such a project manual was taken for a section of Division 20 or
/// 73 and never read).
fn section_of_name(name: &str) -> Option<String> {
    let chars: Vec<char> = name.chars().take(16).collect();
    let mut groups: Vec<usize> = Vec::new();
    let mut digits = String::new();
    let mut i = 0usize;
    loop {
        let run: String = chars.get(i..).unwrap_or_default().iter().take_while(|c| c.is_ascii_digit()).collect();
        if run.is_empty() {
            return None;
        }
        i += run.len();
        groups.push(run.len());
        digits.push_str(&run);
        if digits.len() >= 6 {
            break;
        }
        // One separator, then the next group.
        match chars.get(i) {
            Some(' ' | '-' | '.' | '_') if chars.get(i + 1).is_some_and(char::is_ascii_digit) => i += 1,
            _ => return None,
        }
    }
    let grouped = matches!(groups.as_slice(), [6] | [2, 2, 2] | [2, 4] | [4, 2]);
    (grouped && digits.len() == 6).then(|| format!("{} {} {}", &digits[..2], &digits[2..4], &digits[4..6]))
}

/// The kind of document a file's name says it is when that is not a specification
/// (calculations, a geotechnical report, energy compliance: `specs.other_documents`), the word
/// that says so.
fn names_other_document(name: &str) -> Option<&'static str> {
    let up = name.to_uppercase();
    cadaddy_mepfix::wordrules::words("specs.other_documents").iter().copied().find(|w| {
        let w = w.to_uppercase();
        up.match_indices(&w).any(|(at, _)| up.get(..at).and_then(|b| b.chars().next_back()).is_none_or(|c| !c.is_alphabetic()))
    })
}

/// A file's first pages as text, to tell whether it reads as a specification: a PDF's first
/// [`SNIFF_PAGES`] (none for a PDF whose first page is a drawing sheet's size), a text file's
/// first 256 KiB. None: too big or unreadable.
fn sniff_text(c: &std::path::Path) -> Option<String> {
    if std::fs::metadata(c).map_or(true, |m| m.len() > MAX_SNIFF_BYTES) {
        return None;
    }
    let bytes = crate::readfile::read(c).ok()?;
    if c.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) {
        // A drawing sheet is no page of a book: a PDF whose first page is bigger than one
        // (another print set beside the prints) is not imported page by page to be read
        // (Q6329: 40 such sheets took 5 s of a job that built nothing).
        if !book_sized(&bytes) {
            return Some(String::new());
        }
        Some(super::spec_import::pdf_text_pages(&bytes, &c.to_string_lossy(), SNIFF_PAGES).unwrap_or_default())
    } else {
        Some(String::from_utf8_lossy(bytes.get(..bytes.len().min(256 * 1024)).unwrap_or_default()).to_string())
    }
}

/// Whether a text reads as a specification: a CSI section header (`SECTION 26 05 19 - …`) with
/// its `PART 1`, or two sections' headers.
fn reads_as_spec(text: &str) -> bool {
    let mut headers: BTreeSet<String> = BTreeSet::new();
    let mut part1 = false;
    for line in text.lines().map(str::trim) {
        if let Some(h) = section_header(line) {
            headers.insert(h.split(' ').take(3).collect::<Vec<_>>().join(" "));
        }
        part1 |= line.to_ascii_uppercase().starts_with("PART 1");
    }
    headers.len() >= 2 || (part1 && !headers.is_empty())
}

/// Where a job's specifications were found when it was given none: the paths (folders or
/// files) and how each was told.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpecsFound {
    pub paths: Vec<String>,
    pub how: Vec<String>,
}

/// The project's specifications near a job's documents: in the prints folder and the folders
/// beside it, and beside the submittals' folder. A folder or file named like a specification or
/// project manual (`03_Specifications`, `Project Manual.pdf`; a folder over files named like
/// one elsewhere, an RFI's attachment); else, with `sniff`, the PDF and
/// text files there (not the prints themselves, nor the submittals) whose first pages carry CSI
/// section headers. Searched three folders down, capped; beside a folder that sits in a crowded
/// one (more than [`MAX_BESIDE`] entries: downloads, a temporary folder), by name only.
pub(crate) fn find_project_specs(prints: &str, submittals: &[String], sniff: bool) -> SpecsFound {
    use std::path::{Path, PathBuf};
    let is_doc = |p: &Path| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf") || x.eq_ignore_ascii_case("txt"));
    // A folder that is there (a path from another machine, `C:\\…` here, is none).
    let dir_of = |p: &Path| if p.is_dir() { Some(p.to_path_buf()) } else { p.parent().filter(|d| d.is_dir()).map(Path::to_path_buf) };
    let key = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let entries = |d: &Path| -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        v.sort();
        v
    };
    let prints_dir = dir_of(Path::new(prints.trim()));
    let sub_dirs: Vec<PathBuf> = submittals.iter().filter_map(|s| dir_of(Path::new(s.trim()))).collect();
    let sub_keys: Vec<PathBuf> = sub_dirs.iter().map(|d| key(d)).collect();
    let prints_key = prints_dir.as_deref().map(key);
    // (root, whether its own name counts, whether its files may be opened, how deep to go)
    let mut roots: Vec<(PathBuf, bool, bool, usize)> = Vec::new();
    if let Some(d) = &prints_dir {
        roots.push((d.clone(), false, false, 3));
    }
    for d in prints_dir.iter().chain(sub_dirs.iter()) {
        let Some(parent) = d.parent() else { continue };
        let me = key(d);
        let beside = entries(parent);
        let crowded = beside.len() > MAX_BESIDE;
        for e in beside.into_iter().take(MAX_SEARCHED) {
            if key(&e) != me {
                roots.push((e, true, !crowded, if crowded { 0 } else { 3 }));
            }
        }
    }
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut out = SpecsFound::default();
    // Named like a specification: folders (a project's specifications folder), and files.
    let (mut folders, mut files): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut looked = 0usize;
    // Folders and files to walk: (path, depth, its name counts, may it be opened, how deep).
    let mut stack: Vec<(PathBuf, usize, bool, bool, usize)> =
        roots.into_iter().rev().map(|(p, named, open, deep)| (p, 0, named, open, deep)).collect();
    while let Some((p, depth, named, open, deep)) = stack.pop() {
        looked += 1;
        if looked > MAX_SEARCHED || folders.len() + files.len() >= MAX_SPEC_FILES {
            break;
        }
        let k = key(&p);
        // The submittals are not the specification; the prints folder is walked once.
        if sub_keys.iter().any(|s| k.starts_with(s)) || (depth > 0 && prints_key.as_ref() == Some(&k)) || !seen.insert(k) {
            continue;
        }
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if named && names_a_spec(&name) {
            let has_docs = if p.is_dir() {
                let mut found = Vec::new();
                spec_walk(&p, &mut found, 0);
                found.iter().any(|f| is_doc(f))
            } else {
                is_doc(&p)
            };
            if has_docs {
                let to = if p.is_dir() { &mut folders } else { &mut files };
                to.push(p.to_string_lossy().to_string());
                continue;
            }
        }
        if p.is_dir() {
            if depth < deep {
                for e in entries(&p).into_iter().rev() {
                    stack.push((e, depth + 1, true, open, deep));
                }
            }
        } else if open && is_doc(&p) && candidates.len() < MAX_SNIFFED * 4 {
            candidates.push(p);
        }
    }
    // A specifications folder is the project's specification: files named like one elsewhere
    // (an RFI's attachment, a product's spec sheet) count only without one.
    let named = if folders.is_empty() { files } else { folders };
    if !named.is_empty() || !sniff {
        out.how = named.iter().map(|p| format!("{p}: named like a specification")).collect();
        out.paths = named;
        return out;
    }
    let mut opened = 0usize;
    for c in candidates {
        if opened >= MAX_SNIFFED {
            break;
        }
        let Some(text) = sniff_text(&c) else { continue };
        opened += 1;
        if reads_as_spec(&text) {
            out.paths.push(c.to_string_lossy().to_string());
            out.how.push(format!("{}: its pages carry CSI section headers", c.to_string_lossy()));
        }
    }
    out
}

/// Whether a PDF's first page is a book's page ([`BOOK_PAGE_MAX_IN`]), not a drawing sheet. Read
/// from its page box, nothing drawn; a PDF whose box doesn't read is given the benefit of the
/// doubt (its pages are read as before).
fn book_sized(bytes: &[u8]) -> bool {
    let Ok(sizes) = cadaddy_io::pdf_merge::page_sizes(bytes) else { return true };
    let Some(&(w, h)) = sizes.first() else { return true };
    let (short, long) = ((w.min(h)) / 72.0, (w.max(h)) / 72.0);
    !(short.is_finite() && long.is_finite()) || (short <= BOOK_PAGE_MAX_IN.0 && long <= BOOK_PAGE_MAX_IN.1)
}

/// Every file below `dir` (sorted, four folders down, capped).
fn spec_walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>, depth: usize) {
    if depth > 4 || out.len() >= MAX_SPEC_FILES * 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            spec_walk(&p, out, depth + 1);
        } else {
            out.push(p);
        }
    }
}

/// What a specification section's PART 2 requires of each product it lists makers for: one
/// requirement per product with a makers list, its kind from its name, its rating and features
/// from its own text or its article's, the section's device colour rule. `text`: the section's
/// lines (`--- page N of M ---` between pages); `file`: what to call it when it has no header.
pub(crate) fn read_spec_section(text: &str, file: &str) -> Vec<Requirement> {
    let mut out: Vec<Requirement> = Vec::new();
    let mut section = String::new();
    let mut page = String::new();
    let mut in_products = false;
    // The open headings: (level, text), the deepest last.
    let mut heads: Vec<(usize, String)> = Vec::new();
    // The article's whole text (for a rating said once for all its products).
    let mut article_text = String::new();
    let mut color: Option<(String, String)> = None;
    // A makers list being read: its requirement, the level of its items.
    let mut open: Option<(Requirement, usize)> = None;
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let close = |open: &mut Option<(Requirement, usize)>, out: &mut Vec<Requirement>| {
        if let Some((r, _)) = open.take().filter(|(r, _)| !r.makers.is_empty())
            && out.len() < MAX_REQUIREMENTS
        {
            out.push(r);
        }
    };
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines.get(i).copied().unwrap_or_default();
        i += 1;
        if line.starts_with("--- page ") {
            continue;
        }
        if let Some(sec) = section_header(line) {
            section = sec;
            continue;
        }
        // A page's footer (`WIRING DEVICES 262726 - 2`): where the next lines are.
        if let Some((_, tail)) = line.rsplit_once(' ')
            && tail.chars().all(|c| c.is_ascii_digit())
            && line.contains(" - ")
            && line
                .split(" - ")
                .next()
                .is_some_and(|h| h.split_whitespace().last().is_some_and(|w| w.len() >= 6 && w.chars().all(|c| c.is_ascii_digit() || c == '.')))
        {
            // The footer ends the page it is printed on: the next page is one more.
            let num = line.split(" - ").next().and_then(|h| h.split_whitespace().last()).unwrap_or("");
            page = format!("{num} - {}", tail.parse::<u32>().map_or(0, |p| p + 1));
            continue;
        }
        let up = line.to_ascii_uppercase();
        if up.starts_with("PART 2") {
            in_products = true;
            if page.is_empty() {
                page = format!("{} - ?", section.split(' ').take(3).collect::<String>());
            }
            continue;
        }
        if up.starts_with("PART 3") {
            close(&mut open, &mut out);
            in_products = false;
            continue;
        }
        if !in_products {
            continue;
        }
        let Some((level, rest)) = outline_level(line) else {
            // A line carried on (a wrapped list item or heading).
            if let Some((r, _)) = open.as_mut()
                && let Some(last) = r.makers.last_mut()
                && !up.contains("MANUFACTURERS")
            {
                last.push(' ');
                last.push_str(line.trim_end_matches('.'));
            } else if let Some((_, h)) = heads.last_mut() {
                h.push(' ');
                h.push_str(line);
            }
            article_text.push(' ');
            article_text.push_str(line);
            continue;
        };
        if let Some((r, item_level)) = open.as_mut() {
            if level == *item_level && !rest.to_ascii_uppercase().starts_with("MANUFACTURERS") {
                r.makers.push(rest.trim_end_matches('.').trim().to_string());
                continue;
            }
            close(&mut open, &mut out);
        }
        if level == 0 {
            article_text.clear();
        }
        heads.retain(|(l, _)| *l < level);
        heads.push((level, rest.to_string()));
        article_text.push(' ');
        article_text.push_str(rest);
        let rest_up = rest.to_ascii_uppercase();
        // The section's device colour.
        if rest_up.contains("DEVICE COLOR")
            || rest_up.contains("WIRING DEVICES CONNECTED TO NORMAL POWER")
            || (heads.iter().any(|(_, h)| h.to_ascii_uppercase().contains("FINISHES")) && rest_up.contains("COLOR"))
        {
            let mut said = rest.to_string();
            let mut j = i;
            while let Some(next) = lines.get(j).filter(|l| outline_level(l).is_none() && !l.starts_with("--- page")) {
                said.push(' ');
                said.push_str(next);
                j += 1;
            }
            let lower = said.to_ascii_lowercase();
            if let Some(c) = cadaddy_mepfix::wordrules::words("devices.color_words").iter().find(|c| lower.contains(*c)) {
                color = Some(((*c).to_string(), said.split_once(':').map_or(said.as_str(), |(_, r)| r).trim().to_string()));
            }
        }
        if rest_up.starts_with("MANUFACTURERS") {
            // Its product: the headings over it, its article's title first.
            let names: Vec<&str> = heads
                .iter()
                .filter(|(l, _)| *l < level)
                .map(|(_, h)| h.split(':').next().unwrap_or(h).trim())
                .filter(|h| !h.is_empty() && !h.to_ascii_uppercase().starts_with("GENERAL DESCRIPTION"))
                .collect();
            let product = names.join(": ");
            // Its own text: the headings' full text (a rating said by its paragraph).
            let own: String = heads.iter().filter(|(l, _)| *l < level).map(|(_, h)| h.as_str()).collect::<Vec<_>>().join(" ");
            let mut said = rest.to_string();
            let mut j = i;
            while let Some(next) = lines.get(j).filter(|l| outline_level(l).is_none() && !l.starts_with("--- page")) {
                said.push(' ');
                said.push_str(next);
                j += 1;
            }
            i = j;
            let said_up = said.to_ascii_uppercase();
            let substitution = if said_up.contains("NOT LIMITED TO") || said_up.contains("OR EQUAL") || said_up.contains("OR APPROVED EQUAL") {
                "listed makers or equal"
            } else if said_up.contains("ONE OF THE FOLLOWING") || said_up.contains("BY THE FOLLOWING") {
                "listed makers only (subject to compliance)"
            } else {
                "as listed"
            };
            // A plumbing section's products by the plumbing kinds' words too (rules data).
            let plumbing_section = section.trim_start().starts_with("22") || file.trim_start().starts_with("22");
            let Some(kind) = kind_of_product(&product)
                .map(str::to_string)
                .or_else(|| plumbing_section.then(|| super::plumbproducts::plumbing_kind(&product)).flatten())
            else {
                continue;
            };
            let item_level = if level >= 4 { 4 } else { level + 1 };
            // A list on the same line (`Manufacturers: Acuity; Wattstopper.`).
            let inline: Vec<String> = said
                .split_once(':')
                .map(|(_, r)| r)
                .filter(|r| !r.to_ascii_uppercase().contains("FOLLOWING") && !r.to_ascii_uppercase().contains("SUBJECT TO"))
                .map(|r| r.split(';').map(|m| m.trim().trim_end_matches('.').to_string()).filter(|m| !m.is_empty()).collect())
                .unwrap_or_default();
            open = Some((
                Requirement {
                    kind,
                    product,
                    section: if section.is_empty() { file.to_string() } else { section.clone() },
                    page: page.clone(),
                    makers: inline,
                    substitution: substitution.to_string(),
                    rating: rating_in(&own).or_else(|| rating_in(&article_text)),
                    config: config_in(&own),
                    features: features_in(&own),
                    color: None,
                    color_rule: None,
                },
                item_level,
            ));
        }
    }
    close(&mut open, &mut out);
    // The section's colour is every product's (its finishes article comes after them).
    if let Some((c, rule)) = color {
        for r in &mut out {
            r.color = Some(c.clone());
            r.color_rule = Some(rule.clone());
        }
    }
    out
}

/// The specification files under `paths` (files or folders, searched below): in a folder, the
/// files whose name starts with a section number of the product divisions (`26 27 26 - Wiring
/// Devices.pdf`); a folder with no section files is a set of documents ([`spec_choice`]); any
/// PDF/text file given by name.
pub(crate) fn spec_files(paths: &[String], only: &[String]) -> Vec<String> {
    spec_choice(paths, only, cadaddy_mepfix::wordrules::words("specs.product_divisions")).0
}

/// The specification section files of `divisions` (`23`, `28`…) among paths and folders.
pub(crate) fn spec_files_in(paths: &[String], divisions: &[String]) -> Vec<String> {
    let d: Vec<&str> = divisions.iter().map(String::as_str).collect();
    spec_choice(paths, &[], &d).0
}

/// The specification files under `paths` ([`spec_files`]) and the documents of a specs folder
/// left out, each with why. A folder with no section files is a set of documents (Q6681): every
/// one named like a specification or project manual (its own or below) is read as a book; one
/// named as another kind of document (calculations, a geotechnical report:
/// `specs.other_documents`) is not; any other of its own files is read when none is named like a
/// specification, else only when its first pages carry CSI section headers.
pub(crate) fn spec_choice(paths: &[String], only: &[String], divisions: &[&str]) -> (Vec<String>, Vec<(String, String)>) {
    let is_doc = |p: &std::path::Path| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf") || x.eq_ignore_ascii_case("txt"));
    let mut out = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();
    for given in paths {
        let path = std::path::Path::new(given.trim());
        if path.is_dir() {
            let mut found = Vec::new();
            spec_walk(path, &mut found, 0);
            let docs: Vec<std::path::PathBuf> = found.into_iter().filter(|p| is_doc(p)).collect();
            let name_of = |p: &std::path::Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let numbered: Vec<(&std::path::PathBuf, String)> = docs.iter().filter_map(|p| section_of_name(&name_of(p)).map(|s| (p, s))).collect();
            if numbered.is_empty() {
                // A set of documents: the ones named like a specification, then the folder's
                // own others by what they are.
                let named: Vec<&std::path::PathBuf> = docs.iter().filter(|p| names_a_spec(&name_of(p))).collect();
                let mut sniffed = 0usize;
                for p in docs.iter().filter(|p| p.parent() == Some(path) || names_a_spec(&name_of(p))) {
                    let name = name_of(p);
                    let keep = if names_a_spec(&name) {
                        Ok(())
                    } else if let Some(word) = names_other_document(&name) {
                        Err(format!("named as another kind of document ({word}), not a specification"))
                    } else if named.is_empty() {
                        Ok(())
                    } else if sniffed < MAX_SNIFFED {
                        sniffed += 1;
                        if sniff_text(p).is_some_and(|t| reads_as_spec(&t)) {
                            Ok(())
                        } else {
                            Err("beside a file named like the specification, and its first pages carry no CSI section headers".to_string())
                        }
                    } else {
                        Err("beside a file named like the specification; more files than are looked into".to_string())
                    };
                    match keep {
                        Ok(()) => out.push(p.to_string_lossy().to_string()),
                        Err(why) if skipped.len() < MAX_SPEC_FILES => skipped.push((p.to_string_lossy().to_string(), why)),
                        Err(_) => {}
                    }
                }
                continue;
            }
            for (p, sec) in numbered {
                let wanted = if only.is_empty() { divisions.iter().any(|d| sec.starts_with(d)) } else { only.iter().any(|o| sec == o.trim()) };
                if wanted {
                    out.push(p.to_string_lossy().to_string());
                }
            }
        } else if is_doc(path) {
            out.push(given.trim().to_string());
        }
    }
    out.dedup();
    out.truncate(MAX_SPEC_FILES);
    (out, skipped)
}

/// A switch's configuration and whether it dims, two fields apart (a 3-way dimmer is both): its
/// ways from the number among its mark's designations, whatever their order (`S3`, `S3D`, `SM3`,
/// `3W`, `S4`; `S2` two pole; `S1` single pole), else from its kind (`3way_switch`) and its mates
/// on the plans as its switch loop counts them (one for a 3-way, two for a 4-way), else single
/// pole; a dimmer by a `D` among its designations (`SD`, `S3D`, `SD3:a`), its kind or its name.
/// Whether its mark gave its ways is the third.
fn switch_config(mark: &str, kind: &str, name: &str, mates: usize) -> (&'static str, bool, bool) {
    let head: String = mark.split(':').next().unwrap_or_default().chars().filter(char::is_ascii_alphanumeric).collect();
    let head = head.to_ascii_uppercase();
    // Its designations: the mark less the switch's own `S` (all ASCII: byte offsets are chars).
    let rest = head.strip_prefix('S').unwrap_or(&head);
    let at = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
    let ways: String = rest.get(at..).unwrap_or_default().chars().take_while(char::is_ascii_digit).collect();
    let after = rest.get(at + ways.len()..).unwrap_or_default();
    let after = if ways.is_empty() { after } else { after.strip_prefix("WAY").or_else(|| after.strip_prefix('W')).unwrap_or(after) };
    let letters = format!("{}{after}", rest.get(..at).unwrap_or_default());
    let config = match ways.as_str() {
        "1" => "single pole",
        "2" => "two pole",
        "3" => "three way",
        "4" => "four way",
        _ => match super::conduitroute::gap::switch_ways(kind, mates) {
            0 => "single pole",
            1 => "three way",
            _ => "four way",
        },
    };
    let dimmer = letters.contains('D') || kind.to_ascii_lowercase().contains("dimmer") || name.to_ascii_uppercase().contains("DIMMER");
    (config, dimmer, ways.len() == 1 && ways.bytes().all(|b| (b'1'..=b'4').contains(&b)))
}

/// What an element's product is ([`product_kind`]).
struct ProductKind {
    kind: String,
    /// A switch's ways (`three way`), a receptacle's tamper resistance.
    config: Option<String>,
    /// A switch that dims (apart from its ways: a 3-way dimmer is both).
    dimmer: bool,
    /// The property its configuration was read from (a switch's mark, its mates on the plans).
    config_from: Option<&'static str>,
}

/// An element's kind for its product: its own (a device's as read), refined by its mark (a GFCI
/// receptacle, a three-way switch, an occupancy sensor switch), its name (a plumbing fixture's);
/// its configuration (a switch's ways, a receptacle's tamper resistance) and whether it dims.
fn product_kind(e: &cadaddy_doc::Entity, store: &props::Props) -> Option<ProductKind> {
    let base = super::elemprops::element_kind(e)?;
    let kind = super::elemprops::reported_kind(e, base.clone());
    let text = |k: &str| store.get(k).filter(|p| p.has_value()).map(|p| p.text().to_ascii_uppercase()).unwrap_or_default();
    let mark = {
        let m = text(key::TYPE_MARK);
        if m.is_empty() { text("type") } else { m }
    };
    let name = format!("{} {} {}", text("description"), text("name"), text(key::DEVICE_TYPE));
    let k = kind.as_str();
    // The code rules' decisions (bim.coderules): GFCI by circuit, tamper-resistant in guest rooms.
    let decided = text("receptacle_type");
    let tr = (text("tamper_resistant") == "YES").then(|| TAMPER_RESISTANT.to_string());
    if matches!(k, "switch" | "3way_switch" | "dimmer") {
        if matches!(mark.split(':').next().map(str::trim), Some("OS" | "OS1" | "OS2" | "VS")) {
            return Some(ProductKind { kind: "occupancy_sensor".into(), config: None, dimmer: false, config_from: None });
        }
        let mates = text("three_way_with").split(',').filter(|h| !h.trim().is_empty()).count();
        let (config, dimmer, by_mark) = switch_config(&mark, k, &name, mates);
        let config_from = if by_mark {
            Some(if text(key::TYPE_MARK).is_empty() { "type" } else { key::TYPE_MARK })
        } else {
            (mates > 0).then_some("three_way_with")
        };
        // A dimmer's product is a dimmer (else its ways' switch: see `run`).
        let kind = if dimmer { "dimmer" } else { "switch" };
        return Some(ProductKind { kind: kind.into(), config: Some(config.to_string()), dimmer, config_from });
    }
    let (kind, config) = match k {
        // A piece of equipment's receptacle its keynote gives (`receptacle_for`: `30A/2P
        // RECEPTACLE FOR <unit>`): the note's product, not the convenience receptacles' section.
        "receptacle" | "quad_receptacle" | "ceiling_receptacle" | "gfci_receptacle" if !text("receptacle_for").is_empty() => {
            ("equipment_receptacle".into(), None)
        }
        "receptacle" | "quad_receptacle" | "ceiling_receptacle" | "gfci_receptacle" if decided == "GFCI" => ("gfci_receptacle".into(), tr),
        "receptacle" | "quad_receptacle" | "ceiling_receptacle" | "gfci_receptacle" if decided == "STANDARD" => ("receptacle".into(), tr),
        "receptacle" | "quad_receptacle" | "ceiling_receptacle" if mark.contains("GFCI") || mark.contains("GFI") || name.contains("GFCI") => {
            ("gfci_receptacle".into(), tr)
        }
        "receptacle" | "quad_receptacle" | "ceiling_receptacle" | "gfci_receptacle" => (k.to_string(), tr),
        "plumbing_fixture" | "fixture" => {
            // Its plumbing kind (the plumbing records' `product_kind`, else its schedule names'
            // words), before the general names (a pump's float switch is no switch).
            let named = format!("{} {} {name}", text("fixture"), text("type"));
            let k2 = Some(text("product_kind"))
                .filter(|k| !k.is_empty())
                .map(|k| k.to_ascii_lowercase())
                .or_else(|| super::plumbproducts::plumbing_kind(&named))
                .or_else(|| kind_of_product(&named).map(str::to_string))
                .unwrap_or_else(|| "plumbing_fixture".to_string());
            (k2, None)
        }
        "equipment" | "equipment_connection" => match mark.as_str() {
            m if m.starts_with("PTAC") => ("ptac".into(), None),
            m if m.starts_with("EF") => ("exhaust_fan".into(), None),
            _ => (kind_of_product(&name).unwrap_or(k).to_string(), None),
        },
        "light_fixture" | "luminaire" | "wall_luminaire" => ("luminaire".into(), None),
        _ => (k.to_string(), None),
    };
    Some(ProductKind { kind, config, dimmer: false, config_from: None })
}

/// The requirement for an element of `kind` (and `config`, a switch's): the one of its kind and
/// configuration, else the first of its kind.
fn requirement_for<'a>(reqs: &'a [Requirement], kind: &str, config: Option<&str>) -> Option<&'a Requirement> {
    let mine: Vec<&Requirement> = reqs.iter().filter(|r| r.kind == kind).collect();
    let tr =
        |r: &&Requirement| r.product.to_ascii_uppercase().contains("TAMPER") || r.features.iter().any(|f| f.to_ascii_uppercase().contains("TAMPER"));
    match config {
        // A tamper-resistant receptacle: the section's tamper-resistant product, else its kind's.
        Some(TAMPER_RESISTANT) => mine.iter().copied().find(tr).or_else(|| mine.first().copied()),
        Some(c) => mine.iter().copied().find(|r| r.config.as_deref() == Some(c)).or_else(|| mine.first().copied()),
        // Not one: a product that isn't the tamper-resistant one first.
        None => mine.iter().copied().find(|r| !tr(r)).or_else(|| mine.first().copied()),
    }
}

/// A receptacle's configuration when the code rules make it tamper-resistant.
const TAMPER_RESISTANT: &str = "tamper-resistant";

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let mut given: Vec<String> = Vec::new();
    match p.get("specs") {
        None | Some(Value::Null) => {}
        Some(Value::String(t)) => given.push(t.clone()),
        Some(Value::Array(a)) => {
            for v in a.iter().take(MAX_SPEC_FILES) {
                let t = v.as_str().ok_or_else(|| bad(CMD, "`specs` takes paths (strings)"))?;
                given.push(t.to_string());
            }
        }
        Some(_) => return Err(bad(CMD, "`specs` takes a path or a list of paths")),
    }
    let only: Vec<String> =
        p.get("sections").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).take(200).collect();
    let (files, skipped) = spec_choice(&given, &only, cadaddy_mepfix::wordrules::words("specs.product_divisions"));
    // Each file read and the sections it gave.
    let mut files_read: Vec<Value> = Vec::new();
    // Every section's requirements.
    let mut reqs: Vec<Requirement> = Vec::new();
    let mut sections = Vec::new();
    let mut unread = Vec::new();
    // Every section read (those with no product list too), in order.
    let mut read: Vec<String> = Vec::new();
    // The divisions a manual points to drawing sheets for (`Refer Sheet E4.1`).
    let mut pointers: Vec<DivisionSheet> = Vec::new();
    // Sections of the product divisions (or those asked for) read, a manual's or a sheet's.
    let mut product_sections = 0usize;
    let wanted = |num: &str| {
        if only.is_empty() {
            cadaddy_mepfix::wordrules::words("specs.product_divisions").iter().any(|d| num.starts_with(d))
        } else {
            only.iter().any(|o| num == o.trim() || o.trim() == num.get(..2).unwrap_or(num))
        }
    };
    for f in &files {
        let name = std::path::Path::new(f).file_stem().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string());
        // A file not named for one section may hold many (a project manual): all its pages.
        let book = section_of_name(&name).is_none() || names_a_spec(&name);
        let before = read.len();
        let pages = if book { MAX_BOOK_PAGES } else { 200 };
        let text = match spec_text(f, pages) {
            Ok(t) => t,
            Err(e) => {
                unread.push(json!({"file": name, "error": e}));
                continue;
            }
        };
        let parts = split_sections(&text);
        if parts.len() <= 1 {
            let got = read_spec_section(&text, &name);
            read.push(parts.first().map_or_else(|| name.clone(), |(sec, _)| sec.clone()));
            let num = parts.first().map(|(sec, _)| sec.split(' ').take(3).collect::<Vec<_>>().join(" ")).or_else(|| section_of_name(&name));
            product_sections += usize::from(num.as_deref().is_none_or(wanted));
            if !got.is_empty() {
                sections.push(json!({"section": got.first().map(|r| r.section.clone()), "file": name, "requirements": got.len()}));
            }
            reqs.extend(got);
            if book {
                for d in division_sheets(&text) {
                    if !pointers.contains(&d) && pointers.len() < MAX_POINTERS {
                        pointers.push(d);
                    }
                }
            }
            files_read.push(json!({"file": name, "sections": read.len().saturating_sub(before)}));
            continue;
        }
        // A manual: every section is read (in any division); the product divisions' (or those
        // asked for) each for its products.
        for d in division_sheets(&text) {
            if !pointers.contains(&d) && pointers.len() < MAX_POINTERS {
                pointers.push(d);
            }
        }
        for (sec, body) in parts {
            if read.len() >= MAX_SPEC_FILES * 4 {
                break;
            }
            let num = sec.split(' ').take(3).collect::<Vec<_>>().join(" ");
            read.push(sec.clone());
            if !wanted(&num) {
                continue;
            }
            product_sections += 1;
            let got = read_spec_section(&body, &name);
            if !got.is_empty() {
                sections.push(json!({"section": sec, "file": name, "requirements": got.len()}));
            }
            reqs.extend(got);
        }
        files_read.push(json!({"file": name, "sections": read.len().saturating_sub(before)}));
    }
    // The sheets the manual points to: each is its division's specification, read as its text
    // (`sheets`: where each sheet's page is, the job's print set gives it).
    let given_sheets: Vec<(String, String, u32)> = p
        .get("sheets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_SPEC_FILES)
        .filter_map(|v| {
            let number = v.get("number").and_then(Value::as_str)?;
            let file = v.get("file").and_then(Value::as_str)?;
            let page = v.get("page").and_then(Value::as_u64).map_or(1, |n| u32::try_from(n).unwrap_or(1));
            Some((number.to_string(), file.to_string(), page))
        })
        .collect();
    let key = |n: &str| n.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase();
    let mut pointed = Vec::new();
    for d in &pointers {
        let label = format!("{} {} (sheet {})", d.division, d.title, d.sheet).split_whitespace().collect::<Vec<_>>().join(" ");
        let at = given_sheets.iter().find(|(n, _, _)| key(n) == key(&d.sheet));
        let mut entry = json!({"division": d.division, "title": d.title, "sheet": d.sheet, "read": false});
        match at {
            _ if !wanted(&d.division) => entry["why"] = json!("not a division the products are read from"),
            None => entry["why"] = json!("the sheet is not in the print set given"),
            Some((_, file, page)) => match sheet_spec_text(file, *page) {
                Err(e) => entry["why"] = json!(e),
                Ok(text) => {
                    let got = read_spec_section(&text, &label);
                    entry["read"] = json!(true);
                    entry["requirements"] = json!(got.len());
                    read.push(label.clone());
                    product_sections += 1;
                    if !got.is_empty() {
                        sections.push(json!({"section": label, "file": d.sheet, "requirements": got.len()}));
                    }
                    reqs.extend(got);
                }
            },
        }
        pointed.push(entry);
    }
    // The plumbing fixtures' products first (the schedule, the plumbing submittals, these
    // sections' makers), so their records below are built from them.
    let plumbing = if p.get("plumbing").and_then(Value::as_bool) == Some(false) { Value::Null } else { plumbing_products(s, p, &reqs)? };
    // Each product element: its record.
    let d = s.doc()?;
    let mut changes: Vec<(Handle, props::Props)> = Vec::new();
    let mut by_kind: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for (e, base) in super::elemprops::elements(d).take(MAX_ELEMENTS) {
        if !matches!(base.as_str(), "device" | "light_fixture" | "plumbing_fixture" | "fixture" | "equipment") {
            continue;
        }
        let mut store = props::read(&e.common.xdata);
        let before = store.clone();
        let Some(ProductKind { kind, config, dimmer, config_from }) = product_kind(e, &store) else { continue };
        // A dimmer with no dimmer in the sections: the switch of its ways (its dimming kept apart).
        let req = requirement_for(&reqs, &kind, config.as_deref())
            .or_else(|| if dimmer { requirement_for(&reqs, "switch", config.as_deref()) } else { None });
        let maker = store.get("manufacturer").filter(|p| p.has_value()).map(|p| (p.text(), p.source.clone()));
        let catalog = store.get("catalog_number").filter(|p| p.has_value()).map(|p| p.text());
        let submittal = store.get("submittal").filter(|p| p.has_value()).map(|p| p.text());
        let tally = by_kind.entry(kind.clone()).or_default();
        tally.0 += 1;
        tally.1 += usize::from(req.is_some());
        tally.2 += usize::from(maker.is_some() || submittal.is_some());
        if req.is_none() && maker.is_none() && submittal.is_none() {
            continue;
        }
        let spec_src = |r: &Requirement| Source::from_doc(SourceKind::Spec, &format!("{} p.{} ({})", r.section, r.page, r.product));
        let required = req.map_or(Value::Null, |r| {
            json!({"section": r.section, "page": r.page, "product": r.product, "makers": r.makers, "substitution": r.substitution,
                   "rating": r.rating, "configuration": r.config, "features": r.features, "color": r.color, "color_rule": r.color_rule})
        });
        let approved = match (&maker, &submittal) {
            (None, None) => json!({"none": "no submittal for this kind"}),
            _ => json!({"maker": maker.as_ref().map(|m| m.0.clone()), "catalog": catalog, "submittal": submittal}),
        };
        // Resolved: the submittal's maker and catalog; else the spec's one maker when it names one.
        let resolved_maker =
            maker.as_ref().map(|m| m.0.clone()).or_else(|| req.filter(|r| r.makers.len() == 1).and_then(|r| r.makers.first().cloned()));
        let tr = config.as_deref() == Some(TAMPER_RESISTANT);
        let config = config.filter(|c| c != TAMPER_RESISTANT);
        let mut features = req.map(|r| r.features.clone()).unwrap_or_default();
        if tr && !features.iter().any(|f| f == "TR") {
            features.push("TR".into());
        }
        if dimmer && !features.iter().any(|f| f.eq_ignore_ascii_case("dimmer")) {
            features.push("dimmer".into());
        }
        // What its keynote asks of it besides (`USB`, `USB-C`): the product must have it too.
        let keyed: Vec<String> = store
            .get("keynote_features")
            .filter(|p| p.has_value())
            .map(|p| p.text().split(", ").map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect())
            .unwrap_or_default();
        for f in keyed {
            let tamper = f.to_ascii_uppercase().contains("TAMPER");
            let has_tr = tamper && features.iter().any(|x| x == "TR");
            if !has_tr && !features.iter().any(|x| x.eq_ignore_ascii_case(&f)) {
                features.push(f);
            }
        }
        let resolved = json!({
            "maker": resolved_maker, "catalog": catalog,
            "color": req.and_then(|r| r.color.clone()), "configuration": config.clone().or_else(|| req.and_then(|r| r.config.clone())),
            "rating": req.and_then(|r| r.rating.clone()), "features": features,
            "dimmer": matches!(kind.as_str(), "switch" | "dimmer").then_some(dimmer),
        });
        // The record's source: the section that speaks for its kind, else the submittal its maker
        // comes from.
        let src = req.map(spec_src).or_else(|| maker.as_ref().map(|m| m.1.clone())).unwrap_or_else(Source::computed);
        // Its own configuration's source (a switch's ways: its mark, else its mates on the plans).
        let own_src = config_from.and_then(|k| store.get(k)).map_or_else(Source::computed, |p| p.source.clone());
        let mark_src =
            [key::TYPE_MARK, "type"].iter().find_map(|k| store.get(k).filter(|p| p.has_value())).map_or_else(Source::computed, |p| p.source.clone());
        let mut set = |key: &str, value: Value, source: Source| {
            let keep = store.get(key).is_some_and(|old| old.source.kind == SourceKind::User);
            if !keep && !value.is_null() {
                store.set(key, Prop::new(value, source));
            }
        };
        // Its dimming beside its ways, both kept (a 3-way dimmer is both).
        if dimmer {
            set("dimmer", json!("yes"), mark_src);
        }
        // The record whole (as JSON text: a property holds a string, number or boolean).
        set("product", json!(json!({"required": required, "approved": approved, "resolved": resolved}).to_string()), src.clone());
        if let Some(r) = req {
            if !r.makers.is_empty() {
                set("approved_makers", json!(format!("{} ({})", r.makers.join("; "), r.substitution)), spec_src(r));
            }
            if let Some(c) = &r.color {
                set("color", json!(c), spec_src(r));
            }
            match &config {
                Some(c) => set("configuration", json!(c), own_src.clone()),
                None => {
                    if let Some(c) = &r.config {
                        set("configuration", json!(c), spec_src(r));
                    }
                }
            }
            if let Some(v) = &r.rating {
                set("rating", json!(v), spec_src(r));
            }
            if !r.features.is_empty() {
                set("required_features", json!(r.features.join(", ")), spec_src(r));
            }
            // The section's own tamper-resistant product: where the documents say TR.
            if tr && r.product.to_ascii_uppercase().contains("TAMPER") {
                set("tr_documented", json!(format!("{} p.{} ({})", r.section, r.page, r.product)), spec_src(r));
            }
        }
        if store != before {
            changes.push((e.handle, store));
        }
    }
    let d = s.doc_mut()?;
    let mut changed = 0usize;
    for (h, store) in changes {
        if d.modify_entity(h, |e| e.common.xdata = props::write(&e.common.xdata, &store).into()).is_ok() {
            changed += 1;
        }
    }
    if changed > 0 {
        s.touch();
    }
    let no_data: BTreeMap<&String, String> = by_kind
        .iter()
        .filter(|(_, (_, spec, sub))| *spec == 0 && *sub == 0)
        .map(|(k, (n, _, _))| (k, format!("{n} elements: no specification section read speaks for this kind and no submittal covers it")))
        .collect();
    let kinds: BTreeSet<&String> = reqs.iter().map(|r| &r.kind).collect();
    Ok(json!({
        "sections": sections,
        "sections_read": read,
        "product_sections": product_sections,
        "division_sheets": pointed,
        "files": files.len(),
        "files_read": files_read,
        "files_skipped": skipped.iter().map(|(f, why)| {
            let name = std::path::Path::new(f).file_stem().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string());
            json!({"file": name, "why": why})
        }).collect::<Vec<_>>(),
        "requirements": reqs.len(),
        "kinds_specified": kinds,
        "elements": changed,
        "by_kind": by_kind.iter().map(|(k, (n, sp, sb))| (k.clone(), json!({"elements": n, "with_spec": sp, "with_submittal": sb}))).collect::<serde_json::Map<String, Value>>(),
        "no_product_data": no_data,
        "unread": unread,
        "plumbing": plumbing,
    }))
}

/// The plumbing fixtures' product records ([`super::plumbproducts`]): the job's plumbing fixture
/// schedule (else one on the drawing), the plumbing submittals among `submittals` (else the
/// job's), the sections' requirements read.
fn plumbing_products(s: &mut Session, p: &Value, reqs: &[Requirement]) -> Result<Value> {
    use super::plumbproducts as pp;
    let job = super::guided::load_job(s).ok().flatten();
    let mut given: Vec<String> = Vec::new();
    match p.get("submittals") {
        None | Some(Value::Null) => given.extend(job.as_ref().map(|j| j.submittals.clone()).unwrap_or_default()),
        Some(Value::String(t)) => given.push(t.clone()),
        Some(Value::Array(a)) => {
            for v in a.iter().take(MAX_SPEC_FILES) {
                given.push(v.as_str().ok_or_else(|| bad(CMD, "`submittals` takes paths (strings)"))?.to_string());
            }
        }
        Some(_) => return Err(bad(CMD, "`submittals` takes a path or a list of paths")),
    }
    let d = s.doc()?;
    let found = match &job {
        Some(j) => super::guided::plumbing_schedule_docs(d, j),
        None => None,
    }
    .or_else(|| cadaddy_mepfix::fixture_schedule::read(d).map(|sch| (sch, cadaddy_mepfix::fixture_schedule::read_connections_on(d), String::new())));
    let Some((schedule, connections, sheet)) = found else {
        return Ok(json!({"schedule": Value::Null, "why": "no plumbing fixture schedule was read"}));
    };
    let r = pp::rules();
    let mut docs = pp::Docs { rows: schedule.rows, connections, sheet, headers: schedule.headers, ..pp::Docs::default() };
    let files = super::submittals::pdf_files(&given);
    pp::read_submittals(&r, &files, &docs.rows.clone(), &mut docs);
    pp::apply(s, &docs, reqs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Section 26 27 26 of the test hotel's specifications, as its pages read.
    const WIRING_DEVICES: &str = "--- page 1 of 8 ---
SECTION 262726 - WIRING DEVICES
PART 1 - GENERAL
1.1 RELATED DOCUMENTS
WIRING DEVICES 262726 - 1
--- page 2 of 8 ---
PART 2 - PRODUCTS
2.1 GENERAL WIRING-DEVICE REQUIREMENTS
A. Wiring Devices, Components, and Accessories: Listed and labeled as defined in NFPA 70,
2.2 STRAIGHT-BLADE RECEPTACLES
A. Duplex Convenience Receptacles: 125 V, 20 A; comply with NEMA WD 1, NEMA WD 6
Configuration 5-20R, UL 498, and FS W-C-596.
1. Manufacturers: Subject to compliance with requirements, provide products by one of
the following:
a. Bryant.
b. GE.
c. Hubbell Incorporated; Wiring Device-Kellems.
d. Leviton Manufacturing Co., Inc.
e. Pass & Seymour/Legrand (Pass & Seymour).
B. Tamper-Resistant Convenience Receptacles: 125 V, 20 A; comply with NEMA WD 1,
NEMA WD 6 Configuration 5-20R, UL 498, and FS W-C-596.
1. Manufacturers: Subject to compliance with requirements, provide products by one of
the following:
a. Bryant.
b. Eaton (Arrow Hart).
WIRING DEVICES 262726 - 2
--- page 3 of 8 ---
2.3 GFCI RECEPTACLES
A. General Description:
1. 125 V, 20 A, straight blade, non-feed-through type.
B. Duplex GFCI Convenience Receptacles:
1. Manufacturers: Subject to compliance with requirements, provide products by one of
the following:
a. Bryant.
b. GE.
2.4 TOGGLE SWITCHES
A. Comply with NEMA WD 1, UL 20, and FS W-S-896.
B. Switches, 120/277 V, 20 A:
1. Single Pole:
a. Manufacturers: Subject to compliance with requirements, available
manufacturers offering products that may be incorporated into the Work
include, but are not limited to the following:
1) Bryant.
2) GE.
WIRING DEVICES 262726 - 3
--- page 4 of 8 ---
3. Three Way:
a. Manufacturers: Subject to compliance with requirements, provide products by
one of the following:
1) Bryant.
2) Leviton Manufacturing Co., Inc.
2.5 WALL SWITCH SENSOR LIGHT SWITCH, DUAL TECHNOLOGY
A. Manufacturers: Subject to compliance with requirements, provide products by the following:
1. Acuity nLight
2. Legrand Wattstopper
2.8 FINISHES
A. Device Color:
1. Wiring Devices Connected to Normal Power System: white unless otherwise
indicated or required by NFPA 70 or device listing.
PART 3 - EXECUTION
3.1 INSTALLATION
A. Manufacturers: not a product list.
1. Nobody.
";

    #[test]
    fn a_wiring_devices_section_gives_each_products_makers_rating_and_colour() {
        let r = read_spec_section(WIRING_DEVICES, "26 27 26 - Wiring Devices");
        let of =
            |kind: &str, config: Option<&str>| requirement_for(&r, kind, config).cloned().unwrap_or_else(|| panic!("no {kind} {config:?} in {r:#?}"));
        let dup = r.iter().find(|q| q.product.contains("Duplex Convenience")).unwrap();
        assert_eq!(dup.kind, "receptacle");
        assert_eq!(dup.section, "26 27 26 WIRING DEVICES");
        assert_eq!(dup.page, "262726 - 2");
        assert_eq!(dup.makers.len(), 5, "{dup:?}");
        assert!(dup.makers.iter().any(|m| m.starts_with("Pass & Seymour")));
        assert_eq!(dup.rating.as_deref(), Some("125 V, 20 A"));
        assert_eq!(dup.config.as_deref(), Some("duplex"));
        assert_eq!(dup.substitution, "listed makers only (subject to compliance)");
        assert_eq!(dup.color.as_deref(), Some("white"));
        assert!(dup.color_rule.as_deref().is_some_and(|c| c.contains("unless otherwise")));
        let tr = r.iter().find(|q| q.product.contains("Tamper-Resistant")).unwrap();
        assert!(tr.features.iter().any(|f| f == "tamper-resistant"), "{tr:?}");
        let gfci = of("gfci_receptacle", None);
        assert_eq!(gfci.rating.as_deref(), Some("125 V, 20 A"), "said once for the article: {gfci:?}");
        assert_eq!(gfci.page, "262726 - 3");
        let single = of("switch", Some("single pole"));
        assert_eq!(single.rating.as_deref(), Some("120/277 V, 20 A"));
        assert_eq!(single.substitution, "listed makers or equal");
        assert_eq!(of("switch", Some("three way")).makers, ["Bryant", "Leviton Manufacturing Co., Inc"]);
        let sensor = of("occupancy_sensor", None);
        assert_eq!(sensor.makers, ["Acuity nLight", "Legrand Wattstopper"]);
        assert!(sensor.features.iter().any(|f| f == "dual technology"));
        // PART 3 lists no products.
        assert!(!r.iter().any(|q| q.makers.iter().any(|m| m == "Nobody")));
    }

    #[test]
    fn products_are_known_by_their_names() {
        assert_eq!(kind_of_product("PACKAGED TERMINAL AIR-CONDITIONERS"), Some("ptac"));
        assert_eq!(kind_of_product("STRAIGHT-BLADE RECEPTACLES: Duplex GFCI Convenience Receptacles"), Some("gfci_receptacle"));
        assert_eq!(kind_of_product("WATER CLOSETS: Water Closets, Floor Mounted"), Some("water_closet"));
        assert_eq!(kind_of_product("ENCLOSED SWITCHES: Fusible"), None);
        // Short words are whole words: a close-coupled pump is no LED luminaire, tubing no tub.
        assert_eq!(kind_of_product("DOMESTIC WATER PUMPS: CLOSE-COUPLED CENTRIFUGAL PUMPS"), None);
        assert_eq!(kind_of_product("PEX TUBING: Cross-Linked Polyethylene Tubing"), None);
        assert_eq!(kind_of_product("HEATSINK ASSEMBLIES"), None);
        assert_eq!(kind_of_product("INTERIOR LIGHTING: LED Downlights"), Some("luminaire"));
        assert_eq!(kind_of_product("LEDS, recessed"), Some("luminaire"));
        assert_eq!(kind_of_product("SINKS: Service Sinks"), Some("sink"));
        assert_eq!(kind_of_product("BATHTUBS AND TUBS"), Some("shower"));
        assert_eq!(
            section_header("SECTION 238113.11 - PACKAGED TERMINAL AIR-CONDITIONERS").as_deref(),
            Some("23 81 13.11 PACKAGED TERMINAL AIR-CONDITIONERS")
        );
    }

    /// A made-up project manual: a cover and contents, then three sections, one of them with its
    /// header printed again at the top of its next page.
    const MANUAL: &str = "--- page 1 of 6 ---
PROJECT MANUAL
SAMPLE OFFICE BUILDING
--- page 2 of 6 ---
TABLE OF CONTENTS
099123 Interior Painting
262726 Wiring Devices
--- page 3 of 6 ---
SECTION 099123 - INTERIOR PAINTING
PART 1 - GENERAL
PART 2 - PRODUCTS
2.1 MANUFACTURERS
A. Manufacturers: Subject to compliance with requirements, provide products by one of the following:
1. Paint Maker A.
INTERIOR PAINTING 099123 - 1
--- page 4 of 6 ---
SECTION 262726 - WIRING DEVICES
PART 1 - GENERAL
PART 2 - PRODUCTS
2.2 STRAIGHT-BLADE RECEPTACLES
A. Duplex Convenience Receptacles: 125 V, 20 A.
1. Manufacturers: Subject to compliance with requirements, provide products by one of the following:
a. Maker One.
WIRING DEVICES 262726 - 1
--- page 5 of 6 ---
SECTION 262726 - WIRING DEVICES
b. Maker Two.
PART 3 - EXECUTION
--- page 6 of 6 ---
SECTION 283111 - DIGITAL, ADDRESSABLE FIRE-ALARM SYSTEM
PART 1 - GENERAL
";

    #[test]
    fn a_project_manual_splits_into_its_sections() {
        let parts = split_sections(MANUAL);
        let names: Vec<&str> = parts.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(names, ["09 91 23 INTERIOR PAINTING", "26 27 26 WIRING DEVICES", "28 31 11 DIGITAL, ADDRESSABLE FIRE-ALARM SYSTEM"]);
        // The cover and contents are no section; a header printed again goes on with its section.
        assert!(!parts.iter().any(|(_, b)| b.contains("TABLE OF CONTENTS")));
        let wiring = &parts[1].1;
        assert!(wiring.starts_with("--- page 4 of 6 ---"), "{wiring}");
        let reqs = read_spec_section(wiring, "manual");
        assert_eq!(reqs.len(), 1, "{reqs:?}");
        assert_eq!(reqs[0].makers, ["Maker One", "Maker Two"], "the list runs on over the page");
        assert_eq!(reqs[0].section, "26 27 26 WIRING DEVICES");
        // One section's file is one part.
        assert_eq!(split_sections(WIRING_DEVICES).len(), 1);
        assert!(split_sections("no headers here\nat all").is_empty());
    }

    #[test]
    fn a_manuals_divisions_point_to_the_sheets_that_hold_their_specification() {
        let toc = "1.15 DIVISION 21 -- FIRE SUPPRESSION\n1.16 DIVISION 22 -- PLUMBING\n     A. Refer Sheet Q41 for Plumbing Specifications\n\
                   1.17 DIVISION 23 - HEATING, VENTILATING, AND AIR-CONDITIONING (HVAC)\nA. See Sheets QM-4.1 and QM-4.2, QM43.\n\
                   DIVISION 26: ELECTRICAL\nSpecifications are on Drawing QE-1.1\nDIVISION 27 -- COMMUNICATIONS\n\
                   A. Refer to Section 27 0500 for pathways.\n";
        let got: Vec<(String, String)> = division_sheets(toc).into_iter().map(|d| (d.division, d.sheet)).collect();
        let want = [("22", "Q41"), ("23", "QM-4.1"), ("23", "QM-4.2"), ("23", "QM43"), ("26", "QE-1.1")];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
        assert_eq!(division_sheets(toc).first().map(|d| d.title.as_str()), Some("PLUMBING"));
        // A sentence that names a division is no heading; a sheet named far below one is no pointer.
        assert!(division_sheets("Work of Division 26 is shown.\nRefer Sheet Q41 for it.\n").is_empty());
        assert!(division_sheets("SUBDIVISION 4 OF THE PLAT\nRefer Sheet Q41.\n").is_empty());
        let far = format!("DIVISION 26 -- ELECTRICAL\n{}Refer Sheet Q41.\n", "x\n".repeat(8));
        assert!(division_sheets(&far).is_empty());
        // No pointing word: a sheet only named.
        assert!(pointed_sheets("Sheet Q41 Electrical").is_empty());
        assert_eq!(pointed_sheets("Refer Sheet Q-41."), ["Q-41"]);
    }

    #[test]
    fn a_section_header_without_its_title_takes_the_next_line() {
        let text = "--- page 1 of 2 ---\nSECTION 09 9123\nINTERIOR PAINTING\nPART 1 GENERAL\n--- page 2 of 2 ---\nSECTION 26 0519\nPART 1 GENERAL\n";
        let names: Vec<String> = split_sections(text).into_iter().map(|(s, _)| s).collect();
        assert_eq!(names, ["09 91 23 INTERIOR PAINTING", "26 05 19"], "a first article is no title");
        assert_eq!(section_header("SECTION26 2726").as_deref(), Some("26 27 26"), "the space lost in the PDF's lettering");
        assert_eq!(section_header("SECTIONS 10 AND 11"), None);
    }

    #[test]
    fn specification_names_are_told_from_others() {
        for yes in ["03_Specifications", "Spec Book", "ProjectSpecs", "SPECS", "Project Manual.pdf", "project_manual", "Specifications - Rev 2"] {
            assert!(names_a_spec(yes), "{yes}");
        }
        for no in ["Inspection Reports", "Respect", "Drawings", "02_Submittals", "Prints", "aspect ratio.pdf"] {
            assert!(!names_a_spec(no), "{no}");
        }
        assert!(reads_as_spec(MANUAL));
        assert!(reads_as_spec("SECTION 26 05 19 - LOW-VOLTAGE CONDUCTORS\nPART 1 - GENERAL\n"));
        assert!(!reads_as_spec("SUBMITTAL COVER SHEET\nSpec Section 262726\nSECTION 262726 - WIRING DEVICES\n"), "one header and no PART 1");
        assert!(!reads_as_spec("GENERAL NOTES\n1. PROVIDE BOXES.\n"));
    }

    fn tree(tag: &str, files: &[&str]) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("cadaddy-findspecs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for f in files {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            let body = if f.contains("book") { MANUAL } else { "made-up text" };
            std::fs::write(&p, body).unwrap();
        }
        root
    }

    fn found(root: &std::path::Path, prints: &str, subs: &[&str]) -> Vec<String> {
        let subs: Vec<String> = subs.iter().map(|s| root.join(s).to_string_lossy().to_string()).collect();
        let f = find_project_specs(&root.join(prints).to_string_lossy(), &subs, true);
        assert_eq!(f.paths.len(), f.how.len());
        f.paths.iter().map(|p| p.strip_prefix(&*root.to_string_lossy()).unwrap_or(p).trim_start_matches(['/', '\\']).replace('\\', "/")).collect()
    }

    #[test]
    fn a_jobs_specification_is_found_near_its_prints_and_submittals() {
        // A folder beside the prints, named like one (any number prefix, any depth of sections).
        let r = tree("beside", &["01 Drawings/E.pdf", "03 Specifications/By Division/26 Electrical/26 27 26 - Wiring Devices.pdf", "RFI/rfi 1.pdf"]);
        assert_eq!(found(&r, "01 Drawings", &[]), ["03 Specifications"]);
        // A specifications folder over files named like one elsewhere (an RFI's attachment).
        let r = tree("rfi", &["01 Drawings/E.pdf", "RFI/Open/Attachment A - Spec 26 27 26.pdf", "RFI/pole_spec.pdf", "Specs/26 27 26.pdf"]);
        assert_eq!(found(&r, "01 Drawings", &[]), ["Specs"]);
        let r = tree("rfionly", &["01 Drawings/E.pdf", "RFI/Open/Attachment A - Spec 26 27 26.pdf"]);
        assert_eq!(found(&r, "01 Drawings", &[]), ["RFI/Open/Attachment A - Spec 26 27 26.pdf"], "without a folder, the file named like one");
        // A manual in the prints folder itself, named like one.
        let r = tree("inprints", &["Prints/E.pdf", "Prints/Project Manual.pdf"]);
        assert_eq!(found(&r, "Prints", &[]), ["Prints/Project Manual.pdf"]);
        // Submittals given as files: the folders beside theirs (the prints elsewhere).
        let r = tree(
            "subs",
            &["job/drawings/E.pdf", "office/Submittals/lights.pdf", "office/Submittals/gear.pdf", "office/Specs/26 05 19 - Conductors.txt"],
        );
        assert_eq!(found(&r, "job/drawings", &["office/Submittals/lights.pdf", "office/Submittals/gear.pdf"]), ["office/Specs"]);
        // A folder of submittals is no specification, whatever its name.
        let r = tree("subnamed", &["P/E.pdf", "Spec Submittals/26 27 26 - Wiring Devices.pdf"]);
        assert!(found(&r, "P", &["Spec Submittals"]).is_empty());
        // Not named like one: a file beside the prints whose pages carry CSI section headers.
        let r = tree("sniff", &["Plans/E.txt", "Docs/notes.txt", "Docs/Owner/book.txt", "Inspection/report.txt"]);
        assert_eq!(found(&r, "Plans", &[]), ["Docs/Owner/book.txt"]);
        // The prints themselves aren't opened; an empty folder named like one is no specification.
        let r = tree("none", &["Plans/book.txt", "Plans/E.pdf", "Specs/readme.md"]);
        assert!(found(&r, "Plans", &[]).is_empty());
        // Prints in a crowded folder (downloads): the names beside them only, nothing opened
        // or searched below.
        let mut crowd: Vec<String> = (0..70).map(|i| format!("other {i:02}/x.txt")).collect();
        crowd.extend(["Plans/E.pdf".to_string(), "other 05/Specs/26 27 26.txt".into(), "loose book.txt".into()]);
        let r = tree("crowded", &crowd.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(found(&r, "Plans", &[]).is_empty());
        std::fs::create_dir_all(r.join("Job Specs")).unwrap();
        std::fs::write(r.join("Job Specs").join("26 27 26.txt"), "made-up text").unwrap();
        assert_eq!(found(&r, "Plans", &[]), ["Job Specs"]);
        // Submittals from another machine (a resumed job's) hide nothing.
        let r = tree("elsewhere", &["Plans/E.pdf", "Specs/26 27 26.pdf"]);
        let f = find_project_specs(&r.join("Plans").to_string_lossy(), &["C:\\Jobs\\Sample\\Submittals".into(), String::new()], true);
        assert_eq!(f.paths, [r.join("Specs").to_string_lossy().to_string()]);
        // A single print file's folder is the prints folder.
        let r = tree("onefile", &["set/E.pdf", "Specifications/26 27 26.pdf"]);
        assert_eq!(found(&r, "set/E.pdf", &[]), ["Specifications"]);
    }

    #[test]
    fn a_folder_of_a_manual_gives_the_manual() {
        let r = tree("manualdir", &["Specs/Full Specifications.txt", "Specs/Brand/guide.txt", "Specs/Brand/Spec book.txt"]);
        let files = spec_files(&[r.join("Specs").to_string_lossy().to_string()], &[]);
        let names: Vec<String> = files.iter().filter_map(|f| std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().to_string())).collect();
        assert_eq!(names, ["Spec book.txt", "Full Specifications.txt"], "the folder's own files and those named like one, not every file below");
        // Section files there: only they (of the product divisions).
        let r = tree("sectiondir", &["Specs/Full Specifications.txt", "Specs/26 27 26 - Wiring Devices.txt", "Specs/09 91 23 - Painting.txt"]);
        let files = spec_files(&[r.join("Specs").to_string_lossy().to_string()], &[]);
        assert_eq!(files.len(), 1, "{files:?}");
        assert!(files[0].ends_with("26 27 26 - Wiring Devices.txt"));
    }

    /// Q6681: a file name's leading date or project number is no section number: only six
    /// digits in a section's own grouping (`26 27 26`, `26-27-26`, `262726`, `26 2726`) are.
    #[test]
    fn a_date_or_project_number_is_no_section_number() {
        for (name, want) in [
            ("26 27 26 - Wiring Devices", Some("26 27 26")),
            ("262726", Some("26 27 26")),
            ("26-27-26 Wiring Devices", Some("26 27 26")),
            ("26_27_26", Some("26 27 26")),
            ("26 2726 Wiring Devices", Some("26 27 26")),
            ("262726.01 - Sample Devices", Some("26 27 26")),
            ("20230915_Sample Job_Project Manual", None),
            ("123-45-6789-ABC SAMPLE PROJECT MANUAL", None),
            ("2024 Sample Spec Book", None),
            ("2627261 Sample", None),
        ] {
            assert_eq!(section_of_name(name).as_deref(), want, "{name}");
        }
    }

    /// Q6681: a specs folder is a set of documents: its project manual is read whatever number
    /// or date starts its name, as a whole book; a calculations packet beside it is not taken as
    /// the specification; the result names each file read and the sections it gave.
    #[test]
    fn a_specs_folder_reads_its_manual_not_its_calcs() {
        let calcs = "STRUCTURAL CALCULATIONS\nSAMPLE OFFICE BUILDING\nLOAD CASE 1: DEAD + LIVE\nSECTION A-A: 2X8 @ 16 IN. O.C.\n";
        for (tag, manual, others) in [
            ("dated", "20230915_Sample Job_Project Manual.txt", vec!["20230915_Sample Job_Struct Calcs.txt"]),
            ("projno", "123-45-6789-ABC SAMPLE JOB PROJECT MANUAL.txt", vec!["123-45-6789-ABC SAMPLE JOB Structural Calculations.txt"]),
            ("combined", "Sample Job - Specification Combined.txt", vec!["Sample Job - Structural Calculations.txt", "A1234 Sample Truss Calc.txt"]),
        ] {
            let dir = std::env::temp_dir().join(format!("cadaddy-specfolder-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(manual), MANUAL).unwrap();
            for o in &others {
                std::fs::write(dir.join(o), calcs).unwrap();
            }
            let folder = dir.to_string_lossy().to_string();
            let files = spec_files(std::slice::from_ref(&folder), &[]);
            assert_eq!(files.len(), 1, "{tag}: {files:?}");
            assert!(files[0].ends_with(manual), "{tag}: {files:?}");
            let mut s = Session::new();
            let v = s.execute(CMD, &json!({"specs": [folder], "plumbing": false})).expect("bim.products");
            let alone = s.execute(CMD, &json!({"specs": [dir.join(manual).to_string_lossy()], "plumbing": false})).expect("bim.products");
            let want = alone["sections_read"].as_array().map_or(0, Vec::len);
            assert_eq!(want, 3, "{tag}: the manual alone reads all its sections: {}", alone["sections_read"]);
            assert_eq!(v["sections_read"], alone["sections_read"], "{tag}: the folder reads as the manual passed alone does");
            assert_eq!(v["files_read"][0]["file"], json!(manual.trim_end_matches(".txt")), "{tag}: {}", v["files_read"]);
            assert_eq!(v["files_read"][0]["sections"], json!(want), "{tag}: {}", v["files_read"]);
            let skipped: Vec<&str> = v["files_skipped"].as_array().into_iter().flatten().filter_map(|f| f["file"].as_str()).collect();
            assert_eq!(skipped.len(), others.len(), "{tag}: the calcs are named as left out: {}", v["files_skipped"]);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// A switch device on Level 1 at `x` (inches): its kind, its mark as the plan reads it and
    /// its mates on the plans (`three_way_with`).
    fn switch_el(s: &mut Session, kind: &str, mark: &str, mates: &str, x: f64) -> Handle {
        use cadaddy_doc::{Common, EntityKind, Space};
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, cadaddy_geom::Vec2::new(x, 0.0), cadaddy_geom::Vec2::new(x + 4.0, 0.0), 2.0, 44.0, 48.0);
        let tags = super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "Level 1", Handle(0));
        let mut store = props::Props::default();
        store.set("kind", Prop::new(kind, Source::print("E-101", None)));
        if !mark.is_empty() {
            store.set("type_mark", Prop::new(mark, Source::print("E-101", None)));
        }
        if !mates.is_empty() {
            store.set("three_way_with", Prop::new(mates, Source::print("switch leg letters on the plans", None)));
        }
        let xdata = props::write(&tags, &store);
        let d = s.doc_mut().expect("doc");
        d.add(&Space::Model, Common { layer: "3D-Devices".into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(m)).expect("add")
    }

    fn prop_of(s: &Session, h: Handle, key: &str) -> Option<Prop> {
        s.doc().ok().and_then(|d| d.model.get(h)).and_then(|e| props::read(&e.common.xdata).get(key).cloned())
    }

    fn record_of(s: &Session, h: Handle) -> Value {
        serde_json::from_str(&prop_of(s, h, "product").map(|p| p.text()).unwrap_or_default()).unwrap_or(Value::Null)
    }

    fn products_from(s: &mut Session, tag: &str, section: &str) -> Value {
        let dir = std::env::temp_dir().join(format!("cadaddy-products-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("26 27 26 - Wiring Devices.txt");
        std::fs::write(&f, section).unwrap();
        let v = s.execute(CMD, &json!({"specs": [f.to_string_lossy()], "plumbing": false})).expect("bim.products");
        let _ = std::fs::remove_dir_all(&dir);
        v
    }

    /// Q6558: a switch's ways (its mark's 3 or 4, else its kind, else its mates on the plans)
    /// set its configuration and product; its dimming is a field of its own beside them, so a
    /// 3-way dimmer is a three-way product that dims, never a single-pole one.
    #[test]
    fn a_switchs_ways_and_its_dimming_are_both_kept() {
        let mut s = Session::new();
        let s3d = switch_el(&mut s, "switch", "S3D", "1A2", 0.0);
        let unit = switch_el(&mut s, "switch", "S3D:a", "", 20.0);
        let mated = switch_el(&mut s, "switch", "S", "1A3", 40.0);
        let plain = switch_el(&mut s, "switch", "S", "", 60.0);
        let sd = switch_el(&mut s, "switch", "SD", "", 80.0);
        let s4 = switch_el(&mut s, "switch", "S4", "", 100.0);
        let dim3 = switch_el(&mut s, "dimmer", "S3", "", 120.0);
        let worded = switch_el(&mut s, "switch", "3-WAY DIMMER", "", 140.0);
        products_from(&mut s, "ways", WIRING_DEVICES);
        let config = |h: Handle| prop_of(&s, h, "configuration").map(|p| p.text()).unwrap_or_default();
        let dims = |h: Handle| prop_of(&s, h, "dimmer").map(|p| p.text());
        for (h, want, dimmer) in [
            (s3d, "three way", true),
            (unit, "three way", true),
            (mated, "three way", false),
            (plain, "single pole", false),
            (sd, "single pole", true),
            (s4, "four way", false),
            (dim3, "three way", true),
            (worded, "three way", true),
        ] {
            let rec = record_of(&s, h);
            assert_eq!(config(h), want, "{}: {rec:#}", h.hex());
            assert_eq!(rec["resolved"]["configuration"], want, "{rec:#}");
            assert_eq!(dims(h).as_deref(), dimmer.then_some("yes"), "{}: {rec:#}", h.hex());
            assert_eq!(rec["resolved"]["dimmer"], dimmer, "{rec:#}");
            let featured = rec["resolved"]["features"].as_array().is_some_and(|f| f.iter().any(|x| x == "dimmer"));
            assert_eq!(featured, dimmer, "{rec:#}");
        }
        // The section's product of its ways: the three-way switch's makers, not the single pole's.
        let rec = record_of(&s, s3d);
        assert!(rec["required"]["product"].as_str().is_some_and(|p| p.ends_with("Three Way")), "{rec:#}");
        assert_eq!(rec["required"]["makers"], json!(["Bryant", "Leviton Manufacturing Co., Inc"]), "{rec:#}");
        // Each field says where it came from: the ways from the mark, else from the mates.
        assert_eq!(prop_of(&s, s3d, "configuration").map(|p| p.source.kind), Some(SourceKind::Print));
        assert_eq!(prop_of(&s, mated, "configuration").map(|p| p.source.doc).unwrap_or_default().as_deref(), Some("switch leg letters on the plans"));
        assert_eq!(prop_of(&s, plain, "configuration").map(|p| p.source.kind), Some(SourceKind::Computed));
    }

    /// A section with a dimmer article: a dimmer (of any ways) takes it, a plain switch never.
    #[test]
    fn a_dimmer_takes_the_sections_dimmer_and_a_switch_its_toggle() {
        let mut s = Session::new();
        let s3d = switch_el(&mut s, "switch", "S3D", "", 0.0);
        let s3 = switch_el(&mut s, "switch", "S3", "", 20.0);
        let section = format!(
            "{WIRING_DEVICES}\n--- page 9 of 9 ---\nSECTION 262726 - WIRING DEVICES\nPART 2 - PRODUCTS\n2.9 WALL-BOX DIMMERS\n\
             A. Dimmer Switches, 120 V, 20 A:\n1. Manufacturers: Subject to compliance with requirements, provide products by one of the following:\n\
             a. Maker Seven.\nb. Maker Nine.\nPART 3 - EXECUTION\n"
        );
        let v = products_from(&mut s, "dimarticle", &section);
        assert!(v["kinds_specified"].as_array().is_some_and(|k| k.iter().any(|x| x == "dimmer")), "{v:#}");
        let rec = record_of(&s, s3d);
        assert!(rec["required"]["product"].as_str().is_some_and(|p| p.to_ascii_uppercase().contains("DIMMER")), "{rec:#}");
        assert_eq!(rec["resolved"]["configuration"], "three way", "{rec:#}");
        let rec = record_of(&s, s3);
        assert!(rec["required"]["product"].as_str().is_some_and(|p| p.ends_with("Three Way")), "{rec:#}");
        assert_eq!(rec["resolved"]["dimmer"], false, "{rec:#}");
    }

    #[test]
    fn a_switchs_mark_gives_its_ways_and_dimming() {
        for (mark, kind, mates, want) in [
            ("S3D", "switch", 0, ("three way", true, true)),
            ("S3-D", "switch", 0, ("three way", true, true)),
            ("S3D:A", "switch", 0, ("three way", true, true)),
            ("3W", "switch", 0, ("three way", false, true)),
            ("S4M", "switch", 0, ("four way", false, true)),
            ("SM3", "switch", 0, ("three way", false, true)),
            ("SD3:A", "switch", 0, ("three way", true, true)),
            ("DE", "switch", 0, ("single pole", true, false)),
            ("S2", "switch", 2, ("two pole", false, true)),
            ("S1", "switch", 1, ("single pole", false, true)),
            ("SD:B", "switch", 0, ("single pole", true, false)),
            ("SK", "switch", 1, ("three way", false, false)),
            ("S", "switch", 2, ("four way", false, false)),
            ("", "3way_switch", 0, ("three way", false, false)),
            ("S", "switch", 0, ("single pole", false, false)),
            ("SWP", "switch", 0, ("single pole", false, false)),
        ] {
            assert_eq!(switch_config(mark, kind, "", mates), want, "{mark} {kind} {mates}");
        }
        assert_eq!(switch_config("S", "switch", "DEVICE TYPE DIMMER", 0), ("single pole", true, false));
    }
}
