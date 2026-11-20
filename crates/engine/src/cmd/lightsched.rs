//! Lighting from its documents (Q6144, first part): the light fixture schedule read by its grid
//! ([`super::gridtable`]), each luminaire given its type's row (basis of design, lamp, VA, voltage,
//! installation, description) with the schedule as its source, and the documents checked against
//! each other: a plan's fixture type the schedule doesn't list, a scheduled type no plan shows, a
//! submitted luminaire that isn't the schedule's basis of design (maker or catalog) — the schedule's
//! own "no substitutions" note said beside it.

use std::collections::BTreeSet;

use cadaddy_walk3d::marks::bare_mark;
use cadaddy_walk3d::{FixtureType, PoleLightType};

use super::gridtable::GridTable;

/// Whether a text is a luminaire schedule's title (`schedules.luminaire_titles`; on an
/// electrical sheet a plain `FIXTURE SCHEDULE` too), not another trade's or table's
/// (`PLUMBING FIXTURE SCHEDULE`, `LIGHTING CONTROL SCHEDULE`).
pub(crate) fn is_luminaire_title(text: &str, electrical: bool) -> bool {
    use cadaddy_mepfix::wordrules;
    let u = text.trim().to_ascii_uppercase();
    // A sentence's end is a note's, never a title's (`... ON LIGHT FIXTURE SCHEDULE.`).
    if u.len() > 80 || u.ends_with('.') || wordrules::words("schedules.not_luminaire_title_words").iter().any(|w| u.contains(w)) {
        return false;
    }
    let reference = wordrules::words("schedules.title_reference_words");
    let titled = |titles: &[&str]| {
        titles.iter().any(|w| {
            // A title, not a note that names one (`SEE SHEET X FOR FIXTURE SCHEDULE`): a few
            // words beside it at most (`LIGHT FIXTURE SCHEDULE - LEVEL 1`), none a note's.
            u.find(w).is_some_and(|at| {
                let rest = format!("{} {}", u.get(..at).unwrap_or(""), u.get(at + w.len()..).unwrap_or(""));
                let extra: Vec<&str> = rest.split(|c: char| !c.is_ascii_alphanumeric()).filter(|x| !x.is_empty()).collect();
                extra.len() <= MAX_TITLE_EXTRA_WORDS && !extra.iter().any(|x| reference.contains(x))
            })
        })
    };
    titled(wordrules::words("schedules.luminaire_titles")) || (electrical && titled(wordrules::words("schedules.electrical_luminaire_titles")))
}

/// The luminaire schedule under its title `t` on a sheet (`texts` and `segs` its texts and line
/// segments, `sheet` its name): the table under the title, else, when that table lists no types
/// (it is a legend printed between the title and the schedule, ABBREVIATIONS of `B - BASE`
/// rows), the one whose header is further down ([`super::gridtable::read_past_legend`],
/// fix-fixture-schedule-id-header-staggered).
pub(crate) fn read_schedule(
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    segs: &[(cadaddy_geom::Vec2, cadaddy_geom::Vec2)],
    t: &cadaddy_mepfix::sheet_facts::TextItem,
    sheet: &str,
) -> Option<GridTable> {
    let none = BTreeSet::new();
    let lists = |tb: &GridTable| !fixture_types(tb, &none).0.is_empty();
    let first = super::gridtable::read_at(texts, segs, t, sheet);
    if first.as_ref().is_some_and(lists) {
        return first;
    }
    super::gridtable::read_past_legend(texts, segs, t, sheet).filter(lists).or(first)
}

/// Words a luminaire schedule's title may carry beside its name (`TYPICAL`, `LEVEL 1`).
const MAX_TITLE_EXTRA_WORDS: usize = 3;

/// Upper case, each run of other characters one space, a space at each end: a phrase is in it as
/// whole words (`LLF` in ` LUM LLF `, not in ` LLFX `).
fn spaced(v: &str) -> String {
    let words: Vec<String> =
        v.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect();
    format!(" {} ", words.join(" "))
}

/// Whether a sheet prints a lighting calculation's results: a text with a word of
/// `schedules.photometric_sheet_words` (a statistics table's `AVG/MIN`, `MAX/MIN`, a
/// `CALCULATION SUMMARY`), spaces aside. A photometric plan, where the calculation program also
/// prints its own table of the luminaires it calculated with.
pub(crate) fn prints_calculation(texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> bool {
    let squeeze = |v: &str| v.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
    let words: Vec<String> = cadaddy_mepfix::wordrules::words("schedules.photometric_sheet_words").iter().map(|w| squeeze(w)).collect();
    texts.iter().take(MAX_SHEET_TEXTS).any(|t| {
        let v = squeeze(&t.value);
        words.iter().any(|w| !w.is_empty() && v.contains(w.as_str()))
    })
}

/// A sheet's texts looked at for a calculation's results, at most.
const MAX_SHEET_TEXTS: usize = 200_000;

/// Whether a luminaire table is a lighting calculation's, not the designer's schedule: its title
/// or a heading names a calculation's field (`schedules.photometric_table_words`: a light loss
/// factor, an arrangement, a photometric file), or it is printed on a sheet of a calculation's
/// results ([`prints_calculation`], `calc_sheet`) under a title naming no fixtures
/// (`schedules.designed_schedule_title_words`: that sheet's `LUMINAIRE SCHEDULE` is the
/// calculation's, a `LIGHT FIXTURE SCHEDULE` printed there the designer's).
pub(crate) fn is_calculation_table(t: &GridTable, calc_sheet: bool) -> bool {
    use cadaddy_mepfix::wordrules;
    let has = |v: &str, words: &[&str]| {
        let v = spaced(v);
        words.iter().any(|w| {
            let w = spaced(w);
            w.trim() != "" && v.contains(&w)
        })
    };
    let calc_words = wordrules::words("schedules.photometric_table_words");
    let named = std::iter::once(&t.title).chain(t.headers.iter()).any(|v| has(v, calc_words));
    named || (calc_sheet && !has(&t.title, wordrules::words("schedules.designed_schedule_title_words")))
}

/// Whether a cell reads as a type mark: short, one word, a letter in it (`A`, `F1`, `XA`), and
/// no voltage ([`voltage_shaped`]: `MVOLT`, `120V`).
fn mark_shaped(v: &str) -> bool {
    let v = bare_mark(v);
    !v.is_empty() && mark_len(v) <= MAX_MARK && !v.contains(' ') && v.chars().any(|c| c.is_ascii_alphabetic()) && !voltage_shaped(v)
}

/// A type mark's most letters (the quotes or brackets it may be printed in aside).
const MAX_MARK: usize = 6;

/// A mark's letters, the quotes or brackets round it aside: `(GS-2A)` has five
/// (fix-fixture-schedule-id-header-staggered).
fn mark_len(v: &str) -> usize {
    bare_mark(v).len()
}

/// Whether a cell is a voltage, never a type mark: a voltage word (`schedules.voltage_words`:
/// `MVOLT`, `UNV`), or a number or a pair of them (`120`, `120/277`, `347-480`) with a volt unit
/// or none (`schedules.voltage_units`: `277V`, `24VDC`).
fn voltage_shaped(v: &str) -> bool {
    use cadaddy_mepfix::wordrules;
    let u = v.trim().to_ascii_uppercase();
    if u.is_empty() || wordrules::words("schedules.voltage_words").contains(&u.as_str()) {
        return !u.is_empty();
    }
    let mut units: Vec<&str> = wordrules::words("schedules.voltage_units").to_vec();
    units.sort_by_key(|w| std::cmp::Reverse(w.len()));
    let number = units.iter().find_map(|w| u.strip_suffix(w)).unwrap_or(&u).trim_end();
    number.chars().any(|c| c.is_ascii_digit()) && number.chars().all(|c| c.is_ascii_digit() || matches!(c, '/' | '-' | '.'))
}

/// Whether column `c`'s header names `w` as a word of its own (`TYPE` in `FIXTURE TYPE`; not the
/// `TAG` in `VOLTAGE`).
fn heads(t: &GridTable, c: usize, w: &str) -> bool {
    t.headers.get(c).is_some_and(|h| h.to_ascii_uppercase().split(|ch: char| !ch.is_ascii_alphanumeric()).any(|x| x == w))
}

/// The schedule's column of type marks: the first column, left to right, headed by a type
/// heading (`schedules.luminaire_type_headings`) and by no word of another field
/// (`schedules.not_mark_heading_words`: a lamp's `TYPE` under its `LAMPS` group, a `VOLTAGE`),
/// whose cells read as marks; else the first column whose cells do; else the first a heading
/// names. The plans' tags (`plan_tags`, upper case; none: no check) are the check: when that
/// column's cells match none of them and another such column's do, that one.
fn mark_column(t: &GridTable, plan_tags: &BTreeSet<String>) -> Option<usize> {
    use cadaddy_mepfix::wordrules;
    let cells = |c: usize| -> Vec<&str> { t.rows.iter().map(|r| t.cell(r, Some(c))).filter(|v| !v.is_empty()).collect() };
    let marks = |c: usize| {
        let v = cells(c);
        !v.is_empty() && 2 * v.iter().filter(|x| mark_shaped(x)).count() > v.len()
    };
    let other_field = |c: usize| wordrules::words("schedules.not_mark_heading_words").iter().any(|w| heads(t, c, w));
    let named: Vec<usize> = (0..t.headers.len())
        .filter(|c| !other_field(*c) && wordrules::words("schedules.luminaire_type_headings").iter().any(|w| heads(t, *c, w)))
        .collect();
    let mut candidates: Vec<usize> = named.iter().copied().filter(|c| marks(*c)).collect();
    candidates.extend((0..t.headers.len()).filter(|c| !other_field(*c) && marks(*c) && !named.contains(c)));
    let on_plans = |c: usize| cells(c).iter().any(|v| plan_tags.contains(&bare_mark(v).to_ascii_uppercase()));
    let first = candidates.first().copied().or_else(|| named.first().copied());
    if plan_tags.is_empty() || first.is_none_or(on_plans) {
        return first;
    }
    candidates.into_iter().find(|c| on_plans(*c)).or(first)
}

/// The schedule's description when no column is headed `DESCRIPTION`: the first column a type
/// heading names (`schedules.luminaire_type_headings`, no word of another field's: `LUMINAIRE
/// TYPE`, not `LAMP TYPE`) that is none of the other fields' (`taken`) and whose cells describe
/// (most of them three words or more: `ROUND WALL MOUNT LED FIXTURE`), not marks.
fn described_type_column(t: &GridTable, taken: &[Option<usize>]) -> Option<usize> {
    use cadaddy_mepfix::wordrules;
    let other_field = |c: usize| wordrules::words("schedules.not_mark_heading_words").iter().any(|w| heads(t, c, w));
    (0..t.headers.len()).find(|c| {
        if taken.contains(&Some(*c)) || other_field(*c) || !wordrules::words("schedules.luminaire_type_headings").iter().any(|w| heads(t, *c, w)) {
            return false;
        }
        let cells: Vec<&str> = t.rows.iter().map(|r| t.cell(r, Some(*c))).filter(|v| !v.trim().is_empty()).collect();
        !cells.is_empty() && 2 * cells.iter().filter(|v| v.split_whitespace().count() >= 3).count() > cells.len()
    })
}

/// The schedule's column of fixtures per type (Q6701): the first column headed by a quantity word
/// (`schedules.luminaire_quantity_headings`: `QUANTITY`, `QTY`) that counts no lamps. A
/// quantity column headed by a lamp word (`schedules.lamp_column_words`: `LAMPS QTY`) or beside
/// a lamp or source column (`LAMP TYPE | QTY | WATTS`) counts lamps per fixture.
fn quantity_column(t: &GridTable) -> Option<usize> {
    use cadaddy_mepfix::wordrules;
    let lamp = |c: usize| wordrules::words("schedules.lamp_column_words").iter().any(|w| heads(t, c, w));
    (0..t.headers.len()).find(|c| {
        let counts = wordrules::words("schedules.luminaire_quantity_headings").iter().any(|w| heads(t, *c, w));
        counts && !lamp(*c) && !c.checked_sub(1).is_some_and(lamp) && !lamp(c + 1)
    })
}

/// The schedule's rows (by its columns' names), and whether its notes forbid substitutions;
/// its column of marks checked against the tags the plans print (`plan_tags`, upper case; none:
/// no check; [`mark_column`]). Marks its notes list as a scheduled type with a suffix
/// (`FIXTURES AE, BE AND CE ARE ON EMERGENCY BATTERY BACKUP` under types A, B, C) are types too:
/// their base type's row, the note beside it.
pub(crate) fn fixture_types(t: &GridTable, plan_tags: &BTreeSet<String>) -> (Vec<FixtureType>, bool) {
    let tag = mark_column(t, plan_tags);
    let maker = t.column(&["MANUFACTURER"]).or_else(|| t.column(&["BASIS"]));
    let model = t.column(&["MODEL"]).or_else(|| t.column(&["CATALOG"])).or_else(|| t.column(&["SERIES"]));
    let lamp = t.column(&["LAMP"]).or_else(|| t.column(&["SOURCE"]));
    let volts = t.column(&["VOLT"]);
    let install = t.column(&["INSTALL"]).or_else(|| t.column(&["MOUNTING"]));
    let notes = t.column(&["NOTES"]).or_else(|| t.column(&["REMARKS"]));
    let desc = t
        .column(&["DESCRIPTION"])
        .filter(|c| Some(*c) != tag)
        .or_else(|| described_type_column(t, &[tag, maker, model, lamp, volts, install, notes]));
    // A luminaire schedule describes its types: a table with no describing column (a grid of
    // linework round a note, an elevation's dimensions) is none.
    if [maker, model, lamp, volts, install, desc].iter().all(Option::is_none) {
        return (Vec::new(), false);
    }
    let qty = quantity_column(t);
    // A column a key heading names (`PLAN MARK`, `TYPE`) may number its types (`1`, `2`): a bare
    // number there is a mark, not a voltage (fix-schedule-plan-mark-header-unread).
    let keyed = tag.and_then(|c| t.headers.get(c)).is_some_and(|h| super::gridtable::key_heading(h));
    let mut out = Vec::new();
    let mut no_subs = false;
    for r in &t.rows {
        let all = r.join(" ").to_ascii_uppercase();
        if all.contains("NO SUBSTITU") {
            no_subs = true;
        }
        // The mark without the quotes or brackets it may be printed in (`"L2"`, `(DX-1)`), as the
        // plans' tags are compared (Q6745).
        let tg = bare_mark(t.cell(r, tag));
        // A type is short (`A`, `F1`, `XA`, or numbered under a key heading); a note row's text
        // isn't, nor is a voltage.
        let numbered = keyed && (1..=MAX_NUMBERED_MARK).contains(&tg.len()) && tg.chars().all(|c| c.is_ascii_digit());
        if tg.is_empty() || mark_len(tg) > MAX_MARK || tg.contains(' ') || (voltage_shaped(tg) && !numbered) {
            continue;
        }
        // The column's heading read as a row (`ID`) and a plain word (`LIGHT`, `ALL`: a note's
        // words read into the column) are no type, unless the plans print it as a tag (Q6745).
        if cadaddy_mepfix::sheet_facts::no_schedule_mark(tg) && !plan_tags.contains(&tg.to_ascii_uppercase()) {
            continue;
        }
        let lamp_text = t.cell(r, lamp).to_string();
        let va = lamp_text.split_whitespace().find_map(|w| {
            let u = w.to_ascii_uppercase();
            u.strip_suffix("VA").and_then(|n| n.trim().parse::<f64>().ok())
        });
        // A lamp line in the maker's cell (`LAMP: TECHNICAL CONSUMER PRO.`) isn't the maker.
        let mk = t.cell(r, maker);
        let mk = mk.split(" LAMP:").next().unwrap_or(mk).split(" BULB:").next().unwrap_or(mk).trim().to_string();
        out.push(FixtureType {
            tag: tg.to_ascii_uppercase(),
            manufacturer: mk,
            model: t.cell(r, model).to_string(),
            lamp: lamp_text,
            va,
            voltage: t.cell(r, volts).to_string(),
            installation: t.cell(r, install).to_string(),
            description: t.cell(r, desc).to_string(),
            notes: t.cell(r, notes).to_string(),
            source: format!("{} LIGHT FIXTURE SCHEDULE", t.sheet),
            quantity: qty.and_then(|_| t.cell(r, qty).trim().parse::<u32>().ok()).filter(|q| *q > 0 && *q < 100_000),
        });
    }
    for note in &t.notes {
        if note.to_ascii_uppercase().contains("NO SUBSTITU") {
            no_subs = true;
        }
        let tags: Vec<String> = out.iter().map(|f| f.tag.clone()).collect();
        for (variant, base) in note_variants(note, &tags) {
            if out.iter().any(|f| f.tag == variant) || out.len() >= MAX_TYPES {
                continue;
            }
            if let Some(b) = out.iter().find(|f| f.tag == base).cloned() {
                let notes = if b.notes.is_empty() { note.trim().to_string() } else { format!("{}; {}", b.notes, note.trim()) };
                out.push(FixtureType { tag: variant, notes, quantity: None, ..b });
            }
        }
    }
    (out, no_subs)
}

/// The site pole lights a luminaire table gives (Q6787): a table with an arrangement or a pole
/// column (a site lighting schedule, a lighting calculation's table), each row by the label its
/// plan prints (`SA 2@180`, spaces and all): its heads and their angle
/// ([`super::sitework::arrangement`]: its arrangement cell, else its label), the heads' mounting
/// height above grade, its pole, each head's watts. `page`: the texts of its sheet, where a note
/// may give the pole's and base's heights (`(20' POLE + 2' BASE)`), for the rows on a pole whose
/// mounting height they make.
pub(crate) fn pole_lights(t: &GridTable, page: &[cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<PoleLightType> {
    use super::sitework;
    let arrangement = t.column(&["ARRANG"]);
    let pole = t.column(&["POLE"]);
    if arrangement.is_none() && pole.is_none() {
        return Vec::new();
    }
    let label = t.column(&["LABEL"]).or_else(|| mark_column(t, &BTreeSet::new()));
    let height = t
        .column(&["MTG"])
        .or_else(|| t.column(&["MOUNTING", "HEIGHT"]))
        .or_else(|| t.column(&["MOUNTING", "HT"]))
        .or_else(|| t.headers.iter().position(|h| h.trim().eq_ignore_ascii_case("MH")));
    let watts = t.column(&["WATT"]);
    let desc = t.column(&["DESCRIPTION"]).filter(|c| Some(*c) != label);
    let qty = quantity_column(t);
    let note = page.iter().take(MAX_SHEET_TEXTS).filter(|x| x.value.to_ascii_uppercase().contains("POLE")).find_map(|x| {
        let line = line_of(page, x);

        sitework::pole_and_base_ft(&line.to_ascii_uppercase()).map(|(p, b)| (p, b, line))
    });
    let source = format!("{} {}", t.sheet, t.title.trim());
    let mut out: Vec<PoleLightType> = Vec::new();
    for r in t.rows.iter().take(MAX_TYPES) {
        let lb = t.cell(r, label).split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
        if lb.is_empty() || lb.chars().count() > MAX_POLE_LABEL || !lb.chars().any(|c| c.is_ascii_alphabetic()) || out.iter().any(|p| p.label == lb) {
            continue;
        }
        let arr = t.cell(r, arrangement).to_string();
        let pole_text = t.cell(r, pole).to_ascii_uppercase();
        // A row its pole column leaves blank (`-`, `N/A`) with no arrangement is no pole light (a
        // wall pack in a site lighting schedule).
        let blank = |v: &str| {
            v.trim().is_empty() || v.chars().all(|c| !c.is_ascii_alphanumeric()) || NOT_GIVEN.contains(&v.trim().to_ascii_uppercase().as_str())
        };
        if pole.is_some() && blank(&pole_text) && blank(&arr) {
            continue;
        }
        let (heads, spread) = sitework::arrangement(&format!("{arr} {lb}"));
        let mounting = sitework::feet_cell(t.cell(r, height));
        let fixture = lb.split(' ').next().unwrap_or("").split('@').next().unwrap_or("").to_string();
        let mut p = PoleLightType {
            fixture: if fixture.is_empty() { lb.clone() } else { fixture },
            label: lb,
            arrangement: arr,
            heads: heads.unwrap_or(1).try_into().unwrap_or(1),
            spread_deg: spread,
            mounting_height_ft: mounting,
            pole_ft: sitework::pole_height_ft(&pole_text),
            pole: pole_text,
            watts: t.cell(r, watts).split_whitespace().next().and_then(|w| w.parse::<f64>().ok()).filter(|w| w.is_finite() && *w > 0.0),
            description: t.cell(r, desc).to_string(),
            quantity: qty.and_then(|_| t.cell(r, qty).trim().parse::<u32>().ok()).filter(|q| *q > 0 && *q < 100_000),
            source: source.clone(),
            ..PoleLightType::default()
        };
        // The note's pole and base, where they make this row's mounting height (or it gives none).
        if let Some((pf, bf, text)) = &note
            && !sitework::mounts_on_building(&p.pole)
            && p.mounting_height_ft.is_none_or(|m| (m - pf - bf).abs() <= POLE_NOTE_TOLERANCE_FT)
        {
            p.pole_ft = Some(*pf);
            p.base_ft = Some(*bf);
            p.pole_source = format!("{} note \"{text}\"", t.sheet);
        }
        out.push(p);
    }
    out
}

/// The line a text is a word of: the texts of its height on its baseline either side of it,
/// left to right, a few heights apart at most (a PDF prints a note word by word).
fn line_of(page: &[cadaddy_mepfix::sheet_facts::TextItem], t: &cadaddy_mepfix::sheet_facts::TextItem) -> String {
    let h = if t.height.is_finite() && t.height > 0.0 { t.height } else { return t.value.trim().to_string() };
    let mut on: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = page
        .iter()
        .take(MAX_SHEET_TEXTS)
        .filter(|x| (x.at.y - t.at.y).abs() <= LINE_BASELINE_H * h && (x.height - h).abs() <= LINE_HEIGHT_RATIO * h && x.rotation.abs() < 0.05)
        .collect();
    on.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    // The run of words through `t`: each next one starts within a few heights of the last's end.
    let width = |x: &cadaddy_mepfix::sheet_facts::TextItem| x.value.chars().count() as f64 * x.height * LINE_CHAR_W;
    let Some(at) = on.iter().position(|x| std::ptr::eq(*x, t)) else { return t.value.trim().to_string() };
    let (mut lo, mut hi) = (at, at);
    while let (Some(k), Some(cur)) = (lo.checked_sub(1), on.get(lo)) {
        match on.get(k) {
            Some(prev) if cur.at.x - (prev.at.x + width(prev)) <= LINE_GAP_H * h => lo = k,
            _ => break,
        }
    }
    while let (Some(cur), Some(next)) = (on.get(hi), on.get(hi + 1)) {
        if next.at.x - (cur.at.x + width(cur)) <= LINE_GAP_H * h {
            hi += 1;
        } else {
            break;
        }
    }
    on.get(lo..=hi).unwrap_or_default().iter().map(|x| x.value.trim()).filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Words of one line: baselines this many heights apart at most, heights this share apart, gaps
/// this many heights at most; a character about this share of its height wide.
const LINE_BASELINE_H: f64 = 0.3;
const LINE_HEIGHT_RATIO: f64 = 0.2;
const LINE_GAP_H: f64 = 3.0;
const LINE_CHAR_W: f64 = 0.6;

/// A table cell that gives nothing.
const NOT_GIVEN: [&str; 3] = ["N/A", "NA", "NONE"];

/// A pole light's label, at most (characters): `SA 2@180`, never a note row.
const MAX_POLE_LABEL: usize = 24;
/// A note's pole and base make a row's mounting height within this (ft).
const POLE_NOTE_TOLERANCE_FT: f64 = 0.5;

/// A numbered type mark's most digits (`12`; a three-digit number there is a voltage).
const MAX_NUMBERED_MARK: usize = 2;

/// Types read from one schedule, at most.
const MAX_TYPES: usize = 400;

/// The marks a schedule note lists that are a scheduled type with a suffix, with that type:
/// a list of two or more such marks with one suffix (`AE, BE, AND CE`), or one led by a fixture
/// word (`FIXTURE AE IS ...`, `schedules.variant_lead_words`). A word that only happens to
/// start with a type's letter (`ALL`, `TO BE`) is no mark: it is in no such list.
fn note_variants(note: &str, tags: &[String]) -> Vec<(String, String)> {
    let lead = cadaddy_mepfix::wordrules::words("schedules.variant_lead_words");
    let words: Vec<String> = note
        .to_ascii_uppercase()
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '/')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    // A scheduled type and the suffix that makes `w` from it (the longest type first: `AE`
    // over `A` when both are scheduled).
    let split = |w: &str| -> Option<(String, String)> {
        let w = w.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        if !mark_shaped(w) || tags.iter().any(|t| t == w) {
            return None;
        }
        tags.iter()
            .filter(|t| w.len() > t.len() && w.len() - t.len() <= 2 && w.starts_with(t.as_str()))
            .max_by_key(|t| t.len())
            .and_then(|t| w.get(t.len()..).filter(|s| s.chars().all(|c| c.is_ascii_alphabetic())).map(|s| (t.clone(), s.to_string())))
    };
    let mut out: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        // A run of marks joined by commas, slashes, AND, OR, `&`.
        let mut run: Vec<(String, String, String)> = Vec::new();
        let mut j = i;
        while j < words.len() {
            let w = words.get(j).map_or("", String::as_str);
            if matches!(w, "AND" | "OR" | "&") {
                if run.is_empty() {
                    break;
                }
                j += 1;
                continue;
            }
            // One list has one suffix: a word after it with another (`ARE` after `AE, BE, AND
            // CE`) ends it.
            match split(w) {
                Some((base, suffix)) if run.first().is_none_or(|(_, _, s)| *s == suffix) => {
                    run.push((w.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_string(), base, suffix));
                }
                _ => break,
            }
            j += 1;
        }
        let led = i.checked_sub(1).and_then(|k| words.get(k)).is_some_and(|w| lead.contains(&w.as_str()));
        if !run.is_empty() && (run.len() >= 2 || led) {
            out.extend(run.into_iter().map(|(w, base, _)| (w, base)));
        }
        i = j.max(i + 1);
    }
    out
}

fn alnum(v: &str) -> String {
    v.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase()
}

/// Lighting brands by the maker that owns them (`lightbrands.json`).
const BRANDS: &str = include_str!("lightbrands.json");

/// The maker family a name belongs to (`Lithonia Lighting` → ACUITY), if the data knows it.
fn family(name: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(BRANDS).ok()?;
    let up = name.to_ascii_uppercase();
    v.get("families")?
        .as_object()?
        .iter()
        .find_map(|(fam, brands)| brands.as_array()?.iter().filter_map(serde_json::Value::as_str).any(|b| up.contains(b)).then(|| fam.clone()))
}

/// Two makers are one when they're brands of one maker (`lightbrands.json`), or a word of four
/// letters or more is in both (`COOPER` / `Cooper Lighting`), or one's letters hold the other's.
pub(crate) fn same_maker(a: &str, b: &str) -> bool {
    if let (Some(fa), Some(fb)) = (family(a), family(b)) {
        return fa == fb;
    }
    // Words every maker's name may carry don't make two makers one.
    let words = |v: &str| {
        v.to_ascii_uppercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() >= 4 && !cadaddy_mepfix::wordrules::words("fixtures.generic_maker_words").contains(w))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let (wa, wb) = (words(a), words(b));
    wa.iter().any(|w| wb.contains(w))
        || (!alnum(a).is_empty() && !alnum(b).is_empty() && (alnum(a).contains(&alnum(b)) || alnum(b).contains(&alnum(a))))
}

/// A submitted catalog number is the scheduled model when one holds the other's first piece (the
/// series: `ML4DM10` of `ML4DM10FSL9FS1E-TL40R2GMW`).
pub(crate) fn same_product(model: &str, catalog: &str) -> bool {
    let first = |v: &str| v.split([' ', '-', '/']).map(alnum).find(|w| w.len() >= 3).unwrap_or_default();
    let (m, c) = (alnum(model), alnum(catalog));
    if m.is_empty() || c.is_empty() {
        return true;
    }
    let (fm, fc) = (first(model), first(catalog));
    // One series with other options (`ML4DM10FSL9...` / `ML4DM10LSFL9...`): a common start of
    // six letters or more.
    let common = m.chars().zip(c.chars()).take_while(|(x, y)| x == y).count();
    common >= SERIES_LEN || (!fm.is_empty() && c.contains(&fm)) || (!fc.is_empty() && m.contains(&fc))
}

/// The letters two catalog numbers share from their start for one series.
const SERIES_LEN: usize = 6;

/// A luminaire's type from its mark (`luminaire XA` → `XA`).
pub(crate) fn type_of(mark: &str) -> String {
    let m = mark.trim();
    let m = m.strip_prefix("luminaire ").or_else(|| m.strip_prefix("LUMINAIRE ")).unwrap_or(m);
    bare_mark(m).to_ascii_uppercase()
}

/// A luminaire schedule drawn with its grid, for tests: titled `LIGHTING FIXTURE SCHEDULE` at
/// `title_x`, its columns left to right, each its group heading (empty: none), its heading and its
/// cells (a row each). A group's columns share a rule under its heading, their lines between
/// them drawn from that rule down, the heading centred over them.
#[cfg(test)]
pub(crate) fn drawn_schedule(
    title_x: f64,
    cols: &[(&str, &str, &[&str])],
) -> (Vec<cadaddy_mepfix::sheet_facts::TextItem>, Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>) {
    use cadaddy_geom::Vec2;
    let t =
        |x: f64, y: f64, v: &str, h: f64| cadaddy_mepfix::sheet_facts::TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 };
    let w = 2.0;
    let x1 = w * cols.len() as f64;
    let rows = cols.iter().map(|c| c.2.len()).max().unwrap_or(0);
    let bottom = 9.0 - 0.4 * rows as f64;
    let mut texts = vec![t(title_x, 10.0, "LIGHTING FIXTURE SCHEDULE", 0.2)];
    let mut segs = vec![(Vec2::new(0.0, 9.8), Vec2::new(x1, 9.8)), (Vec2::new(x1, 9.8), Vec2::new(x1, bottom))];
    for r in 0..=rows {
        let y = 9.0 - 0.4 * r as f64;
        segs.push((Vec2::new(0.0, y), Vec2::new(x1, y)));
    }
    for (i, (group, head, cells)) in cols.iter().enumerate() {
        let x = w * i as f64;
        let in_group = !group.is_empty() && i > 0 && cols.get(i - 1).is_some_and(|c| c.0 == *group);
        segs.push((Vec2::new(x, if in_group { 9.4 } else { 9.8 }), Vec2::new(x, bottom)));
        if group.is_empty() {
            texts.push(t(x + 0.1, 9.3, head, 0.12));
        } else {
            if !in_group {
                let span = cols.iter().skip(i).take_while(|c| c.0 == *group).count() as f64;
                segs.push((Vec2::new(x, 9.4), Vec2::new(x + w * span, 9.4)));
                texts.push(t(x + 0.5 * w * span - 0.3, 9.55, group, 0.12));
            }
            texts.push(t(x + 0.1, 9.1, head, 0.12));
        }
        for (r, v) in cells.iter().enumerate().filter(|(_, v)| !v.is_empty()) {
            texts.push(t(x + 0.1, 8.75 - 0.4 * r as f64, v, 0.12));
        }
    }
    (texts, segs)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A text on a test page, left-aligned on its baseline.
    fn page_text(v: &str, x: f64, y: f64, h: f64, rotation: f64) -> cadaddy_doc::Text {
        cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(x, y, 0.0),
            align_pt: None,
            height: h,
            value: v.into(),
            rotation,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::default(),
            valign: cadaddy_doc::VAlign::default(),
        }
    }

    /// A sheet's luminaire schedule with a legend between its title and its header
    /// (fix-fixture-schedule-id-header-staggered, the geometry of a real sheet, sheet inches; every
    /// mark, maker and note made up): the title over an ABBREVIATIONS table (`C - CEILING` rows in
    /// four code columns) beside GENERAL NOTES, then the schedule, its key column headed `ID`, its
    /// narrow columns' headings turned on their sides (COLOR TEMP, VOLTAGE, WATTS, FINISH, FIXTURE
    /// LUMENS), a group heading over its OPTION columns under a rule over those columns only, each
    /// cell boxed on its own, and descriptions wrapped onto a second and third line. `turned`: the
    /// sideways headings' rotation (read bottom to top, or top to bottom).
    fn legend_over_schedule(turned: f64) -> cadaddy_doc::Drawing {
        use cadaddy_doc::{Common, EntityKind, Line, Space};
        use cadaddy_geom::Vec3;
        let mut d = cadaddy_doc::Drawing::new_imperial();
        let mut text = |v: &str, x: f64, y: f64, h: f64, rotation: f64| {
            d.add(&Space::Model, Common::default(), EntityKind::Text(page_text(v, x, y, h, rotation))).ok();
        };
        text("LIGHTING FIXTURE SCHEDULE", 16.263, 22.530, 0.248, 0.0);
        text("ABBREVIATIONS", 14.463, 22.095, 0.248, 0.0);
        text("GENERAL NOTES", 24.883, 22.095, 0.248, 0.0);
        for (v, x) in [("MOUNTING", 8.447), ("LUMINAIRE OPTIONS", 12.198), ("FINISH", 15.942), ("DIFFUSER/LENS", 18.003)] {
            text(v, x, 21.75, 0.125, 0.0);
        }
        let codes: [[(&str, &str); 4]; 5] = [
            [("C", "CEILING"), ("DL", "DAMP LOCATION"), ("WH", "WHITE"), ("OP", "OPAL")],
            [("P", "PENDANT"), ("EM", "EMERGENCY BATTERY"), ("BK", "BLACK"), ("CL", "CLEAR")],
            [("R", "RECESSED"), ("PC", "PHOTOCELL"), ("AL", "ALUMINUM"), ("FR", "FROSTED")],
            [("S", "SURFACE"), ("WG", "WIRE GUARD"), ("BZ", "BRONZE"), ("PR", "PRISMATIC")],
            [("W", "WALL"), ("OC", "OCCUPANCY SENSOR"), ("SV", "SILVER"), ("DF", "DIFFUSE")],
        ];
        for (i, row) in codes.iter().enumerate() {
            let y = 21.477 - 0.15 * i as f64;
            for ((code, word), x) in row.iter().zip([8.465, 12.242, 15.958, 18.007]) {
                text(code, x, y, 0.079, 0.0);
                text("-", x + 0.3, y, 0.079, 0.0);
                text(word, x + 0.45, y, 0.079, 0.0);
            }
        }
        // (a legend column's own NOTES heading, no table's title)
        text("NOTES", 18.003, 18.255, 0.125, 0.0);
        for (i, v) in ["1.", "SUBMIT EACH TYPE FOR REVIEW BEFORE ORDERING.", "2.", "VERIFY CEILING TYPES BEFORE ORDERING."].iter().enumerate() {
            text(v, if i % 2 == 0 { 23.457 } else { 23.662 }, 21.795 - 0.15 * (i / 2) as f64, 0.095, 0.0);
        }
        text("MANUFACTURER (CATALOG SERIES)", 22.850, 16.740, 0.097, 0.0);
        for (v, x) in [("ID", 8.707), ("DESCRIPTION", 11.818), ("OPTION 1", 20.583), ("OPTION 2", 24.312), ("OPTION 3", 27.468)] {
            text(v, x, 15.738, 0.097, 0.0);
        }
        // A heading read top to bottom is inserted at its top, to the left of its letters.
        let side = |x: f64, len: usize| if turned > 0.0 { (x, 15.703) } else { (x - 0.097, 15.703 + 0.6 * 0.097 * len as f64) };
        for (v, x) in [("COLOR TEMP", 15.732), ("VOLTAGE", 16.432), ("WATTS", 17.165), ("FINISH", 17.897), ("FIXTURE LUMENS", 18.515)] {
            let (x, y) = side(x, v.len());
            text(v, x, y, 0.097, turned);
        }
        // Rows: (y, the cells left to right by x), then the lines wrapped under them.
        let rows: [(f64, &[(f64, &str)]); 5] = [
            (
                15.557,
                &[
                    (8.580, "(QA-1)"),
                    (11.662, "CANOPY LUMINAIRE"),
                    (15.495, "4000K"),
                    (16.147, "120/277"),
                    (17.043, "27"),
                    (17.618, "MATCH"),
                    (18.322, "3500"),
                    (20.008, "MAKER ONE (CNP-40)"),
                    (23.900, "OR APPROVED EQUAL"),
                ],
            ),
            (
                15.227,
                &[
                    (8.580, "(QB-1)"),
                    (9.297, "LED DOWNLIGHT, 0-10V DIMMING; PROVIDE WITH EMERGENCY"),
                    (15.495, "3000K"),
                    (16.147, "120/277"),
                    (17.043, "10"),
                    (17.640, "WHITE"),
                    (18.322, "1500"),
                    (19.507, "MAKER ONE (DLX6 30/10)"),
                ],
            ),
            (
                14.895,
                &[
                    (8.580, "(QB-2)"),
                    (9.393, "CYLINDER PENDANT; PROVIDE WITH EMERGENCY BATTERY"),
                    (15.495, "3000K"),
                    (16.147, "120/277"),
                    (17.043, "18"),
                    (17.640, "WHITE"),
                    (18.322, "1500"),
                    (19.378, "MAKER ONE (CYX4 30/15)"),
                ],
            ),
            (
                14.563,
                &[(8.580, "(QB-3)"), (10.907, "LED LAMP, TYPE A19, 3000K"), (15.495, "3000K"), (16.147, "120/277"), (17.080, "0"), (18.322, "1575")],
            ),
            (
                14.385,
                &[
                    (8.583, "(QX-1)"),
                    (9.287, "COMBO EMERGENCY LED EXIT SIGN, SINGLE FACE,"),
                    (16.147, "120/277"),
                    (17.043, "26"),
                    (17.637, "BLACK"),
                    (18.430, "0"),
                    (19.947, "MAKER TWO (XQ-LED)"),
                ],
            ),
        ];
        for (y, cells) in rows {
            for (x, v) in cells {
                text(v, *x, y, 0.094, 0.0);
            }
        }
        text("CEILING", 17.588, 15.410, 0.094, 0.0);
        text("BATTERY BACKUP AS SHOWN ON PLANS.", 9.762, 15.080, 0.094, 0.0);
        text("BACKUP AS SHOWN ON PLANS.", 11.013, 14.748, 0.094, 0.0);
        text("RED LETTERS, BLACK HOUSING,", 9.255, 14.238, 0.094, 0.0);
        text("CEILING/BACK MOUNTING", 11.437, 14.092, 0.094, 0.0);
        // A mark of five letters in its parentheses, its row three lines tall.
        for (v, x, y) in [
            ("(QG-2A)", 8.533, 13.902),
            ("2x2 LED RECESSED LENSED TROFFER, ACRYLIC LENS, FLUSH", 9.413, 13.902),
            ("3500K", 15.495, 13.902),
            ("120/277", 16.147, 13.902),
            ("28", 17.043, 13.902),
            ("MATCH", 17.618, 13.902),
            ("MAKER ONE (PNX 2X2 35K)", 19.550, 13.902),
            ("STEEL DOOR; MAXIMUM 3-1/4\" DEPTH", 9.300, 13.755),
            ("CEILING", 17.588, 13.755),
        ] {
            text(v, x, y, 0.094, 0.0);
        }
        let mut line = |a: (f64, f64), b: (f64, f64)| {
            let l = Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) };
            d.add(&Space::Model, Common::default(), EntityKind::Line(l)).ok();
        };
        // The title's box, the legend's and the notes' (the notes' right side runs on down).
        for y in [22.868, 22.432, 21.995, 16.875] {
            line((8.367, y), (29.353, y));
        }
        line((8.367, 22.868), (8.367, 10.005));
        line((29.353, 22.868), (29.353, 16.875));
        line((23.357, 22.432), (23.357, 16.875));
        // The schedule: its group heading's rule, its columns and its rows, a box a cell.
        line((18.720, 16.690), (29.370, 16.690));
        line((29.370, 16.875), (29.370, 10.005));
        let cols = [8.367, 9.178, 15.352, 16.018, 16.752, 17.483, 18.217, 18.720, 23.057, 26.178, 29.370];
        let rules = [16.875, 16.690, 15.690, 15.358, 15.027, 14.697, 14.517, 14.033, 13.551];
        for w in rules.windows(2) {
            for x in cols.iter().skip(1).take(cols.len() - 2) {
                // (the OPTION columns are split from the group heading's rule down)
                if w[0] > 16.8 && *x > 18.8 {
                    continue;
                }
                line((*x, w[0]), (*x, w[1]));
            }
        }
        for y in rules.iter().skip(2) {
            for w in cols.windows(2) {
                line((w[0], *y), (w[1], *y));
            }
        }
        d
    }

    /// fix-fixture-schedule-id-header-staggered: the schedule under a legend is read, not the
    /// legend: its types are its `ID` column's marks (none of the legend's codes), each with its
    /// row's description (wrapped lines joined), its voltage from the heading turned on its side
    /// and its maker from the OPTION column under the group heading; its `MATCH` / `CEILING`
    /// finish one cell; a mark of five letters in parentheses (`(QG-2A)`) is a type, kept without
    /// them (`QG-2A`, Q6745). Either way the sideways headings read.
    #[test]
    fn a_schedule_under_a_legend_is_read_by_its_id_column_and_sideways_headings() {
        for turned in [std::f64::consts::FRAC_PI_2, -std::f64::consts::FRAC_PI_2] {
            let page = legend_over_schedule(turned);
            let (types, _) = super::super::guided::fixture_schedule(&[("EL-9".to_string(), page.clone())], &|_| true, &BTreeSet::new());
            let tags: Vec<&str> = types.iter().map(|t| t.tag.as_str()).collect();
            assert_eq!(tags, ["QA-1", "QB-1", "QB-2", "QB-3", "QX-1", "QG-2A"], "{turned}: {types:#?}");
            let b1 = &types[1];
            assert_eq!(b1.description, "LED DOWNLIGHT, 0-10V DIMMING; PROVIDE WITH EMERGENCY BATTERY BACKUP AS SHOWN ON PLANS.", "{turned}");
            assert_eq!((b1.voltage.as_str(), b1.manufacturer.as_str()), ("120/277", "MAKER ONE (DLX6 30/10)"), "{turned}: {b1:#?}");
            assert_eq!(types[4].description, "COMBO EMERGENCY LED EXIT SIGN, SINGLE FACE, RED LETTERS, BLACK HOUSING, CEILING/BACK MOUNTING");
            let texts = cadaddy_mepfix::sheet_facts::texts(&page);
            let segs = super::super::gridtable::segments(&page);
            let title = texts.iter().find(|t| t.value == "LIGHTING FIXTURE SCHEDULE").cloned().unwrap_or_else(|| panic!("no title"));
            let tb = read_schedule(&texts, &segs, &title, "EL-9").unwrap_or_else(|| panic!("no table"));
            assert_eq!(
                tb.headers,
                [
                    "ID",
                    "DESCRIPTION",
                    "COLOR TEMP",
                    "VOLTAGE",
                    "WATTS",
                    "FINISH",
                    "FIXTURE LUMENS",
                    "MANUFACTURER (CATALOG SERIES) OPTION 1",
                    "MANUFACTURER (CATALOG SERIES) OPTION 2",
                    "MANUFACTURER (CATALOG SERIES) OPTION 3"
                ],
                "{turned}"
            );
            assert_eq!(tb.rows.first().and_then(|r| r.get(5)).map(String::as_str), Some("MATCH CEILING"), "{turned}: {tb:#?}");
        }
    }

    /// Another table's title between a legend and a keyed header further down ends the search:
    /// that header is the other table's, and the legend lists no types.
    #[test]
    fn the_search_past_a_legend_stops_at_another_tables_title() {
        let mut page = legend_over_schedule(std::f64::consts::FRAC_PI_2);
        let title = page_text("PANEL SCHEDULE", 14.0, 18.5, 0.248, 0.0);
        page.add(&cadaddy_doc::Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::Text(title)).ok();
        let (types, _) = super::super::guided::fixture_schedule(&[("EL-9".to_string(), page)], &|_| true, &BTreeSet::new());
        assert!(types.is_empty(), "{types:#?}");
        // Schedules side by side: a lighting schedule whose title has only notes under it reads
        // none of the keyed table under the plumbing schedule's title beside it.
        use cadaddy_mepfix::sheet_facts::TextItem;
        let at = |v: &str, x: f64, y: f64, h: f64| TextItem { value: v.into(), at: cadaddy_geom::Vec2::new(x, y), height: h, rotation: 0.0 };
        let mut texts = vec![
            at("LIGHTING FIXTURE SCHEDULE", 15.423, 22.968, 0.25),
            at("PLUMBING SCHEDULE", 25.835, 22.968, 0.25),
            at("PROVIDE EVERY FIXTURE UNLESS NOTED OTHERWISE", 14.816, 22.562, 0.125),
            at("NO SUBSTITUTIONS.", 12.584, 22.187, 0.125),
            at("SEE ELECTRICAL SHEETS.", 9.365, 22.189, 0.094),
        ];
        for (v, x) in [("ID", 23.234), ("FIXTURE DESCRIPTION", 23.861), ("MANUFACTURER", 26.113), ("MODEL", 28.113), ("REMARKS", 30.112)] {
            texts.push(at(v, x, 22.231, 0.125));
        }
        for (i, (mark, what)) in [("PZ-71", "WATER CLOSET"), ("PZ-72", "LAVATORY"), ("PZ-73", "MOP SINK")].iter().enumerate() {
            let y = 21.62 - 0.3 * i as f64;
            texts.extend([at(mark, 23.343, y, 0.094), at(what, 23.866, y, 0.094), at("MAKER THREE", 26.116, y, 0.094), at("WC-1", 28.116, y, 0.094)]);
        }
        let title = texts.first().cloned().unwrap_or_else(|| panic!("no title"));
        let read = read_schedule(&texts, &[], &title, "A-9");
        assert!(read.as_ref().is_none_or(|t| fixture_types(t, &BTreeSet::new()).0.is_empty()), "{read:#?}");
    }

    /// fix-fixture-schedule-id-header-staggered, the set's other revision (its geometry, every
    /// mark and maker made up): the sheet's title over a legend, then the schedule's own title
    /// (`... SCHEDULE - INTERIOR`), its header two lines: group headings (`LUMINAIRE`, `LAMP`,
    /// `BALLAST`, `MANUFACTURER`) over a rule boxed a cell at a time under every column but the
    /// key column, then `ID` / `TYPE` / `COLOR` / `WATTS` / `OPTION 1` with `MOUNTING` and
    /// `VOLTAGE` on their sides. The two lines are one header, so `ID` is no type; the sheet's
    /// title reads none past its legend (the schedule's own title does).
    #[test]
    fn group_headings_over_an_id_line_are_one_header() {
        use cadaddy_geom::Vec2;
        use cadaddy_mepfix::sheet_facts::TextItem;
        let at = |v: &str, x: f64, y: f64, h: f64, rotation: f64| TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation };
        let up = std::f64::consts::FRAC_PI_2;
        let mut texts = vec![
            at("LIGHTING FIXTURE SCHEDULE", 16.263, 22.623, 0.248, 0.0),
            at("ABBREVIATIONS", 14.463, 22.188, 0.248, 0.0),
            at("MOUNTING", 8.447, 21.84, 0.125, 0.0),
            at("NOTES", 18.003, 21.84, 0.125, 0.0),
            at("LIGHTING FIXTURE SCHEDULE - INTERIOR", 17.427, 16.713, 0.097, 0.0),
        ];
        for (i, (code, word)) in [("C", "CEILING"), ("R", "RECESSED"), ("W", "WALL")].iter().enumerate() {
            let y = 21.57 - 0.15 * i as f64;
            texts.extend([at(code, 8.465, y, 0.079, 0.0), at("-", 8.715, y, 0.079, 0.0), at(word, 8.890, y, 0.079, 0.0)]);
        }
        for (v, x) in [("LUMINAIRE", 11.908), ("LAMP", 15.288), ("BALLAST", 17.382), ("OPTICS", 19.543), ("MANUFACTURER (CATALOG SERIES)", 23.717)] {
            texts.push(at(v, x, 16.412, 0.097, 0.0));
        }
        for (v, x) in
            [("ID", 8.712), ("Type Image", 9.233), ("TYPE", 11.850), ("TYPE", 14.927), ("WATTS", 18.398), ("OPTION 1", 22.975), ("OPTION 2", 26.432)]
        {
            texts.push(at(v, x, 15.238, 0.097, 0.0));
        }
        texts.extend([
            at("LAMP", 15.852, 15.395, 0.097, 0.0),
            at("COLOR", 15.798, 15.243, 0.097, 0.0),
            at("MOUNTING", 14.332, 15.241, 0.097, up),
            at("VOLTAGE", 17.987, 15.241, 0.097, up),
        ]);
        let rows: [(f64, &str, &str, &str, &str, &str); 2] = [
            (15.058, "(QD-1)", "LED DOWNLIGHT; PROVIDE", "3000K", "10", "MAKER ONE (DLX6 30/10)"),
            (14.6, "(QD-2)", "LINEAR PENDANT", "3500K", "24", "MAKER TWO (LNX4)"),
        ];
        for (y, mark, desc, color, watts, maker) in rows {
            for (v, x) in [
                (mark, 8.583),
                (desc, 10.145),
                ("CR", 14.192),
                ("LED", 14.970),
                (color, 15.845),
                ("LED DRIVER", 16.600),
                ("120/277", 17.702),
                (watts, 18.558),
                (maker, 21.9),
            ] {
                texts.push(at(v, x, y, 0.094, 0.0));
            }
        }
        texts.push(at("WITH BATTERY BACKUP", 10.233, 14.912, 0.094, 0.0));
        let mut segs: Vec<(Vec2, Vec2)> = Vec::new();
        let mut line = |a: (f64, f64), b: (f64, f64)| segs.push((Vec2::new(a.0, a.1), Vec2::new(b.0, b.1)));
        for y in [22.990, 22.523, 22.088, 16.965, 16.548] {
            line((8.370, y), (29.208, y));
        }
        line((8.370, 22.990), (8.370, 14.310));
        line((29.208, 22.990), (29.208, 14.310));
        let cols = [8.370, 9.182, 10.008, 14.035, 14.535, 15.660, 16.410, 17.575, 18.303, 18.960, 20.022, 20.615, 25.946, 29.208];
        for x in cols.iter().skip(1).take(cols.len() - 2) {
            line((*x, 16.548), (*x, 14.310));
        }
        for w in cols.windows(2) {
            if w[0] >= 10.0 {
                line((w[0], 16.363), (w[1], 16.363));
            }
            for y in [15.190, 14.750, 14.310] {
                line((w[0], y), (w[1], y));
            }
        }
        let title = |v: &str| texts.iter().find(|t| t.value == v).cloned().unwrap_or_else(|| panic!("no {v}"));
        let tb = read_schedule(&texts, &segs, &title("LIGHTING FIXTURE SCHEDULE - INTERIOR"), "EL-8").unwrap_or_else(|| panic!("no table"));
        assert_eq!(
            tb.headers,
            [
                "ID",
                "Type Image",
                "LUMINAIRE TYPE",
                "MOUNTING",
                "LAMP TYPE",
                "LAMP COLOR",
                "BALLAST",
                "VOLTAGE",
                "WATTS",
                "OPTICS",
                "",
                "MANUFACTURER (CATALOG SERIES) OPTION 1",
                "OPTION 2"
            ],
            "{tb:#?}"
        );
        let (types, _) = fixture_types(&tb, &BTreeSet::new());
        let tags: Vec<&str> = types.iter().map(|t| t.tag.as_str()).collect();
        // (the marks without the parentheses they are printed in, Q6745)
        assert_eq!(tags, ["QD-1", "QD-2"], "{tb:#?}");
        assert_eq!((types[0].voltage.as_str(), types[0].manufacturer.as_str()), ("120/277", "MAKER ONE (DLX6 30/10)"));
        let sheet = read_schedule(&texts, &segs, &title("LIGHTING FIXTURE SCHEDULE"), "EL-8");
        assert!(sheet.as_ref().is_none_or(|t| fixture_types(t, &BTreeSet::new()).0.is_empty()), "{sheet:#?}");
    }

    fn table() -> GridTable {
        let row = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        GridTable {
            headers: row(&[
                "",
                "FIXTURE TAG",
                "MANUFACTURER/BASIC OF DESIGN",
                "MODEL/SERIES #",
                "LAMP/LED SOURCE",
                "VOLTAGE",
                "INSTALLATION",
                "DESCRIPTION",
                "NOTES",
            ]),
            rows: vec![
                row(&["64", "A", "COOPER", "ML4DM10FSL9FS1E-TL40R2GMW", "LED 13VA", "120", "SURFACE/CEILING", "PUBLIC SPACES", "2,3,5"]),
                row(&[
                    "",
                    "G",
                    "ILLUMINATION LIGHTING LAMP: TECHNICAL CONSUMER PRO.",
                    "D-10413-08 L3G9D2527K x2",
                    "LED 6VA",
                    "120",
                    "SURFACE",
                    "CORRIDOR WALL SCONCE",
                    "",
                ]),
                row(&["", "", "NOTES: 5. NO SUBSTITUIONS OF VENDORS OR PRODUCTS ON LIGHTFIXTURES UNLESS APPROVED", "", "", "", "", "", ""]),
            ],
            sheet: "E-2".into(),
            ..GridTable::default()
        }
    }

    #[test]
    fn a_fixture_schedule_gives_each_type_and_its_no_substitutions_note() {
        let (types, no_subs) = fixture_types(&table(), &BTreeSet::new());
        assert!(no_subs);
        assert_eq!(types.len(), 2);
        assert_eq!((types[0].tag.as_str(), types[0].manufacturer.as_str(), types[0].va), ("A", "COOPER", Some(13.0)));
        assert_eq!(types[1].manufacturer, "ILLUMINATION LIGHTING");
    }

    /// fix-lum-fixture-schedule-not-read: a schedule whose column of marks is headed FIXTURE (no
    /// TAG, TYPE or MARK) gives its types; SERIES is the model, REMARKS the notes; a note listing
    /// a scheduled type with a suffix (`AE, BE, AND CE`) adds those types, a word that only starts
    /// with a type's letter (`ALL`, `TO BE`, `ARE`) doesn't.
    #[test]
    fn marks_under_a_fixture_heading_and_the_variants_a_note_lists_are_types() {
        let row = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let t = GridTable {
            headers: row(&["FIXTURE", "DESCRIPTION", "MANUFACTURER", "SERIES", "REMARKS"]),
            rows: vec![
                row(&["A", "LINEAR FIXTURE", "MAKER ONE", "SER-1 8", "MOUNTED TO STRUCTURE"]),
                row(&["B", "RECESSED CAN", "MAKER TWO", "CAN-5", "WET LOCATION"]),
                row(&["C", "WALL PACK", "MAKER THREE", "WP-40", ""]),
            ],
            sheet: "A-2".into(),
            title: "LIGHT FIXTURE SCHEDULE".into(),
            notes: vec!["NOTE:".into(), "1. FIXTURES AE, BE, AND CE ARE ON EMERGENCY BATTERY BACKUP".into(), "2. ALL LIGHTS TO BE LED, TYP.".into()],
            ..GridTable::default()
        };
        let (types, no_subs) = fixture_types(&t, &BTreeSet::new());
        assert!(!no_subs);
        let tags: Vec<&str> = types.iter().map(|f| f.tag.as_str()).collect();
        assert_eq!(tags, ["A", "B", "C", "AE", "BE", "CE"]);
        let a = &types[0];
        assert_eq!(
            (a.description.as_str(), a.manufacturer.as_str(), a.model.as_str(), a.notes.as_str()),
            ("LINEAR FIXTURE", "MAKER ONE", "SER-1 8", "MOUNTED TO STRUCTURE")
        );
        let be = &types[4];
        assert_eq!((be.description.as_str(), be.model.as_str()), ("RECESSED CAN", "CAN-5"));
        assert_eq!(be.notes, "WET LOCATION; 1. FIXTURES AE, BE, AND CE ARE ON EMERGENCY BATTERY BACKUP");
        // One mark led by a fixture word counts; the same mark in passing words doesn't.
        let tags = ["A".to_string(), "B".to_string()];
        assert_eq!(note_variants("TYPE AX IS DIMMED", &tags), vec![("AX".to_string(), "A".to_string())]);
        assert!(note_variants("ALL LIGHTS TO BE LED", &tags).is_empty());
        assert!(note_variants("SEE NOTES AND AREA PLANS", &tags).is_empty());
        // A column headed TYPE that holds lamp types is passed over for the one holding marks.
        let t = GridTable {
            headers: row(&["MARK", "LAMP TYPE", "DESCRIPTION"]),
            rows: vec![row(&["F1", "LED 3500K", "DOWNLIGHT"]), row(&["F2", "LED 4000K", "TROFFER"])],
            ..GridTable::default()
        };
        assert_eq!(fixture_types(&t, &BTreeSet::new()).0.iter().map(|f| f.tag.as_str()).collect::<Vec<_>>(), ["F1", "F2"]);
        // A grid with mark-shaped cells but no describing column is no luminaire schedule.
        let t = GridTable { headers: row(&["", "", ""]), rows: vec![row(&["EQ", "EQ", "8' - 0\""]), row(&["EQ", "", ""])], ..GridTable::default() };
        assert!(fixture_types(&t, &BTreeSet::new()).0.is_empty());
    }

    /// A luminaire schedule's title on any sheet; a plain FIXTURE SCHEDULE on an electrical sheet
    /// only; never another trade's or table's, nor a note that names one.
    #[test]
    fn a_luminaire_schedules_title_is_told_from_notes_and_other_tables() {
        assert!(is_luminaire_title("LIGHT FIXTURE SCHEDULE", false));
        assert!(is_luminaire_title("LUMINAIRE SCHEDULE - LEVEL 2", false));
        assert!(is_luminaire_title("Lighting Fixture Schedule", false));
        assert!(!is_luminaire_title("FIXTURE SCHEDULE", false));
        assert!(is_luminaire_title("FIXTURE SCHEDULE", true));
        assert!(!is_luminaire_title("PLUMBING FIXTURE SCHEDULE", true));
        assert!(!is_luminaire_title("LIGHTING CONTROL SCHEDULE", true));
        assert!(!is_luminaire_title("SWITCH. SEE ARCH SHEET X-2 FOR FIXTURE SCHEDULE.", true));
        assert!(!is_luminaire_title("REFER TO THE LIGHT FIXTURE SCHEDULE ON SHEET X-2 FOR TYPES", false));
        assert!(!is_luminaire_title("ON LIGHT FIXTURE SCHEDULE.", false));
        assert!(!is_luminaire_title("SEE LIGHT FIXTURE SCHEDULE", false));
        assert!(!is_luminaire_title("PER LUMINAIRE SCHEDULE", false));
    }

    #[test]
    fn makers_and_products_compare_by_their_words_and_series() {
        assert!(same_maker("COOPER", "Cooper Lighting Solutions"));
        assert!(!same_maker("COOPER", "Lithonia Lighting"));
        assert!(!same_maker("ILLUMINATION LIGHTING", "Lithonia Lighting"));
        assert!(same_product("ML4DM10FSL9FS1E-TL40R2GMW", "ML4DM10FSL9FS1E"));
        assert!(!same_product("SMX6RLSFS010", "LDN6 40/10"));
        assert!(same_product("ML4DM10FSL9FS1E-TL40R2GMW", "ML4DM10LSFL9FS1E/TL40R2GMW"));
        assert!(!same_product("CS71SD", "CX71SD"));
        assert!(same_maker("LITHONIA", "ACUITY"));
        assert!(!same_maker("SIGNIFY", "COOPER LIGHTING SOLUTIONS"));
        assert_eq!(type_of("luminaire XA"), "XA");
    }

    /// The schedule of fix-lum-schedule-type-column-wrong, its columns in one order or another:
    /// the fixture's TYPE, QTY, DESCRIPTION, MANUFACTURER, the lamp's TYPE and COLOR under a LAMPS
    /// group heading, and VOLTAGE (MVOLT, 120, UNV).
    fn lamps_schedule(order: &[usize]) -> GridTable {
        let cols: [(&str, &str, &[&str]); 7] = [
            ("", "TYPE", &["A", "B", "S"]),
            ("", "QTY", &["6", "4", "2"]),
            ("", "DESCRIPTION", &["RECESSED DOWNLIGHT", "SCONCE", "LINEAR STRIP"]),
            ("", "MANUFACTURER", &["MAKER ONE", "MAKER TWO", "MAKER ONE"]),
            ("LAMPS", "TYPE", &["LED", "LED", "LED"]),
            ("LAMPS", "COLOR", &["3000K", "-", "4000K"]),
            ("", "VOLTAGE", &["MVOLT", "120", "UNV"]),
        ];
        let cols: Vec<(&str, &str, &[&str])> = order.iter().map(|i| cols[*i]).collect();
        let (texts, segs) = drawn_schedule(0.2, &cols);
        let title = texts.first().cloned().unwrap_or_else(|| panic!("no title"));
        super::super::gridtable::read_at(&texts, &segs, &title, "X-6").unwrap_or_else(|| panic!("no table: {texts:?}"))
    }

    /// fix-site-poles-followup: a schedule with no DESCRIPTION column describes its types under a
    /// group's TYPE (`LUMINAIRE` over `TYPE`): that column is the description, in either column
    /// order; the lamp's TYPE never is, and the marks are read without their brackets (Q6745).
    #[test]
    fn a_luminaire_type_column_of_phrases_is_the_description() {
        let cols: [(&str, &str, &[&str]); 5] = [
            ("", "ID", &["(Q-1)", "(Q-2)", "(Q3)"]),
            ("LUMINAIRE", "TYPE", &["SMALL CANOPY LUMINAIRE", "EXTERIOR WALL PACK; TYPE III OPTICS", "LED POLE LIGHT, SINGLE HEAD"]),
            ("", "MOUNTING", &["CS", "WS", "PL"]),
            ("LAMP", "TYPE", &["LED", "LED", "LED"]),
            ("", "VOLTAGE", &["120/277", "120/277", "120/277"]),
        ];
        for order in [[0, 1, 2, 3, 4], [0, 3, 4, 2, 1]] {
            let picked: Vec<(&str, &str, &[&str])> = order.iter().map(|i| cols[*i]).collect();
            let (texts, segs) = drawn_schedule(0.2, &picked);
            let title = texts.first().cloned().unwrap_or_else(|| panic!("no title"));
            let t = super::super::gridtable::read_at(&texts, &segs, &title, "X-7").unwrap_or_else(|| panic!("no table: {texts:?}"));
            let (types, _) = fixture_types(&t, &BTreeSet::new());
            let got: Vec<(&str, &str, &str)> = types.iter().map(|f| (f.tag.as_str(), f.description.as_str(), f.installation.as_str())).collect();
            assert_eq!(
                got,
                [
                    ("Q-1", "SMALL CANOPY LUMINAIRE", "CS"),
                    ("Q-2", "EXTERIOR WALL PACK; TYPE III OPTICS", "WS"),
                    ("Q3", "LED POLE LIGHT, SINGLE HEAD", "PL")
                ],
                "{order:?}: {:?}",
                t.headers
            );
        }
    }

    /// fix-lum-schedule-type-column-wrong: the marks are the first column headed TYPE that is no
    /// lamp's (under its LAMPS group heading), in either column order; a voltage (MVOLT, 120,
    /// UNV) is never a mark, and the TAG inside VOLTAGE is no heading.
    #[test]
    fn the_marks_are_the_first_type_column_never_a_lamps_type_or_a_voltage() {
        for order in [[0, 1, 2, 3, 4, 5, 6], [4, 5, 6, 1, 0, 2, 3]] {
            let t = lamps_schedule(&order);
            let lamp_type = t.headers.iter().position(|h| h == "LAMPS TYPE");
            assert!(lamp_type.is_some() && t.headers.iter().any(|h| h == "LAMPS COLOR"), "{order:?}: {:?}", t.headers);
            assert_eq!(t.headers.iter().filter(|h| *h == "TYPE").count(), 1, "{order:?}: {:?}", t.headers);
            let (types, _) = fixture_types(&t, &BTreeSet::new());
            let tags: Vec<&str> = types.iter().map(|f| f.tag.as_str()).collect();
            assert_eq!(tags, ["A", "B", "S"], "{order:?}: {t:#?}");
            let a = &types[0];
            assert_eq!(
                (a.quantity, a.voltage.as_str(), a.lamp.as_str(), a.description.as_str()),
                (Some(6), "MVOLT", "LED", "RECESSED DOWNLIGHT"),
                "{order:?}"
            );
        }
        // Read by words: TAG is in VOLTAGE's letters, not one of its words.
        let t = lamps_schedule(&[0, 1, 2, 3, 4, 5, 6]);
        assert!(!heads(&t, 6, "TAG") && heads(&t, 0, "TYPE") && heads(&t, 4, "TYPE"));
        // Headings with no rule under their group: the leftmost TYPE.
        let row = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let t = GridTable {
            headers: row(&["VOLTAGE", "TYPE", "DESCRIPTION", "TYPE", "COLOR"]),
            rows: vec![row(&["120V", "F1", "DOWNLIGHT", "LED", "3000K"]), row(&["277V", "F2", "TROFFER", "LED", "4000K"])],
            ..GridTable::default()
        };
        assert_eq!(fixture_types(&t, &BTreeSet::new()).0.iter().map(|f| f.tag.as_str()).collect::<Vec<_>>(), ["F1", "F2"]);
    }

    /// Q6745: a schedule's marks printed in quotes or brackets (`"L2"`, `(DX-1)`, `“RF14”`) are the
    /// marks inside them, as the plans' tags are compared; its key column's heading read as a row
    /// (`ID`) and the words of a note read into the column (`LIGHT`, `ALL`, `CONT`) are no types,
    /// unless the plans print the word as a tag (`EXIT`).
    #[test]
    fn marks_in_quotes_or_brackets_are_the_marks_inside_and_headings_and_words_are_no_types() {
        let row = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let t = GridTable {
            headers: row(&["TYPE", "MANUFACTURER", "DESCRIPTION"]),
            rows: vec![
                row(&["ID", "MANUFACTURER", "DESCRIPTION"]),
                row(&["\"L2\"", "MAKER ONE", "RECESSED DOWNLIGHT"]),
                row(&["(DX-1)", "MAKER TWO", "LINEAR PENDANT"]),
                row(&["\u{201C}RF14\u{201D}", "MAKER ONE", "WALL SCONCE"]),
                row(&["LIGHT", "VERIFY", "THE FIXTURES WITH THE OWNER"]),
                row(&["ALL", "FIXTURES", "TO BE LED"]),
                row(&["CONT", "", "CONTINUOUS ROW"]),
                row(&["X", "MAKER THREE", "EXIT SIGN"]),
                row(&["EXIT", "MAKER THREE", "EXIT SIGN, DOUBLE FACE"]),
            ],
            ..GridTable::default()
        };
        let tags = |plan: &[&str]| -> Vec<String> {
            let plan_tags: BTreeSet<String> = plan.iter().map(|p| p.to_string()).collect();
            fixture_types(&t, &plan_tags).0.into_iter().map(|f| f.tag).collect()
        };
        assert_eq!(tags(&[]), ["L2", "DX-1", "RF14", "X"]);
        assert_eq!(tags(&["L2", "EXIT"]), ["L2", "DX-1", "RF14", "X", "EXIT"]);
        // A luminaire's mark as its device carries it.
        assert_eq!((type_of("luminaire (DX-1)"), type_of("\"L2\"")), ("DX-1".to_string(), "L2".to_string()));
    }

    /// Q6701: the fixtures per type are the QUANTITY column, never a QTY that counts lamps (beside
    /// the lamp or source column, or under a LAMPS heading); a schedule with only a lamps' QTY
    /// gives no quantity, and a lone QTY by the type's own columns is the fixtures'.
    #[test]
    fn the_quantity_is_the_fixtures_column_never_the_lamps_qty() {
        let row = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let qty = |headers: &[&str], cells: &[&str]| {
            let t = GridTable { headers: row(headers), rows: vec![row(cells)], ..GridTable::default() };
            fixture_types(&t, &BTreeSet::new()).0.first().and_then(|f| f.quantity)
        };
        assert_eq!(
            qty(
                &["TYPE", "DESCRIPTION", "MANUFACTURER", "SOURCE", "QTY", "WATTS", "VOLTS", "QUANTITY"],
                &["L1", "PENDANT", "MAKER ONE", "LED", "16", "40", "120", "5"]
            ),
            Some(5)
        );
        assert_eq!(qty(&["TYPE", "QUANTITY", "DESCRIPTION", "LAMP", "QTY"], &["E", "12", "EMERGENCY HEAD", "LED", "2"]), Some(12));
        assert_eq!(
            qty(&["TYPE", "DESCRIPTION", "LAMP TYPE", "QTY", "VOLTAGE"], &["X1", "EXIT SIGN", "LED", "3", "120"]),
            None,
            "the lamps' QTY alone"
        );
        assert_eq!(qty(&["TYPE", "DESCRIPTION", "LAMPS QTY", "VOLTAGE"], &["X1", "EXIT SIGN", "3", "120"]), None, "under a LAMPS heading");
        assert_eq!(qty(&["TYPE", "QTY", "DESCRIPTION", "MANUFACTURER"], &["A", "6", "DOWNLIGHT", "MAKER ONE"]), Some(6));
        assert_eq!(qty(&["MARK", "DESCRIPTION", "QUANT.", "VOLTAGE"], &["B", "SCONCE", "4", "120"]), Some(4));
    }

    #[test]
    fn a_voltage_is_never_a_type_mark() {
        for v in ["MVOLT", "mvolt", "UNV", "120", "277V", "120/277", "347-480", "24VDC", "120 V", "208VAC"] {
            assert!(voltage_shaped(v), "{v}");
            assert!(!mark_shaped(v), "{v}");
        }
        for v in ["A", "AE", "F1", "V1", "XA", "S2", "LED", "(QG-2A)"] {
            assert!(!voltage_shaped(v), "{v}");
            assert!(mark_shaped(v), "{v}");
        }
        // (the parentheses round a mark aside, its letters still count)
        assert!(!mark_shaped("(LONGMARK)") && !mark_shaped("QG-2AB1"));
    }

    /// The plans' tags check the column: when the first type column's cells are on no plan and
    /// another column's are, that one; with no tags, or tags that match it, the first.
    #[test]
    fn the_plans_tags_pick_the_column_of_marks() {
        let row = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let t = GridTable {
            headers: row(&["TYPE", "FIXTURE", "DESCRIPTION"]),
            rows: vec![row(&["L1", "A", "DOWNLIGHT"]), row(&["L2", "B", "SCONCE"])],
            ..GridTable::default()
        };
        let tags = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<BTreeSet<String>>();
        let marks = |p: &BTreeSet<String>| fixture_types(&t, p).0.into_iter().map(|f| f.tag).collect::<Vec<_>>();
        assert_eq!(marks(&BTreeSet::new()), ["L1", "L2"]);
        assert_eq!(marks(&tags(&["A", "B", "ZZ"])), ["A", "B"]);
        assert_eq!(marks(&tags(&["L2"])), ["L1", "L2"]);
        assert_eq!(marks(&tags(&["QQ"])), ["L1", "L2"], "no column on the plans: the first");
    }

    /// fix-fixture-schedule-wrong-table: a lighting calculation's table is told by a heading or
    /// title naming a calculation's field (as whole words), or by a title naming no fixtures on a
    /// sheet of a calculation's results; the designer's schedule is not, wherever it is printed.
    #[test]
    fn a_lighting_calculations_table_is_told_from_the_designers_schedule() {
        let row = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let table = |title: &str, headers: &[&str]| GridTable { title: title.into(), headers: row(headers), ..GridTable::default() };
        let designed = table("LIGHT FIXTURE SCHEDULE", &["MARK", "MANUFACTURER", "MODEL", "VOLTAGE", "WATTS"]);
        assert!(!is_calculation_table(&designed, false));
        assert!(!is_calculation_table(&designed, true), "the designer's schedule on a photometric plan");
        assert!(is_calculation_table(&table("LUMINAIRE SCHEDULE", &["SYMBOL", "QTY", "Light Loss Factor", "DESCRIPTION"]), false));
        assert!(is_calculation_table(&table("LUMINAIRE SCHEDULE", &["LABEL", "Lum. Watts"]), false));
        assert!(!is_calculation_table(&table("LUMINAIRE SCHEDULE", &["TYPE", "LLFX", "DESCRIPTION"]), false), "a word of its own");
        assert!(is_calculation_table(&table("LUMINAIRE SCHEDULE", &["LABEL", "QTY", "DESCRIPTION"]), true));
        let t =
            |v: &str| cadaddy_mepfix::sheet_facts::TextItem { value: v.into(), at: cadaddy_geom::Vec2::new(0.0, 0.0), height: 0.1, rotation: 0.0 };
        assert!(prints_calculation(&[t("PARKING LOT"), t("Max / Min")]));
        assert!(!prints_calculation(&[t("LIGHTING PLAN"), t("MINIMUM 1 FC AT EGRESS")]));
    }

    /// Q6787: a lighting calculation's luminaire table (SYMBOL | QTY | LABEL | ARRANGEMENT | LLF |
    /// DESCRIPTION | LUM. WATTS | EPA | MTG HEIGHT | POLE TYPE) gives the site pole lights by the
    /// labels its plan prints (a label with its arrangement in it, spaces and all): each one's
    /// heads and their angle, the heads' height above grade, the pole, each head's watts. The
    /// sheet's note gives the pole and the base where they make a row's mounting height; a light
    /// on the building takes none.
    #[test]
    fn a_calculation_tables_arrangement_and_mounting_height_are_its_pole_lights() {
        let row = |c: &[&str]| c.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let tb = GridTable {
            headers: row(&["Symbol", "Qty", "Label", "Arrangement", "LLF", "Description", "Lum. Watts", "EPA", "Mtg Height", "Pole Type"]),
            rows: vec![
                row(&["", "4", "SA 2@180", "BACK-BACK", "0.850", "AREA LIGHT TYPE 4", "110", "0.555", "22", "SQ-20-STEEL"]),
                row(&["", "1", "SA", "SINGLE", "0.850", "AREA LIGHT TYPE 4", "110", "1.110", "22", "SQ-20-STEEL"]),
                row(&["", "1", "SA@90", "2 @ 90 degrees", "0.850", "AREA LIGHT TYPE 4", "110", "1.110", "22", "SQ-20-STEEL"]),
                row(&["", "2", "WB", "SINGLE", "0.850", "WALL LIGHT", "40", "0.555", "14", "on building"]),
                row(&["", "3", "WP", "", "0.850", "WALL PACK", "20", "0.555", "", "N/A"]),
            ],
            sheet: "E-7".into(),
            title: "Luminaire Schedule".into(),
            ..GridTable::default()
        };
        // The sheet's note, printed word by word (as a PDF may), and another line under it.
        let word = |v: &str, x: f64, y: f64| cadaddy_mepfix::sheet_facts::TextItem {
            value: v.into(),
            at: cadaddy_geom::Vec2::new(x, y),
            height: 0.1,
            rotation: 0.0,
        };
        let note = [
            word("(20'", 1.0, 1.0),
            word("Pole", 1.4, 1.0),
            word("+", 1.8, 1.0),
            word("2'", 1.95, 1.0),
            word("Base)", 2.2, 1.0),
            word("Pole Fixtures Are Full Cutoff", 1.0, 0.8),
        ];
        let poles = pole_lights(&tb, &note);
        let got: Vec<(&str, &str, u32, Option<f64>, Option<f64>)> =
            poles.iter().map(|p| (p.label.as_str(), p.fixture.as_str(), p.heads, p.spread_deg, p.mounting_height_ft)).collect();
        assert_eq!(
            got,
            [
                ("SA 2@180", "SA", 2, Some(180.0), Some(22.0)),
                ("SA", "SA", 1, None, Some(22.0)),
                ("SA@90", "SA", 2, Some(90.0), Some(22.0)),
                ("WB", "WB", 1, None, Some(14.0))
            ],
            "{poles:#?}"
        );
        let sa = poles.first().unwrap_or_else(|| panic!("{poles:#?}"));
        assert_eq!((sa.pole_ft, sa.base_ft, sa.watts, sa.quantity), (Some(20.0), Some(2.0), Some(110.0), Some(4)));
        assert_eq!((sa.pole.as_str(), sa.description.as_str(), sa.source.as_str()), ("SQ-20-STEEL", "AREA LIGHT TYPE 4", "E-7 Luminaire Schedule"));
        assert!(sa.pole_source.contains("(20' Pole + 2' Base)"), "{sa:?}");
        let wb = poles.last().unwrap_or_else(|| panic!("{poles:#?}"));
        assert_eq!((wb.pole.as_str(), wb.pole_ft, wb.base_ft), ("ON BUILDING", None, None));
        // A schedule with neither an arrangement nor a pole column gives none.
        assert!(pole_lights(&table(), &[]).is_empty());
    }
}
