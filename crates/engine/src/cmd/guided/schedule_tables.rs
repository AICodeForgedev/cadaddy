//! Schedules and tables: fixture, panel and legend tables read off the sheets.

use super::*;

/// The per-type table (Q6159): for each unit type, what its typical views show by kind (each
/// symbol read in them, taken as the model takes it: the kind its stamped copies ended with) and
/// what each room of the type holds by kind (what was stamped into it and what the floor's own
/// plans put inside its outline; a device two trades' plans showed at one place is both: the
/// copies that `merged` into another hold their own symbol's place).
pub(super) fn unit_type_table(
    job: &GuidedJob,
    typical: &TypicalMarks,
    devices: &[super::readers::ReadDevice],
    merged: &[super::readers::ReadDevice],
) -> Vec<super::unitmarks::TypeLine> {
    let rooms = job_rooms(job);
    let final_kind: std::collections::HashMap<&str, String> = devices
        .iter()
        .chain(merged.iter())
        .filter(|dv| !dv.handle.is_empty())
        .map(|dv| (dv.handle.as_str(), super::unitmarks::kind_of(dv)))
        .collect();
    let level_key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let mut table: BTreeMap<String, (BTreeMap<String, usize>, Vec<BTreeMap<String, usize>>)> = BTreeMap::new();
    for (id, (words, views)) in &typical.types {
        let mut shown: BTreeMap<String, usize> = BTreeMap::new();
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for (sheet, r) in views {
            for (i, dv) in job.devices.iter().enumerate() {
                if sheet_key(&dv.sheet) != *sheet
                    || !(dv.at[0] >= r[0] && dv.at[0] <= r[2] && dv.at[1] >= r[1] && dv.at[1] <= r[3])
                    || !seen.insert(i)
                {
                    continue;
                }
                // A symbol none of whose copies the model took (a keynote's box read as a receptacle) is none.
                let kind = if dv.handle.is_empty() { Some(super::unitmarks::kind_of(dv)) } else { final_kind.get(dv.handle.as_str()).cloned() };
                if let Some(k) = kind {
                    *shown.entry(k).or_default() += 1;
                }
            }
        }
        let mut held = Vec::new();
        for (ri, (name, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == *words) {
            let label = stamped_room(name, number, ri);
            let mut by: BTreeMap<String, usize> = BTreeMap::new();
            for dv in devices {
                let mine = if dv.room.is_empty() {
                    level_key(&dv.level) == level_key(level) && cadaddy_geom::point_in_polygon(outline, cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]))
                } else {
                    dv.room == label && dv.level == *level
                };
                if mine {
                    *by.entry(super::unitmarks::kind_of(dv)).or_default() += 1;
                }
            }
            for dv in merged.iter().filter(|dv| dv.room == label && dv.level == *level) {
                *by.entry(super::unitmarks::kind_of(dv)).or_default() += 1;
            }
            held.push(by);
        }
        if !held.is_empty() {
            table.insert(id.clone(), (shown, held));
        }
    }
    super::unitmarks::type_table(&table)
}

/// Rooms listed in the unit plumbing finding's text, at most (the report lists them all).
pub(super) const MAX_PLUMBING_OFF_LISTED: usize = 30;

/// A row of a symbol list (`FIRE ALARM SYMBOL LIST`: SYMBOL, DESCRIPTION, MOUNTING): the mark in
/// its symbol (with its subscript: `SR`), what it is, and where it mounts.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SymbolRow {
    pub(super) mark: String,
    pub(super) description: String,
    /// On the ceiling (`CEIL./WALL`), else at this centre height (inches) when the row gives one.
    pub(super) ceiling: bool,
    pub(super) inches: Option<f64>,
    /// The row's mounting words and its sheet, for the device's notes.
    pub(super) doc: String,
}

/// A symbol list's rows at most (per table).
pub(super) const MAX_SYMBOL_ROWS: usize = 60;

/// The symbol lists on the sheets: a table headed SYMBOL, DESCRIPTION and MOUNTING, each row's
/// letters in the symbol column joined left to right (an `S` with its subscript `R` is `SR`). A
/// mark two rows give (`H` a heat detector and a horn) is left out: which one is not known.
pub(super) fn symbol_list_rows(pages: &[(String, cadaddy_doc::Drawing)]) -> Vec<SymbolRow> {
    let mut out: Vec<SymbolRow> = Vec::new();
    let mut twice: BTreeSet<String> = BTreeSet::new();
    for (sheet, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        let upper = |t: &cadaddy_mepfix::sheet_facts::TextItem| t.value.trim().to_ascii_uppercase();
        // Heights to the bottom of the item unless noted, when the sheet says so.
        let to_bottom = texts.iter().any(|t| {
            let u = upper(t);
            u.contains("MOUNTING HEIGHTS TO BOTTOM")
        });
        for head in texts.iter().filter(|t| upper(t) == "MOUNTING") {
            let h = head.height.max(1e-6);
            let on_row = |t: &&cadaddy_mepfix::sheet_facts::TextItem, y: f64| (t.at.y - y).abs() <= 0.5 * h;
            let Some(desc_head) = texts
                .iter()
                .filter(|t| on_row(t, head.at.y) && upper(t) == "DESCRIPTION" && t.at.x < head.at.x)
                .max_by(|a, b| a.at.x.total_cmp(&b.at.x))
            else {
                continue;
            };
            let Some(sym_head) = texts
                .iter()
                .filter(|t| on_row(t, head.at.y) && upper(t) == "SYMBOL" && t.at.x < desc_head.at.x)
                .max_by(|a, b| a.at.x.total_cmp(&b.at.x))
            else {
                continue;
            };
            // The descriptions: words between the symbol column and halfway to the mounting
            // column's heading, below the heading, row after row (a gap of more than 4 rows ends
            // the table).
            let mut descs: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
                .iter()
                .filter(|t| {
                    t.at.y < head.at.y - 0.5 * h
                        && t.at.x > sym_head.at.x + h
                        && t.at.x < (desc_head.at.x + head.at.x) / 2.0
                        && t.value.trim().chars().count() > 3
                })
                .collect();
            descs.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            let mut last_y = head.at.y;
            for d in descs.into_iter().take(MAX_SYMBOL_ROWS) {
                if last_y - d.at.y > 4.0 * h * 1.5 {
                    break;
                }
                last_y = d.at.y;
                let dh = d.height.max(1e-6);
                let mut letters: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
                    .iter()
                    .filter(|t| {
                        let v = t.value.trim();
                        v.chars().count() <= 2
                            && v.chars().all(|c| c.is_ascii_uppercase())
                            && (t.at.y - d.at.y).abs() <= 0.6 * dh
                            && t.at.x < d.at.x
                            && t.at.x > sym_head.at.x - 3.0 * h
                            && (0.6..=1.5).contains(&(t.height / dh))
                    })
                    .collect();
                if letters.is_empty() {
                    continue;
                }
                letters.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
                let mark: String = letters.iter().map(|t| t.value.trim()).collect();
                let mounting = texts
                    .iter()
                    .filter(|t| on_row(t, d.at.y) && t.at.x >= head.at.x - 3.0 * h)
                    .min_by(|a, b| a.at.x.total_cmp(&b.at.x))
                    .map(|t| t.value.trim().to_string())
                    .unwrap_or_default();
                let mu = mounting.to_ascii_uppercase();
                let ceiling = mu.contains("CEIL");
                let inches = (!ceiling)
                    .then(|| super::propfill::mount_height_in(&format!("{mounting} AFF")))
                    .flatten()
                    .map(|i| {
                        if mu.contains("TO TOP") {
                            i - HALF_BOX_IN
                        } else if mu.contains("TO BOTTOM") || to_bottom {
                            i + HALF_BOX_IN
                        } else {
                            i
                        }
                    })
                    .filter(|i| *i > 0.0 && *i < 240.0);
                if out.iter().any(|r| r.mark == mark) || twice.contains(&mark) {
                    out.retain(|r| r.mark != mark);
                    twice.insert(mark);
                    continue;
                }
                out.push(SymbolRow {
                    mark,
                    description: d.value.trim().to_string(),
                    ceiling,
                    inches,
                    doc: format!("{sheet} symbol list: {}", if mounting.is_empty() { d.value.trim() } else { mounting.as_str() }),
                });
            }
        }
    }
    out
}

/// Each fire alarm device whose mark a symbol list row gives: its description (`device_type`),
/// and its ceiling or its height when it has none. How many.
pub(super) fn apply_symbol_list(sp: &mut cadaddy_walk3d::BuildingSpec, rows: &[SymbolRow]) -> usize {
    let mut n = 0;
    for t in sp.tags.iter_mut().filter(|t| t.id.starts_with("device:") && t.kind == "fire_alarm_device").take(MAX_STAMPED * 4) {
        let mark = t.fields.get("type").map(|f| f.value.trim().to_ascii_uppercase()).unwrap_or_default();
        let Some(row) = rows.iter().find(|r| r.mark == mark) else { continue };
        // An appliance the approved fire alarm shop drawing gives is its legend's (Q6495); an
        // initiating device that took only its loop address keeps the design's row.
        if t.fields.contains_key("nac_circuit") {
            continue;
        }
        t.set("device_type", format!("{} {mark}", row.description.to_ascii_lowercase()), "legend");
        t.set("legend", row.description.clone(), "legend");
        let has = |t: &cadaddy_walk3d::tags::ElementTag, k: &str| t.fields.get(k).is_some_and(|f| !f.value.trim().is_empty());
        if row.ceiling && !has(t, "mount") {
            t.set("mount", "ceiling", "legend");
        } else if let Some(i) = row.inches
            && !has(t, "mount_height_in")
            && !has(t, "mount")
        {
            let i = super::mountlist::as_written(&row.doc).map_or(i, |(given, _)| given);
            t.set("mount_height_in", format!("{}", (i * 100.0).round() / 100.0), "legend");
            t.set("mount_height_note", row.doc.clone(), "legend");
        }
        n += 1;
    }
    n
}

/// Why a mark that labels a pipe line is no device.
pub(super) const PIPE_LINE_LABEL_WHY: &str =
    "a pipe line's label (its system's letters, printed in the line's breaks or along it): no device or fixture";

/// Whether a mark on a plan that isn't electrical labels a pipe line (Q6894) rather than tagging
/// a device: its legend row (`row`, when one lists it) names a line type (`FILTERED WATER
/// PIPING`: rules data `pipes.legend_line_words`), or, on a plumbing plan, it is a pipe
/// system's letters (`FW`, `GW`, `CW`: `pipes.system_letters`) and no legend row makes it a
/// device (`EWF  ELECTRIC WATER FOUNTAIN` would).
pub(super) fn pipe_line_label(tag: &str, row: Option<&cadaddy_mepfix::device_types::LegendRow>, plumbing: bool) -> bool {
    let line_row = |r: &cadaddy_mepfix::device_types::LegendRow| {
        let words: Vec<String> = r.description.split(|c: char| !c.is_ascii_alphanumeric()).map(str::to_ascii_uppercase).collect();
        cadaddy_mepfix::wordrules::words("pipes.legend_line_words").iter().any(|w| words.iter().any(|x| x == w))
    };
    if row.is_some_and(line_row) {
        return true;
    }
    let t = tag.trim();
    plumbing
        && !t.is_empty()
        && cadaddy_mepfix::wordrules::pairs("pipes.system_letters").iter().any(|(code, _)| code.eq_ignore_ascii_case(t))
        && row.is_none_or(|r| legend_kind(&r.description).is_none())
}

pub(super) fn row_kind(row: &cadaddy_mepfix::device_types::LegendRow, plumbing: bool) -> Option<(&'static str, &'static str)> {
    let table = row.table.to_ascii_uppercase();
    // A plumbing fixture schedule's row: a plumbing fixture (its own schedule names it later).
    if table.contains("PLUMBING") || (plumbing && table.contains("FIXTURE")) {
        return Some(("plumbing fixture", "IfcSanitaryTerminal"));
    }
    let fixtures = !plumbing
        && !table.contains("PLUMBING")
        && cadaddy_mepfix::wordrules::words("schedules.luminaire_table_words").iter().any(|w| table.contains(w));
    // A luminaire schedule's row is a luminaire (Q6701): the words of its description (`INSTALLED
    // ONTO JUNCTION BOX`, `WITH RECEPTACLE`, `INTEGRAL OCCUPANCY SENSOR`) say how it is mounted or
    // what it carries, never another kind. A lighting kind (an exit sign) still names it closer.
    if let Some(k) = legend_kind(&row.description)
        && (!fixtures || k.1 == "IfcLightFixture")
    {
        return Some(k);
    }
    let desc = row.description.to_ascii_uppercase();
    if fixtures || cadaddy_mepfix::wordrules::words("fixtures.luminaire_words").iter().any(|w| desc.contains(w)) {
        return Some(("luminaire", "IfcLightFixture"));
    }
    if cadaddy_mepfix::wordrules::words("schedules.equipment_table_words").iter().any(|w| table.contains(w)) {
        return Some(("equipment connection", ""));
    }
    None
}

/// Whether a schedule row's words carry electrical data (Q6880): a voltage, phase, amps, kW, HP
/// or VA by a number (`115V`, `27.0 KW`, `1/2 HP`, `120/208`), a NEMA configuration (`5-15P`,
/// `14-50R`), or words that say it is wired (`HARDWIRED`, `CIRCUIT`, `PROVIDE POWER`): rules data
/// `schedules.electrical_data_units`, `schedules.electrical_data_words`. A food-service row of a
/// work table, a wire shelf or a sink (its category, size, maker and model) carries none.
pub(super) fn row_has_electrical_data(description: &str) -> bool {
    let u = description.to_ascii_uppercase();
    if cadaddy_mepfix::wordrules::words("schedules.electrical_data_words").iter().any(|w| contains_word(&u, w)) {
        return true;
    }
    let units = cadaddy_mepfix::wordrules::words("schedules.electrical_data_units");
    let tokens: Vec<&str> = u.split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '(' || c == ')').filter(|t| !t.is_empty()).collect();
    let number = |t: &str| !t.is_empty() && t.chars().any(|c| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '/');
    for (i, t) in tokens.iter().enumerate() {
        // A NEMA configuration: digits, a dash, digits, P or R (`5-15P`, `L14-30R`).
        let bare = t.strip_prefix('L').unwrap_or(t);
        if let Some((a, b)) = bare.split_once('-')
            && !a.is_empty()
            && a.chars().all(|c| c.is_ascii_digit())
            && let Some(n) = b.strip_suffix('P').or_else(|| b.strip_suffix('R'))
            && !n.is_empty()
            && n.chars().all(|c| c.is_ascii_digit())
        {
            return true;
        }
        // A voltage pair (`120/208`, `120/240V`).
        if let Some((a, b)) = t.trim_end_matches('V').split_once('/')
            && [a, b].iter().all(|p| p.len() == 3 && p.chars().all(|c| c.is_ascii_digit()))
        {
            return true;
        }
        // A number with its unit, written together (`115V`, `20A`) or apart (`27.0 KW`).
        let digits = t.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '/').count();
        if digits > 0
            && let Some(unit) = t.get(digits..)
            && number(t.get(..digits).unwrap_or(""))
            && units.contains(&unit)
        {
            return true;
        }
        // Apart, a one-letter unit is no unit (`1200 W ELM`, a street in a title block's
        // address on the row's line).
        if number(t) && tokens.get(i + 1).is_some_and(|n| n.len() > 1 && units.contains(n)) {
            return true;
        }
    }
    false
}

/// Item-numbered tables looked at per page, at most.
pub(super) const MAX_ITEM_TABLES: usize = 16;
/// An item-numbered table's rows looked at, at most.
pub(super) const MAX_ITEM_ROWS: usize = 200;
/// How far under its heading an item table's `ITEM` column header is looked for (heading heights).
pub(super) const ITEM_HEADER_DEPTH_H: f64 = 30.0;
/// How far left and right of its heading an item table's `ITEM` header may stand (heading
/// heights): a title is centred over a wide table.
pub(super) const ITEM_HEADER_REACH_H: f64 = 80.0;
/// A gap between two items' rows wider than this many of their text heights ends the table
/// (a schedule leaves blank lines between its rows).
pub(super) const ITEM_ROW_GAP_H: f64 = 24.0;
/// How far right of its item number a row's words reach (item text heights).
pub(super) const ITEM_ROW_REACH_H: f64 = 160.0;

/// The rows of the equipment schedules that number their items (Q6880): a table whose heading
/// names an equipment schedule (rules data `schedules.equipment_table_words`: `KITCHEN
/// ELECTRICAL SCHEDULE`), its first column headed `ITEM` and holding bare item numbers (`12`,
/// `21B`) that the plans tag with a letter before them (`K12`). Each row's words left to right
/// on its line, by its item number.
pub(super) fn item_schedule_rows(texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> BTreeMap<String, cadaddy_mepfix::device_types::LegendRow> {
    let words = cadaddy_mepfix::wordrules::words("schedules.equipment_table_words");
    let upper = |t: &cadaddy_mepfix::sheet_facts::TextItem| t.value.trim().to_ascii_uppercase();
    let item_key = |v: &str| {
        let v = v.trim();
        let digits = v.chars().take_while(char::is_ascii_digit).count();
        (1..=3).contains(&digits) && v.len() - digits <= 1 && v.chars().skip(digits).all(|c| c.is_ascii_uppercase())
    };
    let mut out = BTreeMap::new();
    let headings = texts.iter().filter(|t| {
        let u = upper(t);
        u.contains("SCHEDULE") && u.len() <= 60 && words.iter().any(|w| u.contains(w)) && t.height.is_finite() && t.height > 0.0
    });
    for h in headings.take(MAX_ITEM_TABLES) {
        let hh = h.height;
        // Each `ITEM` column under it (a two-sided schedule has two, side by side).
        let headers: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
            .iter()
            .filter(|t| {
                let u = upper(t);
                (u == "ITEM" || u.starts_with("ITEM ") || u.starts_with("ITEM#"))
                    && t.at.y < h.at.y
                    && h.at.y - t.at.y <= ITEM_HEADER_DEPTH_H * hh
                    && (t.at.x - h.at.x).abs() <= ITEM_HEADER_REACH_H * hh
                    && t.height.is_finite()
                    && t.height > 0.0
            })
            .take(MAX_ITEM_TABLES)
            .collect();
        for item in headers {
            let ih = item.height;
            let mut keys: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
                texts.iter().filter(|t| t.at.y < item.at.y && (t.at.x - item.at.x).abs() <= 2.0 * ih && item_key(&t.value)).collect();
            keys.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            let mut last_y = item.at.y;
            for k in keys.into_iter().take(MAX_ITEM_ROWS) {
                let kh = k.height.max(1e-6);
                if last_y - k.at.y > ITEM_ROW_GAP_H * kh.max(ih) {
                    break;
                }
                last_y = k.at.y;
                let mut row: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
                    .iter()
                    .filter(|t| {
                        !std::ptr::eq(*t, k) && (t.at.y - k.at.y).abs() <= 0.5 * kh && t.at.x > k.at.x && t.at.x - k.at.x <= ITEM_ROW_REACH_H * kh
                    })
                    .collect();
                row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
                let mut description = row.iter().map(|t| t.value.trim()).filter(|v| !v.is_empty()).collect::<Vec<_>>().join(" ");
                if description.len() > MAX_ITEM_DESCRIPTION {
                    let cut = (0..=MAX_ITEM_DESCRIPTION).rev().find(|i| description.is_char_boundary(*i)).unwrap_or(0);
                    description.truncate(cut);
                }
                if description.chars().any(char::is_alphabetic) {
                    out.entry(k.value.trim().to_string())
                        .or_insert(cadaddy_mepfix::device_types::LegendRow { table: h.value.trim().to_string(), description });
                }
            }
        }
    }
    out
}

/// Longest description kept from an item table's row.
pub(super) const MAX_ITEM_DESCRIPTION: usize = 200;
/// Marks of one letter prefix an electrical plan prints that name an item table's numbers, at
/// least, before that prefix is read as the items' tag (`K12`, `K21B`, `K30`: item 12, 21B, 30).
pub(super) const MIN_ITEM_FAMILY: usize = 3;

/// The marks an electrical plan prints for an item-numbered schedule's rows (Q6880): each mark of
/// one to three letters before an item number of `items` (`K30` for item `30`), where at least
/// [`MIN_ITEM_FAMILY`] marks of that prefix do; marks `listed` already (a legend's or another
/// schedule's own row) keep theirs. Each mark with its item's row.
pub(super) fn item_marks<'a>(
    marks: impl Iterator<Item = &'a str>,
    items: &BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)>,
    listed: &dyn Fn(&str) -> bool,
) -> BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)> {
    let mut by_prefix: BTreeMap<String, BTreeMap<String, (String, cadaddy_mepfix::device_types::LegendRow)>> = BTreeMap::new();
    for m in marks {
        let m = m.trim().to_ascii_uppercase();
        let letters = m.chars().take_while(char::is_ascii_uppercase).count();
        if !(1..=3).contains(&letters) || listed(&m) {
            continue;
        }
        let (prefix, rest) = m.split_at(letters);
        if let Some(row) = items.get(rest) {
            by_prefix.entry(prefix.to_string()).or_default().insert(m.clone(), row.clone());
        }
    }
    by_prefix.into_values().filter(|f| f.len() >= MIN_ITEM_FAMILY).flatten().collect()
}

/// Whether `text` holds `word` as whole words (not inside another word).
fn contains_word(text: &str, word: &str) -> bool {
    let w = word.trim();
    if w.is_empty() {
        return false;
    }
    let bytes = text.as_bytes();
    text.match_indices(w).any(|(i, _)| {
        let before = i.checked_sub(1).and_then(|j| bytes.get(j)).is_none_or(|b| !b.is_ascii_alphanumeric());
        let after = bytes.get(i + w.len()).is_none_or(|b| !b.is_ascii_alphanumeric());
        before && after
    })
}

/// Whether a schedule row is a piece of equipment that carries no electrical data (Q6880): a row
/// of an equipment schedule (a food-service equipment schedule's work table, shelf, rack or sink)
/// that [`row_kind`] would make an equipment connection only by its table's title, with nothing in
/// its words that names a device or gives a voltage, a load, a plug or a circuit. Such a row is
/// an electrical connection only where an electrical sheet lists or draws its mark.
pub(super) fn unpowered_equipment_row(row: &cadaddy_mepfix::device_types::LegendRow) -> bool {
    row_kind(row, false) == Some(("equipment connection", ""))
        && legend_kind(&row.description).is_none()
        && !row_has_electrical_data(&row.description)
}

/// The mechanical equipment a mark tags (`HP`, `HP3`) with its number (`HP-3`): the mark's own
/// digits, else a one- or two-digit number printed by the mark (an equipment tag's number under
/// its letters; a room's three-digit number by its name is none).
/// None for a mark that tags no equipment.
pub(super) fn equipment_of(tag: &str, texts: &[cadaddy_mepfix::sheet_facts::TextItem], tag_at: Option<(cadaddy_geom::Vec2, f64)>) -> Option<String> {
    let t = tag.trim().to_ascii_uppercase();
    let letters: String = t.chars().take_while(char::is_ascii_alphabetic).collect();
    if !cadaddy_mepfix::wordrules::words("equipment.tags").contains(&letters.as_str()) {
        return None;
    }
    let digits: String = t.chars().skip(letters.len()).collect();
    if !digits.is_empty() {
        return Some(format!("{letters}-{digits}"));
    }
    let number = tag_at.and_then(|(p, h)| {
        texts
            .iter()
            .filter(|x| {
                let v = x.value.trim();
                (1..=2).contains(&v.len()) && v.chars().all(|c| c.is_ascii_digit()) && x.at.dist(p) <= 3.0 * h
            })
            .min_by(|a, b| a.at.dist(p).total_cmp(&b.at.dist(p)))
            .map(|x| x.value.trim().to_string())
    });
    Some(number.map_or(letters.clone(), |n| format!("{letters}-{n}")))
}

/// The text printed round a mark (nearest first, the mark itself left out), for a question.
pub(super) fn near_text(texts: &[cadaddy_mepfix::sheet_facts::TextItem], tag: &str, at: cadaddy_geom::Vec2, h: f64) -> String {
    let reach = NEAR_TEXT_H * h;
    let mut near: Vec<(f64, &str)> = texts
        .iter()
        .filter(|t| t.at.dist(at) <= reach && !t.value.trim().eq_ignore_ascii_case(tag.trim()))
        .map(|t| (t.at.dist(at), t.value.trim()))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = near.iter().take(NEAR_TEXTS).map(|(_, v)| *v).collect::<Vec<_>>().join(" | ");
    if out.len() > NEAR_TEXT_LEN {
        let cut = (0..=NEAR_TEXT_LEN).rev().find(|i| out.is_char_boundary(*i)).unwrap_or(0);
        out.truncate(cut);
    }
    out
}

/// A device whose mark no known list names: its kind from the row of a legend or schedule that
/// speaks for its sheet (`row`: the sheet it is on and the row), else from the equipment its mark
/// tags; still nothing, the text printed round it, for the question it becomes.
pub(super) fn resolve_mark(
    dv: &mut super::readers::ReadDevice,
    row: Option<(&str, &cadaddy_mepfix::device_types::LegendRow)>,
    plumbing: bool,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    tag_at: Option<(cadaddy_geom::Vec2, f64)>,
) {
    if let Some((sheet, r)) = row
        && let Some((kind, ifc)) = row_kind(r, plumbing)
    {
        dv.kind = kind.into();
        dv.ifc_class = ifc.into();
        dv.kind_source = format!("{sheet} {}: {} {}", r.table, dv.tag, r.description).trim().to_string();
        return;
    }
    if let Some(equipment) = equipment_of(&dv.tag, texts, tag_at) {
        dv.kind = "equipment connection".into();
        dv.kind_source = format!("{} mechanical equipment tag {equipment}", dv.sheet);
        dv.equipment = equipment;
        return;
    }
    // A row names it, but no known kind: the kind is the row's own words.
    if let Some((sheet, r)) = row
        && mint_kind(dv, sheet, r)
    {
        return;
    }
    let (at, h) = tag_at.unwrap_or((cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]), NEAR_TEXT_DEFAULT_H));
    dv.near = near_text(texts, &dv.tag, at, h);
}

/// A device whose legend or schedule row names no known kind takes the row's own words as its
/// kind (`legend:night light`), the row as its source. Whether it did.
pub(super) fn mint_kind(dv: &mut super::readers::ReadDevice, sheet: &str, r: &cadaddy_mepfix::device_types::LegendRow) -> bool {
    let Some(kind) = super::inventory::legend_kind(&r.description) else { return false };
    dv.kind = kind;
    dv.kind_source = format!("{sheet} {}: {} {}", r.table, dv.tag.trim(), r.description).trim().to_string();
    true
}

/// Whether a device's mark is still of no kind: no reader, legend or known list said what it is.
pub(super) fn unresolved_mark(dv: &super::readers::ReadDevice) -> bool {
    matches!(dv.kind.as_str(), "" | "device") && super::readers::device_kind(&dv.tag) == "device"
}

/// Load names a mark is looked for among, at most per page.
pub(super) const MAX_LOAD_TEXTS: usize = 20_000;
/// How far right of a load name its row's description reaches, in text heights.
pub(super) const LOAD_ROW_H: f64 = 40.0;

/// The devices still of no kind, resolved off the pages of the electrical and mechanical sheets
/// that aren't plans: a legend's or schedule's row for the mark (the electrical legend sheet, the
/// light fixture and equipment schedules; an electrical sheet's marks by both, a mechanical
/// sheet's by the mechanical), else the load a panel schedule names with it (`HP-3 HEAT PUMP`).
/// How many took a kind.
pub(super) fn kinds_from_pages(job: &GuidedJob, devices: &mut [super::readers::ReadDevice]) -> usize {
    use cadaddy_mepfix::device_types::{LegendRow, read_legend};
    type Rows = BTreeMap<String, (String, LegendRow)>;
    let read = |discipline: &str| -> (Rows, Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)>) {
        let mut rows = Rows::new();
        let mut pages = Vec::new();
        for (number, page) in non_plan_pages(job, discipline) {
            let texts = cadaddy_mepfix::sheet_facts::texts(&page);
            for (k, row) in read_legend(&texts).rows {
                rows.entry(k).or_insert_with(|| (number.clone(), row));
            }
            if texts.iter().any(|t| t.value.to_ascii_uppercase().contains("PANEL")) {
                pages.push((number, texts.into_iter().take(MAX_LOAD_TEXTS).collect()));
            }
        }
        (rows, pages)
    };
    let electrical_sheet = |dv: &super::readers::ReadDevice| {
        let number = dv.sheet.split('/').next().unwrap_or(&dv.sheet);
        job.sheet_regions
            .iter()
            .find(|r| r.number.eq_ignore_ascii_case(number))
            .map_or_else(|| number.trim().to_ascii_uppercase().starts_with('E'), |r| r.discipline.eq_ignore_ascii_case("E"))
    };
    let mechanical_sheet = |dv: &super::readers::ReadDevice| {
        let number = dv.sheet.split('/').next().unwrap_or(&dv.sheet);
        job.sheet_regions
            .iter()
            .find(|r| r.number.eq_ignore_ascii_case(number))
            .map_or_else(|| number.trim().to_ascii_uppercase().starts_with('M'), |r| r.discipline.eq_ignore_ascii_case("M"))
    };
    if !devices.iter().any(|dv| unresolved_mark(dv) && (electrical_sheet(dv) || mechanical_sheet(dv))) {
        return 0;
    }
    let (e_rows, panels) = read("E");
    let (m_rows, _) = read("M");
    let mut n = 0usize;
    for dv in devices.iter_mut().filter(|dv| unresolved_mark(dv)) {
        let (e, m) = (electrical_sheet(dv), mechanical_sheet(dv));
        let tag = dv.tag.trim().to_string();
        let row = if e {
            e_rows.get(&tag).or_else(|| m_rows.get(&tag))
        } else if m {
            m_rows.get(&tag)
        } else {
            None
        };
        if let Some((sheet, r)) = row
            && let Some((kind, ifc)) = row_kind(r, false)
        {
            dv.kind = kind.into();
            dv.ifc_class = ifc.into();
            dv.kind_source = format!("{sheet} {}: {tag} {}", r.table, r.description).trim().to_string();
            n += 1;
            continue;
        }
        if !e {
            if let Some((sheet, r)) = row
                && mint_kind(dv, sheet, r)
            {
                n += 1;
            }
            continue;
        }
        // A panel schedule's load named by the mark (or its equipment's tag): that load's row.
        let names: Vec<String> = if dv.equipment.is_empty() { vec![tag.clone()] } else { vec![dv.equipment.clone(), tag.clone()] };
        let load = panels.iter().find_map(|(sheet, texts)| {
            names.iter().find_map(|name| {
                let t = texts.iter().find(|t| t.value.split(|c: char| c.is_whitespace() || c == ',').any(|w| w.trim().eq_ignore_ascii_case(name)))?;
                let h = t.height.max(1e-6);
                let mut row: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
                    texts.iter().filter(|x| (x.at.y - t.at.y).abs() <= 0.5 * h && x.at.x >= t.at.x && x.at.x - t.at.x <= LOAD_ROW_H * h).collect();
                row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
                let description = row.iter().map(|x| x.value.trim()).collect::<Vec<_>>().join(" ");
                Some((sheet.clone(), description))
            })
        });
        if let Some((sheet, description)) = load {
            let row = LegendRow { table: "panel schedule".into(), description: description.clone() };
            let kind = row_kind(&row, false).or_else(|| equipment_load(&description).then_some(("equipment connection", "")));
            if let Some((kind, ifc)) = kind {
                dv.kind = kind.into();
                dv.ifc_class = ifc.into();
                dv.kind_source = format!("{sheet} panel schedule load: {description}");
                n += 1;
                continue;
            }
        }
        // A legend's row names it, in words no known kind fits.
        if let Some((sheet, r)) = row
            && mint_kind(dv, sheet, r)
        {
            n += 1;
        }
    }
    n
}

/// Whether a panel schedule's load is a piece of equipment (its connection is the device).
pub(super) fn equipment_load(description: &str) -> bool {
    let u = description.to_ascii_uppercase();
    cadaddy_mepfix::wordrules::words("equipment.load_words").iter().any(|w| u.contains(w))
}

/// What each mark that needed resolving resolved to and from where (`HP: equipment connection
/// from E-5 mechanical equipment tag HP-3, 1`), and the marks still unresolved (`C: UNRESOLVED,
/// 12`), for the job's report.
pub(super) fn designation_report(devices: &[super::readers::ReadDevice]) -> Vec<String> {
    let mut by: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    for dv in devices {
        if unresolved_mark(dv) {
            *by.entry((dv.tag.clone(), "UNRESOLVED".into(), dv.sheet.clone())).or_default() += 1;
        } else if super::readers::device_kind(&dv.tag) == "device" && !dv.kind_source.is_empty() {
            let source = dv.kind_source.split(':').next().unwrap_or("").to_string();
            *by.entry((dv.tag.clone(), dv.kind.clone(), source)).or_default() += 1;
        }
    }
    by.into_iter().take(MAX_REPORTED_MARKS).map(|((tag, kind, source), n)| format!("{tag}: {kind} from {source}, {n}")).collect()
}

/// Designations listed in the job's report, at most.
pub(super) const MAX_REPORTED_MARKS: usize = 200;

/// The text height assumed round a mark whose own tag kept no height.
pub(super) const NEAR_TEXT_DEFAULT_H: f64 = 6.0;

/// A legend row's device kind and IFC class from its description (`DUPLEX RECEPTACLE - NEMA
/// 5-20R`: a receptacle, `IfcOutlet`). None for a row that names no device (a mounting height
/// note, a circuit designation, a fixture that the luminaire schedule types).
/// Most drops one data outlet's mark counts.
pub(super) const MAX_DROPS: u32 = 12;
/// Where a drop-count mark's meaning comes from.
pub(super) const DROP_COUNT_RULE: &str =
    "drafting convention: a data outlet's drop count printed by its symbol, rule data devices.drop_count_suffixes";

/// The drops a data outlet's mark counts (`2D`: two drops; rule data `devices.drop_count_suffixes`
/// gives the letters after the number), 1 to [`MAX_DROPS`].
pub(super) fn drop_count(tag: &str) -> Option<u32> {
    let t = tag.trim().to_ascii_uppercase();
    let digits: String = t.chars().take_while(char::is_ascii_digit).collect();
    let rest = t.get(digits.len()..)?;
    if digits.is_empty() || digits.len() > 2 || !cadaddy_mepfix::wordrules::words("devices.drop_count_suffixes").contains(&rest) {
        return None;
    }
    digits.parse::<u32>().ok().filter(|n| (1..=MAX_DROPS).contains(n))
}

/// A device's mounting by the legend row that gave it its kind (`sheet`'s `row`): `CEILING
/// MOUNTED` (its `mounting` note), else the height the row writes (`WALL MOUNTED 8' TO 10' AFF`,
/// `MOUNTED AT 12' TO 18' FROM GROUND LEVEL`: a range is set at its middle, the usual choice, the
/// range kept in the note). A height it already has stays.
pub(super) fn legend_mounting(dv: &mut super::readers::ReadDevice, sheet: &str, row: &cadaddy_mepfix::device_types::LegendRow) {
    let up = row.description.to_ascii_uppercase();
    let source = format!("{sheet} {}: {} {}", row.table, dv.tag.trim(), row.description).trim().to_string();
    if up.contains("CEILING MOUNTED") || up.contains("CEILING-MOUNTED") {
        dv.notes.push(("mounting".into(), "ceiling".into()));
        return;
    }
    if dv.aff_in.is_some() {
        return;
    }
    if let Some((lo, hi)) = height_range_in(&up) {
        dv.aff_in = Some(0.5 * (lo + hi));
        dv.aff_note = format!("{source} (the middle of {}' to {}'; the trade may set it anywhere in that range)", lo / 12.0, hi / 12.0);
    } else if let Some(z) = super::validate_height::aff_inches(&up) {
        dv.aff_in = Some(z);
        dv.aff_note = source;
    }
}

/// A mounting height range a text writes in feet (`8' TO 10' AFF`, `12' TO18' FROM GROUND`), with
/// a mounting word in it (rule data `devices.mounting_height_words`): (low, high) inches, 6 in to
/// 20 ft.
pub(super) fn height_range_in(up: &str) -> Option<(f64, f64)> {
    let mounted = cadaddy_mepfix::wordrules::words("devices.mounting_height_words").iter().any(|w| up.contains(w));
    if !mounted {
        return None;
    }
    // Each `<number>'` in order, with where it ends.
    let b = up.as_bytes();
    let mut feet: Vec<(f64, usize, usize)> = Vec::new();
    let mut i = 0;
    while i < b.len() && feet.len() < 16 {
        // A number starts after no digit, point or letter (`TO18'`: after `TO` all the same).
        let after = i
            .checked_sub(1)
            .and_then(|j| b.get(j))
            .is_none_or(|p| !(p.is_ascii_digit() || *p == b'.') && (!p.is_ascii_alphabetic() || up.get(..i).is_some_and(|h| h.ends_with("TO"))));
        if b.get(i).is_some_and(u8::is_ascii_digit) && after {
            let start = i;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            if b.get(i) == Some(&b'\'')
                && let Some(n) = up.get(start..i).and_then(|t| t.parse::<f64>().ok())
            {
                feet.push((n * 12.0, start, i + 1));
            }
        }
        i += 1;
    }
    feet.windows(2).find_map(|w| {
        let ((lo, _, end), (hi, start, _)) = (w.first()?, w.get(1)?);
        let between = up.get(*end..*start)?.trim();
        let joined = between == "TO" || between == "-";
        (joined && *lo >= 6.0 && *hi <= 240.0 && lo < hi).then_some((*lo, *hi))
    })
}

pub(crate) fn legend_kind(description: &str) -> Option<(&'static str, &'static str)> {
    let u = description.to_ascii_uppercase();
    let has = |w: &str| u.contains(w);
    if cadaddy_mepfix::wordrules::words("devices.legend_not_device_words").iter().any(|w| has(w)) {
        return None;
    }
    cadaddy_mepfix::wordrules::first_rule("devices.legend_kind", has).map(|r| (r.value, r.also))
}

/// Words of a keynote's first sentence looked at for the device it names.
pub(super) const MAX_KEYNOTE_KIND_WORDS: usize = 12;

/// The device a keynote names first (`AIR CURTAIN RECEPTACLE, COORDINATE ... SWITCH ...`: a
/// receptacle, not the switch named after it): the shortest run of its first sentence's words
/// that a legend row's description would be read as ([`legend_kind`], rules data). None: the
/// note names no device (Q6672).
pub(crate) fn keynote_kind(text: &str) -> Option<(&'static str, &'static str)> {
    let first = text.split('.').next().unwrap_or(text);
    let words: Vec<&str> = first.split_whitespace().take(MAX_KEYNOTE_KIND_WORDS).collect();
    (1..=words.len()).find_map(|n| words.get(..n).and_then(|w| legend_kind(&w.join(" "))))
}

/// Whether a device kind is a piece of equipment another trade provides (a kind an equipment tag
/// names: `equipment.kind_by_tag_prefix`, rules data): an electrical plan's mark for it is its
/// connection, not the equipment.
pub(super) fn served_equipment_kind(kind: &str) -> bool {
    cadaddy_mepfix::wordrules::pairs("equipment.kind_by_tag_prefix").iter().any(|(_, k)| *k == kind)
}

/// A keynote marker on a sheet's plan and its note (Q6672).
#[derive(Clone, Debug)]
pub(super) struct KeyedNote {
    /// The note's number, the marker's middle and its number's height.
    pub(super) number: String,
    pub(super) at: cadaddy_geom::Vec2,
    pub(super) number_h: f64,
    /// `<sheet> keynote <n>: <text>`.
    pub(super) cite: String,
    /// The device the note names ([`keynote_kind`]).
    pub(super) kind: Option<(&'static str, &'static str)>,
}

/// An equipment tag's number is printed under its letters, its middle at most this many of the
/// tag's text heights below the tag's baseline.
pub(super) const TAG_NUMBER_UNDER_H: f64 = 2.5;

/// Most straight pieces of a sheet looked at for its keynote markers' boxes.
pub(super) const MAX_KEYED_SEGMENTS: usize = 200_000;

/// A sheet's keynote markers on its plans (`objects` its entities, `texts` its lettering, `tags`
/// its symbols' tag lettering), each with its note ([`super::keynotes::any_lists`]: either
/// numbering, either heading spelling) and the device the note names: a box drawn round the
/// number, a plain box symbol holding it, or the number alone; never a callout bubble's (a
/// circle's, a symbol's middle under it), nor an equipment tag's number under its letters (`AC`
/// over `1`: the symbols' tags are lettering beside it too).
pub(super) fn sheet_keynotes(
    d: &cadaddy_doc::Drawing,
    sheet: &str,
    objects: &[&std::sync::Arc<cadaddy_doc::Entity>],
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    tags: &[cadaddy_mepfix::sheet_facts::TextItem],
) -> Vec<KeyedNote> {
    let lists = super::keynotes::any_lists(texts);
    if lists.is_empty() {
        return Vec::new();
    }
    let lettering: Vec<cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().chain(tags.iter().take(MAX_SHEET_TEXTS)).cloned().collect();
    let mut segs = Vec::new();
    let mut boxes: Vec<[f64; 4]> = Vec::new();
    let mut rounds: Vec<(cadaddy_geom::Vec2, f64)> = Vec::new();
    let mut plain: BTreeMap<String, bool> = BTreeMap::new();
    for e in objects {
        match &e.kind {
            cadaddy_doc::EntityKind::Insert(ins) => {
                if *plain.entry(ins.block.clone()).or_insert_with(|| symbol_shape(d, &ins.block).is_some_and(|sh| plain_box(&sh))) {
                    let b = cadaddy_doc::entity_bounds(d, e, 0);
                    if !b.is_empty() {
                        boxes.push([b.min.x, b.min.y, b.max.x, b.max.y]);
                    }
                } else {
                    rounds.push((ins.insert.xy(), -1.0));
                }
            }
            cadaddy_doc::EntityKind::Circle(c) => rounds.push((c.center.xy(), c.radius)),
            k if segs.len() < MAX_KEYED_SEGMENTS => super::gridtable::entity_segments(k, &mut segs),
            _ => {}
        }
    }
    let number = sheet.split('/').next().unwrap_or(sheet).trim();
    let mut out = Vec::new();
    for (li, list) in lists.iter().enumerate() {
        for (num, at) in super::keynotes::owned_tags(&lettering, &segs, &boxes, &rounds, &lists, li) {
            let Some(n) = list.notes.iter().find(|n| n.number == num) else { continue };
            // A number printed right under a symbol's tag (`AC` over `1`) is its equipment number.
            let c = cadaddy_geom::Vec2::new(at[0], at[1]);
            if tags.iter().any(|t| {
                let th = t.height;
                let mid = t.at.x + 0.3 * th * t.value.chars().count() as f64;
                let dy = t.at.y - c.y;
                th.is_finite() && th > 0.0 && (mid - c.x).abs() <= th && dy > 0.0 && dy <= TAG_NUMBER_UNDER_H * th
            }) {
                continue;
            }
            out.push(KeyedNote {
                number: num.clone(),
                at: cadaddy_geom::Vec2::new(at[0], at[1]),
                number_h: list.number_h,
                cite: format!("{number} keynote {num}: {}", n.text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>()),
                kind: keynote_kind(&n.text),
            });
        }
    }
    out
}

/// How far a keynote's marker may be from a mark no legend lists for its note to name the mark's
/// device, in the note's numbers' heights, measured to the symbol's drawn extent or its tag's
/// lettering: printed on it, by it or at a short leader's end at it. A marker further off is
/// another device's, or the room's (a note on how the space is lit), never this mark's.
pub(super) const KEYED_MARK_REACH_H: f64 = 4.0;
/// A symbol at most this many of a note's numbers' heights across is one device's drawing (an
/// equipment tag's hexagon, a box); a larger one the import made round several.
pub(super) const KEYED_SYMBOL_MAX_H: f64 = 6.0;

/// The keynote naming a device whose marker is printed by a mark (its symbol drawn over `extent`,
/// else at `at`; its lettering at `tag_at`), within [`KEYED_MARK_REACH_H`] of the note's
/// numbers' height: the nearest.
pub(super) fn keyed_note(
    notes: &[KeyedNote],
    at: cadaddy_geom::Vec2,
    extent: Option<[f64; 4]>,
    tag_at: Option<(cadaddy_geom::Vec2, f64)>,
) -> Option<&KeyedNote> {
    // A symbol the import drew round more than one device (a room's fixtures and their marks in
    // one block) says nothing of where its device is: its point then.
    let to_symbol = |p: cadaddy_geom::Vec2, h: f64| match extent
        .filter(|b| b.iter().all(|v| v.is_finite()) && (b[2] - b[0]).abs().max((b[3] - b[1]).abs()) <= KEYED_SYMBOL_MAX_H * h)
    {
        Some([x0, y0, x1, y1]) => {
            let dx = (x0.min(x1) - p.x).max(p.x - x0.max(x1)).max(0.0);
            let dy = (y0.min(y1) - p.y).max(p.y - y0.max(y1)).max(0.0);
            dx.hypot(dy)
        }
        None => p.dist(at),
    };
    notes
        .iter()
        .filter(|k| k.kind.is_some() && k.number_h.is_finite() && k.number_h > 0.0)
        .map(|k| (k, tag_at.map_or(f64::INFINITY, |(p, _)| p.dist(k.at)).min(to_symbol(k.at, k.number_h))))
        .filter(|(k, dd)| *dd <= KEYED_MARK_REACH_H * k.number_h)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(k, _)| k)
}

/// A symbol block's shape, whatever its size and name (a PDF import names the repeated drawings
/// of each page apart): its lines, circles, arcs and polyline corners, put in its box scaled to
/// one, rounded to a 16th, sorted. None for an empty block or one of more than 64 parts.
pub(crate) fn symbol_shape(d: &cadaddy_doc::Drawing, block: &str) -> Option<Vec<(u8, i32, i32, i32)>> {
    let b = d.block(block)?;
    if b.entities.len() > 64 {
        return None;
    }
    shape_of(b.entities.iter().map(|e| &e.kind))
}

/// [`symbol_shape`] of some drawn objects (a symbol drawn once, as linework, in a legend row).
pub(crate) fn shape_of<'a>(objects: impl Iterator<Item = &'a cadaddy_doc::EntityKind>) -> Option<Vec<(u8, i32, i32, i32)>> {
    let mut parts: Vec<(u8, [f64; 2], f64)> = Vec::new();
    for kind in objects.take(64) {
        match kind {
            cadaddy_doc::EntityKind::Line(l) => {
                parts.push((0, [l.a.x, l.a.y], 0.0));
                parts.push((0, [l.b.x, l.b.y], 0.0));
            }
            cadaddy_doc::EntityKind::Circle(c) => parts.push((1, [c.center.x, c.center.y], c.radius)),
            cadaddy_doc::EntityKind::Arc(a) => parts.push((2, [a.center.x, a.center.y], a.radius)),
            cadaddy_doc::EntityKind::LwPolyline(pl) => parts.extend(pl.vertices.iter().take(64).map(|v| (3, [v.p.x, v.p.y], 0.0))),
            _ => {}
        }
    }
    let (lo, hi) = parts.iter().fold(([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]), |(lo, hi), (_, p, r)| {
        ([lo[0].min(p[0] - r), lo[1].min(p[1] - r)], [hi[0].max(p[0] + r), hi[1].max(p[1] + r)])
    });
    let size = (hi[0] - lo[0]).max(hi[1] - lo[1]);
    if parts.is_empty() || !(size.is_finite() && size > 0.0) {
        return None;
    }
    let q = |v: f64| (v / size * 16.0).round() as i32;
    let mut sig: Vec<(u8, i32, i32, i32)> = parts.iter().map(|(k, p, r)| (*k, q(p[0] - lo[0]), q(p[1] - lo[1]), q(*r))).collect();
    sig.sort_unstable();
    sig.dedup();
    Some(sig)
}

/// A symbol's shape ([`symbol_shape`]).
pub(crate) type Shape = Vec<(u8, i32, i32, i32)>;

/// Whether a shape is a keynote's box: straight pieces only, drawn into all four corners of its
/// extent (square or eased), with its number's strokes inside. A receptacle's symbol is round (a
/// circle never comes near its extent's corners); an empty box (furniture, equipment drawn by a
/// receptacle whose label it was taken for) has nothing inside.
pub(super) fn plain_box(shape: &Shape) -> bool {
    let straight = !shape.is_empty() && shape.iter().all(|(k, _, _, r)| (*k == 0 || *k == 3) && *r == 0);
    let (x1, y1) = shape.iter().fold((0, 0), |(x, y), (_, px, py, _)| (x.max(*px), y.max(*py)));
    let corner = |x: i32, y: i32| shape.iter().any(|(_, px, py, _)| (px - x).abs() <= 1 && (py - y).abs() <= 1);
    let inside = shape.iter().any(|(_, px, py, _)| *px > 1 && *px < x1 - 1 && *py > 1 && *py < y1 - 1);
    straight && x1 > 2 && y1 > 2 && corner(0, 0) && corner(x1, 0) && corner(0, y1) && corner(x1, y1) && inside
}

/// The electrical legends' symbols: each row's symbol (by its shape) with its description and
/// sheet. Read off the SYMBOL | DESCRIPTION tables of the legend pages ([`legend_pages`]).
pub(super) fn legend_symbols_on(pages: &[(String, cadaddy_doc::Drawing)]) -> BTreeMap<Shape, (String, String)> {
    let mut out: BTreeMap<Shape, (String, String)> = BTreeMap::new();
    for (number, sub) in pages {
        legend_rows(sub, number, &mut out);
    }
    out
}

/// The job's electrical sheets a legend may be on: each imported E sheet (by its number) and the
/// E pages the set wasn't imported for (re-read from their PDF pages); a small set's combined MEP
/// sheets too (Q6484: [`super::symtable::legend_disciplines`]).
pub(super) fn legend_pages(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<(String, cadaddy_doc::Drawing)> {
    let disciplines = super::symtable::legend_disciplines();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pages: Vec<(String, cadaddy_doc::Drawing)> = job_sheet_refs(job)
        .iter()
        .filter(|r| {
            (r.discipline.eq_ignore_ascii_case("E") || disciplines.iter().any(|x| x.eq_ignore_ascii_case(r.discipline.trim())))
                && seen.insert(r.number.split('/').next().unwrap_or("").to_string())
        })
        .take(MAX_LEGEND_SHEETS)
        .map(|sh| {
            (
                sh.number.split('/').next().unwrap_or("").to_string(),
                super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() }),
            )
        })
        .collect();
    // A sheet numbered in a site series whose own legend's header names a trade those legends
    // speak for (`DESCRIPTION - LOW VOLTAGE DEVICES` on an `L` sheet: a set numbering its
    // low-voltage sheets so, whose title block was read as a view's title): its legend too.
    let site = cadaddy_mepfix::wordrules::words("sheets.site_disciplines");
    // The pages these add, capped on their own: the job's own plan sheets above (which seldom
    // hold a legend) never use up the reading of a legend page (fix-lv-keyed-marks-beside-drawing).
    let mut added = 0usize;
    for r in job_sheet_refs(job).iter().filter(|r| site.contains(&r.discipline.trim().to_ascii_uppercase().as_str())) {
        let n = r.number.split('/').next().unwrap_or("").to_string();
        if added >= MAX_LEGEND_SHEETS || seen.contains(&n) {
            continue;
        }
        let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        let texts = cadaddy_mepfix::sheet_facts::texts(&page);
        let speaks = legend_tables(&texts).iter().any(|tb| {
            let t = cadaddy_mepfix::printset::title_trade_discipline(&r.discipline, tb.title);
            disciplines.iter().any(|x| x.eq_ignore_ascii_case(&t))
        });
        if speaks && seen.insert(n.clone()) {
            pages.push((n, page));
            added += 1;
        }
    }
    // The same, read again whole from its file (the job's drawing keeps a plan sheet's plan view
    // only): the site-series sheets of the letters of a sheet filed for such a trade (`L-7` beside
    // `L-8 LOW VOLTAGE PLANS`).
    let letters = |n: &str| n.trim().chars().take_while(char::is_ascii_alphabetic).collect::<String>().to_ascii_uppercase();
    let speaking: BTreeSet<String> = job
        .sheets
        .as_ref()
        .and_then(|v| v.get("sheets"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| c.get("discipline").and_then(Value::as_str).is_some_and(|x| disciplines.iter().any(|y| y.eq_ignore_ascii_case(x.trim()))))
        .filter_map(|c| c.get("number").and_then(Value::as_str).map(letters))
        .filter(|l| !l.is_empty())
        .collect();
    if !speaking.is_empty()
        && let Some(read_pdf) = super::file::io().and_then(|h| h.read_pdf)
    {
        let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
        let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        // A sheet of several views is listed once per view: its page once.
        let mut tried: BTreeSet<String> = BTreeSet::new();
        for c in classified.iter().take(MAX_SHEETS_SCANNED) {
            let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
            let number = text("number");
            let base = number.split('/').next().unwrap_or("").trim().to_string();
            let d = text("discipline").to_ascii_uppercase();
            if added >= MAX_LEGEND_SHEETS
                || !site.contains(&d.as_str())
                || !speaking.contains(&letters(&base))
                || seen.contains(&base)
                || !tried.insert(base.clone())
            {
                continue;
            }
            let Ok(page) = sheet_page_read(job, c, &mut files, read_pdf, false) else { continue };
            let texts = cadaddy_mepfix::sheet_facts::texts(&page);
            let speaks = legend_tables(&texts).iter().any(|tb| {
                let t = cadaddy_mepfix::printset::title_trade_discipline(&d, tb.title);
                disciplines.iter().any(|x| x.eq_ignore_ascii_case(&t))
            });
            if speaks && seen.insert(base.clone()) {
                pages.push((base, page));
                added += 1;
            }
        }
    }
    for x in std::iter::once("E".to_string()).chain(disciplines.into_iter().filter(|x| x != "E")) {
        for (n, page) in non_plan_pages(job, &x) {
            if seen.insert(n.clone()) {
                pages.push((n, page));
            }
        }
    }
    pages
}

/// The electrical gear from the documents ([`super::gearbuild`]): feeder types (the feeder
/// schedule), each panel's incoming type (the one-line), the gear's box and lugs (the gear
/// submittals); the gear laid out in its rooms (proposed), built, and checked by `gear.review`.
/// The most doors weighed for a gear layout (a bound on hostile input).
pub(super) const MAX_DOORS_FOR_GEAR: usize = 20_000;

/// The panel schedules read, with those the sheet-index answers gave (Q6517) over the readers'
/// of the same panel.
pub(crate) fn with_answered_panels(job: &GuidedJob, mut read: Vec<cadaddy_walk3d::PanelSchedule>) -> Vec<cadaddy_walk3d::PanelSchedule> {
    for (_, t) in super::sheetcheck::answered_tables(job) {
        for p in t.panel_schedules {
            read.retain(|r| !r.panel.trim().eq_ignore_ascii_case(p.panel.trim()));
            read.push(p);
        }
    }
    read
}

/// The fixture types read, with those the sheet-index answers gave (Q6517) over the readers' of
/// the same tag.
pub(crate) fn with_answered_fixtures(job: &GuidedJob, mut read: Vec<cadaddy_walk3d::FixtureType>) -> Vec<cadaddy_walk3d::FixtureType> {
    for (_, t) in super::sheetcheck::answered_tables(job) {
        for f in t.fixture_schedule {
            read.retain(|r| !r.tag.trim().eq_ignore_ascii_case(f.tag.trim()));
            read.push(f);
        }
    }
    read
}

/// The light fixture schedules on a set's pages, read by their grid ([`super::lightsched`]):
/// each type once, and whether their notes forbid substitutions. `electrical` says which pages
/// are electrical sheets (where a plain `FIXTURE SCHEDULE` is the luminaire schedule);
/// `plan_tags` the tags the plans print, that check which column holds the marks.
/// The designer's schedule is the source of types when the set has one: a lighting calculation's
/// table of the luminaires it calculated with ([`super::lightsched::is_calculation_table`]; its
/// labels are the calculation's names) adds none. A set with only a calculation's table takes its
/// rows, their source saying so.
pub(crate) fn fixture_schedule(
    pages: &[(String, cadaddy_doc::Drawing)],
    electrical: &dyn Fn(&str) -> bool,
    plan_tags: &BTreeSet<String>,
) -> (Vec<cadaddy_walk3d::FixtureType>, bool) {
    let (types, no_subs, _) = fixture_and_pole_schedules(pages, electrical, plan_tags);
    (types, no_subs)
}

/// [`fixture_schedule`], and the site pole lights every luminaire table gives by its labels, the
/// designer's or a calculation's ([`super::lightsched::pole_lights`], Q6787: a calculation's
/// labels are no fixture types, but its arrangement and mounting height are the poles').
pub(crate) fn fixture_and_pole_schedules(
    pages: &[(String, cadaddy_doc::Drawing)],
    electrical: &dyn Fn(&str) -> bool,
    plan_tags: &BTreeSet<String>,
) -> (Vec<cadaddy_walk3d::FixtureType>, bool, Vec<cadaddy_walk3d::PoleLightType>) {
    use super::lightsched as ls;
    // Each table's rows and whether its notes forbid substitutions: the designer's, the calculations'.
    let mut designed: Vec<(Vec<cadaddy_walk3d::FixtureType>, bool)> = Vec::new();
    let mut calculated: Vec<(Vec<cadaddy_walk3d::FixtureType>, bool)> = Vec::new();
    let mut poles: Vec<cadaddy_walk3d::PoleLightType> = Vec::new();
    for (number, d) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(d);
        let tables = luminaire_schedules(&texts, || super::gridtable::segments(d), number, electrical(number));
        let calc_sheet = !tables.is_empty() && ls::prints_calculation(&texts);
        for tb in tables {
            for p in ls::pole_lights(&tb, &texts) {
                if !poles.iter().any(|x| x.label == p.label) {
                    poles.push(p);
                }
            }
            let (mut rows, ns) = ls::fixture_types(&tb, plan_tags);
            if ls::is_calculation_table(&tb, calc_sheet) {
                for r in &mut rows {
                    r.source = format!("{} {} (lighting calculation table)", tb.sheet, tb.title.trim());
                }
                calculated.push((rows, ns));
            } else {
                designed.push((rows, ns));
            }
        }
    }
    let has_schedule = designed.iter().any(|(rows, _)| !rows.is_empty());
    let left_out: Vec<String> =
        if has_schedule { calculated.iter().flat_map(|(rows, _)| rows.iter().map(|r| r.tag.clone())).collect() } else { Vec::new() };
    if !left_out.is_empty() {
        progress_line(&format!(
            "  light fixture schedule: {} mark(s) of lighting calculation tables are no types, the set's schedule lists its types: {}",
            left_out.len(),
            left_out.join(", ")
        ));
    }
    let mut types: Vec<cadaddy_walk3d::FixtureType> = Vec::new();
    let mut no_subs = false;
    for (rows, ns) in if has_schedule { designed } else { calculated } {
        no_subs |= ns;
        for r in rows {
            if !types.iter().any(|t| t.tag == r.tag) {
                types.push(r);
            }
        }
    }
    (types, no_subs, poles)
}

/// Sheets read again for the set's window types, at most.
pub(super) const MAX_WINDOW_TYPE_SHEETS: usize = 6;

/// The window types printed on the set's sheets the job's drawing doesn't hold (Q6711): its
/// sheets titled for windows, storefront or glazing (`openings.type_sheet_words`: a window
/// schedule, a graphical schedule, storefront elevations) first, then its other architectural
/// schedule sheets, each read again off its file: the window rows of its tables
/// ([`super::schedules::sheet_schedules`]), then the types it draws as elevations
/// ([`super::windowtypes::elevation_types`]) whose marks no table gave. A sheet the drawing
/// holds (`d`, the job's drawing), a plan sheet too, is read again when it prints a title naming
/// window types (Q6910: a floor plan sheet with its window schedule drawn as elevations). Each
/// sheet's rows as a `schedules.read` schedule (`kind`, `title`, `from`, `rows`).
pub(super) fn window_types_off_sheets(job: &GuidedJob, d: Option<&cadaddy_doc::Drawing>) -> Vec<Value> {
    let number_of = |n: &str| n.split('/').next().unwrap_or("").trim().to_ascii_uppercase();
    let loaded: BTreeSet<String> = job_sheet_refs(job).iter().map(|r| number_of(&r.number)).collect();
    let heads: BTreeSet<String> = d.map(|d| sheets_titling_window_types(d, job)).unwrap_or_default().iter().map(|n| number_of(n)).collect();
    let rank = |number: &str, discipline: &str, kind: &str, title: &str| window_type_sheet_rank(&loaded, &heads, number, discipline, kind, title);
    let pages = sheet_pages_ranked(job, &rank, true, MAX_WINDOW_TYPE_SHEETS, &BTreeSet::new());
    let title_of = |number: &str| -> String {
        job.sheets
            .as_ref()
            .and_then(|v| v.get("sheets"))
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|c| c.get("number").and_then(Value::as_str).is_some_and(|n| n.trim() == number.trim())))
            .and_then(|c| c.get("title"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let titled: Vec<(String, String, &cadaddy_doc::Drawing)> = pages.iter().map(|(n, d)| (n.clone(), title_of(n), d)).collect();
    window_types_on(&titled)
}

/// Exterior elevation sheets read again for the windows they draw, at most.
pub(super) const MAX_ELEVATION_SHEETS: usize = 6;

/// Whether a sheet of the set may draw its exterior elevations, and how soon to read it (lower
/// first): an architectural sheet (`discipline`, `kind` lower case, as the classify stage files
/// them) titled for elevations and not for interior ones, an exterior or building one first,
/// else one the classifier filed as elevations. Never a plan.
pub(super) fn elevation_sheet_rank(discipline: &str, kind: &str, title: &str) -> Option<u8> {
    let u = title.to_ascii_uppercase();
    if !discipline.eq_ignore_ascii_case("a") || kind.contains("plan") || u.contains("INTERIOR") {
        return None;
    }
    if u.contains("ELEVATION") {
        Some(if u.contains("EXTERIOR") || u.contains("BUILDING") { 0 } else { 1 })
    } else if kind.contains("elevation") {
        Some(2)
    } else {
        None
    }
}

/// The windows the set's exterior elevations draw by the tags of its scheduled window types
/// (Q6929), into the building spec (`trades.elevation_windows`), for the build to place the types
/// no plan places (above the plans' cut): each elevation sheet read again off its file
/// ([`super::elevwindows::read`]). Nothing when the set schedules no window type. Read every run
/// (a resumed job's spec may predate the reader).
pub(super) fn elevation_windows_step(s: &mut Session, job: &GuidedJob) -> Result<()> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let mut types: Vec<super::elevwindows::TypeSize> = Vec::new();
    for r in sp.schedule.rows.iter().filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Window) {
        if !r.mark.trim().is_empty() && !types.iter().any(|t| t.mark.eq_ignore_ascii_case(r.mark.trim())) {
            types.push(super::elevwindows::TypeSize {
                mark: r.mark.trim().to_string(),
                width_in: r.width_in,
                height_in: r.height_in,
                sill_ft: r.sill_ft,
            });
        }
    }
    let had = sp.trades.get(super::elevwindows::KEY).is_some();
    if types.is_empty() {
        if had && let Some(o) = sp.trades.as_object_mut() {
            o.remove(super::elevwindows::KEY);
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
        return Ok(());
    }
    let t = web_time::Instant::now();
    let rank = |_: &str, discipline: &str, kind: &str, title: &str| elevation_sheet_rank(discipline, kind, title);
    let pages = sheet_pages_ranked(job, &rank, false, MAX_ELEVATION_SHEETS, &BTreeSet::new());
    if pages.is_empty() && !had {
        return Ok(());
    }
    let mut found: Vec<super::elevwindows::ElevWindow> = Vec::new();
    let mut why: Vec<String> = Vec::new();
    let mut pictures = 0usize;
    for (number, d) in &pages {
        let (mut w, mut n) = super::elevwindows::read(d, number, &types);
        // A view its lines don't read: the page again with its pictures (an elevation printed as
        // a picture under its vector lettering is read off the picture's traced lines).
        if !n.is_empty()
            && let Some((dp, _)) = sheet_page_with_images(job, number)
            && dp.model.iter().any(|e| matches!(e.kind, cadaddy_doc::EntityKind::Image(_)))
        {
            let (wp, np) = super::elevwindows::read(&dp, number, &types);
            if wp.len() > w.len() {
                pictures += wp.len() - w.len();
                (w, n) = (wp, np);
            }
        }
        found.extend(w);
        why.extend(n);
    }
    found.truncate(super::elevwindows::MAX_WINDOWS);
    let mut trades = if sp.trades.is_object() { sp.trades.clone() } else { json!({}) };
    trades[super::elevwindows::KEY] = serde_json::to_value(&found).unwrap_or(Value::Null);
    sp.trades = trades;
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    let marks: BTreeSet<&str> = found.iter().map(|w| w.mark.as_str()).collect();
    progress_line(&format!(
        "  exterior elevations: {} tagged windows ({} off traced pictures) of {} scheduled types read off {} sheet(s) ({}){} ({:.1} s)",
        found.len(),
        pictures,
        marks.len(),
        pages.len(),
        pages.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", "),
        if why.is_empty() { String::new() } else { format!("; {}", why.iter().take(6).cloned().collect::<Vec<_>>().join("; ")) },
        t.elapsed().as_secs_f64()
    ));
    Ok(())
}

/// Whether a sheet of the set may print its window types, and how soon to read it (lower
/// first): a sheet the job's drawing holds that prints a title naming window types (`heads`,
/// [`sheets_titling_window_types`]: a plan sheet too) first; else one the drawing doesn't hold
/// (`loaded`) and that is no plan, titled for windows, storefront or glazing
/// (`openings.type_sheet_words`) first, else an architectural schedule sheet, else an
/// architectural sheet of no type (`discipline`, `kind` lower case, as the classify stage files
/// them).
pub(super) fn window_type_sheet_rank(
    loaded: &BTreeSet<String>,
    heads: &BTreeSet<String>,
    number: &str,
    discipline: &str,
    kind: &str,
    title: &str,
) -> Option<u8> {
    let n = number.trim().to_ascii_uppercase();
    if heads.contains(&n) {
        return Some(0);
    }
    if loaded.contains(&n) || kind.contains("plan") {
        return None;
    }
    let u = title.to_ascii_uppercase();
    // Titled for windows, storefront or glazing, or for the doors (Q6874: the door schedule's
    // sheet), by its words.
    let words: Vec<&str> = u.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let for_doors =
        cadaddy_mepfix::wordrules::words("openings.door_schedule_sheet_words").iter().any(|w| words.iter().any(|x| x.eq_ignore_ascii_case(w)));
    if for_doors || cadaddy_mepfix::wordrules::words("openings.type_sheet_words").iter().any(|w| u.contains(&w.to_ascii_uppercase())) {
        Some(0)
    } else if kind == "schedule" && discipline.eq_ignore_ascii_case("a") {
        Some(1)
    } else if kind == "unknown" && discipline.eq_ignore_ascii_case("a") {
        // An architectural sheet the classifier could not type (its title misread off a note,
        // Q6874) may be the set's schedule sheet: read after the sheets titled or typed for it.
        Some(2)
    } else {
        None
    }
}

/// The sheets of the job's drawing `d` that print a title naming window types
/// ([`super::windowtypes::names_window_types`]) in their drawing area, a few words long: their
/// window types are read again off their files (Q6910).
pub(super) fn sheets_titling_window_types(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if job.sheet_regions.is_empty() {
        return out;
    }
    let inside =
        |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]);
    for t in cadaddy_mepfix::sheet_facts::texts(d) {
        if t.rotation.abs() >= 0.05
            || t.value.split_whitespace().count() > MAX_WINDOW_TITLE_WORDS
            || !super::windowtypes::names_window_types(&t.value)
        {
            continue;
        }
        if let Some(r) = job
            .sheet_regions
            .iter()
            .find(|r| inside(&r.rect, t.at) && r.area.is_none_or(|a| inside(&a, t.at)) && !r.title_block.is_some_and(|b| inside(&b, t.at)))
        {
            out.insert(r.number.clone());
        }
    }
    out
}

/// A title naming window types on a plan sheet has at most this many words (more: a note).
const MAX_WINDOW_TITLE_WORDS: usize = 6;

/// The window types on sheets read again off their files (`pages`: number, title, drawing), as
/// `schedules.read` schedules: each sheet's window tables, then the types it draws as
/// elevations whose marks no table (of this or an earlier sheet) gave; and each sheet's door
/// tables (Q6874), a mark an earlier sheet's row gave left out.
pub(super) fn window_types_on(pages: &[(String, String, &cadaddy_doc::Drawing)]) -> Vec<Value> {
    let mut out = Vec::new();
    let mut marks: BTreeSet<String> = BTreeSet::new();
    let mut door_marks: BTreeSet<String> = BTreeSet::new();
    for (number, title, d) in pages {
        for (kind, table_title, from, rows) in super::schedules::sheet_schedules(d) {
            // A door schedule printed on a sheet the drawing doesn't hold is the set's door
            // schedule too (Q6874: every row of it is one door, its size and type the row's).
            let (seen, name) = if kind == cadaddy_walk3d::FamilyKind::Window { (&mut marks, "window") } else { (&mut door_marks, "door") };
            let rows: Vec<cadaddy_walk3d::ScheduleRow> = rows.into_iter().filter(|r| seen.insert(r.mark.trim().to_ascii_uppercase())).collect();
            if !rows.is_empty() {
                out.push(json!({"kind": name, "title": format!("{number}: {table_title}"), "from": from, "rows": rows}));
            }
        }
        let (drawn, symbol) = super::windowtypes::elevation_types_tagged(d, title);
        let drawn: Vec<cadaddy_walk3d::ScheduleRow> = drawn.into_iter().filter(|r| marks.insert(r.mark.trim().to_ascii_uppercase())).collect();
        if !drawn.is_empty() {
            let mut sc =
                json!({"kind": "window", "title": format!("{number}: window types drawn as elevations"), "from": "elevations", "rows": drawn});
            // The set's window tag symbol (Q6910): a plan's tag of these marks is a window's only in it.
            if let Some(sym) = symbol {
                sc["tag_symbol"] = json!(sym);
            }
            out.push(sc);
        }
    }
    out
}

/// Luminaire schedules read from one sheet, at most.
pub(super) const MAX_LUMINAIRE_SCHEDULES: usize = 8;

/// The luminaire schedules on one sheet (`texts` its texts; `segs` makes its line segments, only
/// when a title is there), read by their grid: each title once
/// ([`super::lightsched::is_luminaire_title`]).
pub(super) fn luminaire_schedules(
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    segs: impl FnOnce() -> Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>,
    sheet: &str,
    electrical: bool,
) -> Vec<super::gridtable::GridTable> {
    let titles: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
        .iter()
        .filter(|t| t.rotation.abs() < 0.05 && super::lightsched::is_luminaire_title(&t.value, electrical))
        .take(MAX_LUMINAIRE_SCHEDULES)
        .collect();
    if titles.is_empty() {
        return Vec::new();
    }
    let segs = segs();
    titles.into_iter().filter_map(|t| super::lightsched::read_schedule(texts, &segs, t, sheet)).collect()
}

/// A luminaire schedule as a legend: its types (and the variants its notes list), its extent
/// (symbols drawn there are samples), and each type's row with the schedule's title, so a plan's
/// tag that is one of its marks is a luminaire of that type with the row as its source.
/// `plan_tags`: the tags the plans print, that check which column holds the marks.
pub(super) fn schedule_legend(tb: &super::gridtable::GridTable, plan_tags: &BTreeSet<String>) -> cadaddy_mepfix::device_types::Legend {
    let mut out = cadaddy_mepfix::device_types::Legend::default();
    let (types, _) = super::lightsched::fixture_types(tb, plan_tags);
    for f in types {
        let description = [&f.description, &f.manufacturer, &f.model, &f.lamp, &f.installation, &f.notes]
            .iter()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        out.rows.insert(f.tag.clone(), cadaddy_mepfix::device_types::LegendRow { table: tb.title.clone(), description });
        out.types.insert(f.tag);
    }
    if !out.types.is_empty() && tb.extent.iter().all(|v| v.is_finite()) {
        out.regions.push(tb.extent);
    }
    out
}

/// The pages a set's luminaire schedule may be on: the electrical sheets' pages, every other
/// loaded sheet that prints a luminaire schedule's title (an architectural floor plan with the
/// fixture schedule beside its door schedule), and the other trades' schedule sheets the job's
/// drawing doesn't hold. Each with whether it is an electrical sheet.
pub(super) fn fixture_schedule_pages(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> (Vec<(String, cadaddy_doc::Drawing)>, BTreeSet<String>) {
    let mut pages = electrical_pages(d, job);
    let electrical: BTreeSet<String> = pages.iter().map(|(n, _)| n.clone()).collect();
    let mut seen = electrical.clone();
    // The loaded sheets' luminaire schedule titles, by handle and where they are printed.
    let titles: Vec<(u64, cadaddy_geom::Vec2)> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if t.rotation.abs() < 0.05 && super::lightsched::is_luminaire_title(&t.value, false) => {
                Some((e.handle.0, t.insert.xy()))
            }
            _ => None,
        })
        .take(MAX_LEGEND_SHEETS * MAX_LUMINAIRE_SCHEDULES)
        .collect();
    let refs = job_sheet_refs(job);
    if !titles.is_empty() {
        for r in refs.iter().filter(|r| !r.discipline.eq_ignore_ascii_case("E")).cloned() {
            let number = r.number.split('/').next().unwrap_or("").to_string();
            let [x0, y0, x1, y1] = r.rect;
            let here = titles.iter().any(|(h, at)| match r.span {
                Some((lo, hi)) => *h >= lo && *h < hi,
                None => at.x >= x0 && at.x <= x1 && at.y >= y0 && at.y <= y1,
            });
            if here && seen.insert(number.clone()) {
                pages.push((number, super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r })));
            }
        }
    }
    // The other trades' schedule sheets (not plans) the drawing doesn't hold (its own sheets'
    // texts were looked at above).
    let loaded: BTreeSet<String> = refs.iter().map(|r| r.number.split('/').next().unwrap_or("").trim().to_ascii_uppercase()).collect();
    let schedule_sheet = |number: &str, discipline: &str, kind: &str, title: &str| {
        !loaded.contains(&number.trim().to_ascii_uppercase())
            && !seen.contains(number)
            && !discipline.eq_ignore_ascii_case("E")
            && !kind.contains("plan")
            && (kind == "schedule" || title.to_ascii_uppercase().contains("SCHEDULE") || super::lightsched::is_luminaire_title(title, false))
    };
    let more = pages_where(job, &schedule_sheet);
    pages.extend(more.into_iter().filter(|(n, _)| seen.insert(n.clone())));
    (pages, electrical)
}

/// The set's sheets the job's drawing doesn't hold that may print its luminaire schedule (its
/// electrical sheets that aren't plans, another trade's schedule sheets), read again off their
/// files: each by number, with whether it is an electrical sheet.
pub(super) fn unloaded_schedule_pages(job: &GuidedJob) -> Vec<(String, cadaddy_doc::Drawing, bool)> {
    let loaded: BTreeSet<String> = job_sheet_refs(job).iter().map(|r| r.number.split('/').next().unwrap_or("").trim().to_ascii_uppercase()).collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pages: Vec<(String, cadaddy_doc::Drawing, bool)> = Vec::new();
    for (n, d) in non_plan_pages(job, "E") {
        if !loaded.contains(&n.trim().to_ascii_uppercase()) && seen.insert(n.clone()) {
            pages.push((n, d, true));
        }
    }
    let schedule_sheet = |number: &str, discipline: &str, kind: &str, title: &str| {
        !loaded.contains(&number.trim().to_ascii_uppercase())
            && !discipline.eq_ignore_ascii_case("E")
            && !kind.contains("plan")
            && (kind == "schedule" || title.to_ascii_uppercase().contains("SCHEDULE") || super::lightsched::is_luminaire_title(title, false))
    };
    for (n, d) in pages_where(job, &schedule_sheet) {
        if seen.insert(n.clone()) {
            pages.push((n, d, false));
        }
    }
    pages
}

/// The luminaire schedules on sheets the job's drawing doesn't hold (`pages`, from
/// [`unloaded_schedule_pages`]): each as a legend of its sheet, by number, its types checked
/// against the tags the plans print (`plan_tags`); then each page's symbol legends and device
/// schedules, the rows of the marks the plans print (a legend sheet is no plan the job loads,
/// Q6638). Their extents are another page's, so they carry none.
pub(super) fn schedule_legends_on(
    pages: &[(String, cadaddy_doc::Drawing, bool)],
    plan_tags: &BTreeSet<String>,
) -> Vec<(String, cadaddy_mepfix::device_types::Legend)> {
    let mut out = Vec::new();
    for (number, d, electrical) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(d);
        let mut listed: BTreeSet<String> = BTreeSet::new();
        for tb in luminaire_schedules(&texts, || super::gridtable::segments(d), number, *electrical) {
            let mut l = schedule_legend(&tb, plan_tags);
            l.regions.clear();
            if !l.types.is_empty() {
                listed.extend(l.types.iter().map(|t| t.trim().to_ascii_uppercase()));
                out.push((number.clone(), l));
            }
        }
        // The set's legend sheet (its symbol legends and device schedules: `OS1` CEILING
        // OCCUPANCY SENSOR) speaks for the plans though it is no plan the job loads (Q6638): the
        // rows of the marks the plans print, the luminaire schedules' first.
        let mut l = cadaddy_mepfix::device_types::read_legend(&texts);
        l.regions.clear();
        let keep = |t: &str| {
            let u = t.trim().to_ascii_uppercase();
            plan_tags.contains(&u) && !listed.contains(&u)
        };
        l.types.retain(|t| keep(t));
        l.rows.retain(|k, _| keep(k));
        if !l.types.is_empty() {
            out.push((number.clone(), l));
        }
    }
    out
}

/// Schedule legends ([`schedule_legends_on`]) as the devices stage keeps them: each sheet's
/// rows by type.
pub(super) fn schedule_legends_json(legends: &[(String, cadaddy_mepfix::device_types::Legend)]) -> Value {
    Value::Array(
        legends
            .iter()
            .map(|(sheet, l)| {
                let rows: serde_json::Map<String, Value> =
                    l.rows.iter().map(|(k, r)| (k.clone(), json!({"table": r.table, "description": r.description}))).collect();
                json!({"sheet": sheet, "types": l.types, "rows": rows})
            })
            .collect(),
    )
}

/// [`schedule_legends_json`] read back.
pub(super) fn schedule_legends_from(v: Option<&Value>) -> Vec<(String, cadaddy_mepfix::device_types::Legend)> {
    use cadaddy_mepfix::device_types::{Legend, LegendRow};
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_LEGEND_SHEETS * MAX_LUMINAIRE_SCHEDULES)
        .filter_map(|e| {
            let sheet = e.get("sheet").and_then(Value::as_str)?.to_string();
            let types = e.get("types").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
            let rows = e
                .get("rows")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .map(|(k, r)| {
                    let text = |f: &str| r.get(f).and_then(Value::as_str).unwrap_or("").to_string();
                    (k.clone(), LegendRow { table: text("table"), description: text("description") })
                })
                .collect();
            Some((sheet, Legend { types, rows, regions: Vec::new(), marks: BTreeSet::new() }))
        })
        .collect()
}

/// The tags the set's plans print, upper case: the devices read off them and the unlisted marks
/// the devices stage asked about.
pub(super) fn plan_device_tags(job: &GuidedJob) -> BTreeSet<String> {
    let unknowns = job
        .stage(StageName::Devices)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.pointer("/devices/unknowns"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|u| u.get("tag").and_then(Value::as_str));
    job.devices.iter().map(|d| d.tag.as_str()).chain(unknowns).map(|t| t.trim().to_ascii_uppercase()).filter(|t| !t.is_empty()).collect()
}

/// The fixture schedule into the spec before the model is built, so the luminaires' mounting
/// heights can come from it (`propfill`'s height chain reads `mep.fixture_schedule`).
/// Whether its notes forbid substitutions. The schedule may be on any trade's sheet.
pub(super) fn fixture_schedule_step(s: &mut Session, job: &GuidedJob) -> crate::Result<bool> {
    let (pages, electrical) = fixture_schedule_pages(s.doc()?, job);
    let (types, no_subs, poles) = fixture_and_pole_schedules(&pages, &|n| electrical.contains(n), &plan_device_tags(job));
    // (the types the sheet-index answers gave, Q6517, and those an answer gave off a sheet lettered
    // in strokes, Q6516)
    let types = super::strokesheets::with_answered_fixtures(with_answered_fixtures(job, types), super::strokesheets::answered_tables(job).1);
    let sheets: BTreeSet<&str> = types.iter().filter_map(|t| t.source.split_whitespace().next()).collect();
    progress_line(&format!(
        "  light fixture schedule: {} types ({}) read from {:?} of {} pages looked at",
        types.len(),
        types.iter().map(|t| t.tag.as_str()).collect::<Vec<_>>().join(", "),
        sheets,
        pages.len()
    ));
    if !poles.is_empty() {
        progress_line(&format!(
            "  site pole lights by their labels: {}",
            poles
                .iter()
                .map(|p| format!(
                    "{} ({} head(s){}{}; {})",
                    p.label,
                    p.heads,
                    p.spread_deg.map(|d| format!(" {d:.0} deg apart")).unwrap_or_default(),
                    p.mounting_height_ft.map(|h| format!(", {h:.1} ft above grade")).unwrap_or_default(),
                    p.source
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if types.is_empty() && poles.is_empty() {
        return Ok(false);
    }
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(no_subs) };
    if !types.is_empty() {
        sp.mep.fixture_schedule = types;
    }
    sp.mep.pole_lights = poles;
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(no_subs)
}

/// The room finishes the set prints into the spec rooms before the model is built (Q6773): the
/// room finish schedule's row of each room (floor, base, wall, ceiling, ceiling height), the
/// finish and material legends' products for its marks, and where a set has no schedule by room,
/// the marks its finish floor plan prints under each room's tag
/// ([`super::finishsched`]). The sheets read: the architectural (and interiors) sheets the
/// drawing holds with a finish table on them, and those it doesn't hold that are schedule sheets
/// or name finishes in their titles, read again off their files.
pub(super) fn finish_schedule_step(s: &mut Session, job: &GuidedJob) -> crate::Result<()> {
    use super::finishsched as fs;
    let t = web_time::Instant::now();
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    // With no rooms the legends are still read: their wall finishes are the building's (Q6712).
    let roomless = sp.rooms.is_empty();
    let pages = finish_pages(s.doc()?, job);
    let mut read = fs::Finishes::default();
    let mut texts_of: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> = Vec::new();
    for (number, d) in &pages {
        let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(d);
        let one = fs::read_sheet(&texts, &super::gridtable::segments(d), number);
        read.rows.extend(one.rows);
        for c in one.codes {
            if !read.codes.iter().any(|o| o.code.eq_ignore_ascii_case(&c.code)) {
                read.codes.push(c);
            }
        }
        texts_of.push((number.clone(), texts));
    }
    // The room finish rows the sheet answers gave (Q6836), over the rows read.
    let given = super::sheetanswers::merge_finishes(job, &mut read.rows);
    if given > 0 {
        progress_line(&format!("  room finishes: {given} row(s) given by answers"));
    }
    // The finish plan's marks under the rooms' tags, for a set that keys its finishes so.
    let codes = fs::code_set(&read);
    if !codes.is_empty() && !roomless {
        let numbers: BTreeSet<String> =
            sp.rooms.iter().filter_map(|r| r.number.as_deref()).map(|n| n.trim().to_ascii_uppercase()).filter(|n| !n.is_empty()).collect();
        for (number, texts) in &texts_of {
            read.tags.extend(fs::tag_marks(texts, &numbers, &codes, number));
        }
    }
    let (rows, legend, tags) = (read.rows.len(), read.codes.len(), read.tags.len());
    // The finish legend's wall finishes no room takes (no rooms, or no schedule row or finish plan
    // tag keys them to a room): the building's wall finish, what its walls are finished with.
    if roomless || (rows == 0 && tags == 0) {
        let walls = building_wall_finishes(&read);
        if !walls.is_empty() && sp.materials.wall.as_deref().is_none_or(|w| w.trim().is_empty()) {
            progress_line(&format!("  room finishes: the finish legend's wall finishes are the building's: {walls}"));
            sp.materials.wall = Some(walls);
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
    }
    if roomless {
        progress_line(&format!(
            "  room finishes: no rooms to take them; {rows} schedule rows and {legend} legend marks read from {} sheets ({})",
            pages.len(),
            pages.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")
        ));
        return Ok(());
    }
    if rows == 0 && tags == 0 {
        progress_line(&format!(
            "  room finishes: no room finish schedule or finish plan tags read ({legend} legend marks; {} sheets looked at: {})",
            pages.len(),
            pages.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ")
        ));
        return Ok(());
    }
    let applied = fs::apply(&mut sp, read);
    progress_line(&format!(
        "  room finishes: {rows} schedule rows, {legend} legend marks, {tags} finish plan room tags read from {} sheets: {} rooms by their rows, {} by their tags, {} open to the structure{} ({:.1} s)",
        pages.len(),
        applied.by_row,
        applied.by_tag,
        applied.open_ceilings,
        if applied.unmatched.is_empty() { String::new() } else { format!("; rows no room has: {}", applied.unmatched.join(", ")) },
        t.elapsed().as_secs_f64()
    ));
    if applied.by_row + applied.by_tag > 0 {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(())
}

/// The wall finishes a set's finish legends list (Q6712), each `MARK PRODUCT` (its description
/// where the legend gives no product), joined by `; `: empty when they list none.
pub(super) fn building_wall_finishes(read: &super::finishsched::Finishes) -> String {
    use super::finishsched::Surface;
    let mut out: Vec<String> = Vec::new();
    for c in read.codes.iter().filter(|c| c.surface == Some(Surface::Wall)).take(64) {
        let what = if c.product.trim().is_empty() { c.description.trim() } else { c.product.trim() };
        let v = format!("{} {what}", c.code.trim()).trim().chars().take(200).collect::<String>();
        if !v.is_empty() && !out.contains(&v) {
            out.push(v);
        }
    }
    out.join("; ")
}

/// The sheets [`finish_schedule_step`] reads: the drawing's architectural and interiors sheets
/// with a finish table's title on them, cut from it, and the set's architectural and interiors
/// sheets it doesn't hold that are schedule sheets or name finishes or materials in their
/// titles, read again.
pub(super) fn finish_pages(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<(String, cadaddy_doc::Drawing)> {
    let ours = |discipline: &str| discipline.eq_ignore_ascii_case("A") || discipline.eq_ignore_ascii_case("I");
    let titles: Vec<(u64, cadaddy_geom::Vec2)> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if t.rotation.abs() < 0.05 && super::finishsched::is_table_title(&t.value) => {
                Some((e.handle.0, t.insert.xy()))
            }
            cadaddy_doc::EntityKind::MText(t) if t.rotation.abs() < 0.05 && super::finishsched::is_table_title(&t.contents) => {
                Some((e.handle.0, t.insert.xy()))
            }
            _ => None,
        })
        .take(MAX_LEGEND_SHEETS * 8)
        .collect();
    let refs = job_sheet_refs(job);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pages = Vec::new();
    if !titles.is_empty() {
        for r in refs.iter().filter(|r| ours(&r.discipline)).cloned() {
            let number = r.number.split('/').next().unwrap_or("").to_string();
            let [x0, y0, x1, y1] = r.rect;
            let here = titles.iter().any(|(h, at)| match r.span {
                Some((lo, hi)) => *h >= lo && *h < hi,
                None => at.x >= x0 && at.x <= x1 && at.y >= y0 && at.y <= y1,
            });
            if here && seen.insert(number.clone()) {
                pages.push((number, super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r })));
            }
        }
    }
    let loaded: BTreeSet<String> = refs.iter().map(|r| r.number.split('/').next().unwrap_or("").trim().to_ascii_uppercase()).collect();
    let finish_sheet = |number: &str, discipline: &str, kind: &str, title: &str| {
        let u = title.to_ascii_uppercase();
        !loaded.contains(&number.trim().to_ascii_uppercase())
            && !seen.contains(number)
            && ours(discipline)
            && (u.contains("FINISH") || u.contains("MATERIAL") || kind == "schedule")
    };
    let more = pages_where(job, &finish_sheet);
    pages.extend(more.into_iter().filter(|(n, _)| seen.insert(n.clone())));
    pages
}

/// The toilet accessory, toilet partition, countertop and casework schedules the set prints
/// (Q6798, [`super::accsched`]), kept in the spec as the trades' facts (the rows read before
/// replaced): the specialties' layout lays the accessories in the toilet rooms by their fixtures
/// and the partitions by their stall layout, every time the model is built. A table printed on
/// two sheets is one table (its rows once). Rows of no trade here, and rows not used, are said.
/// Never stops the job.
pub(super) fn accessory_schedule_step(s: &mut Session, job: &GuidedJob) -> crate::Result<Value> {
    use super::accsched::{self as acs, Trade};
    let t = web_time::Instant::now();
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(json!({"skipped": "no building model yet"})) };
    let pages = accessory_pages(s.doc()?, job);
    let sheets: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> =
        pages.iter().map(|(n, d)| (n.clone(), cadaddy_mepfix::sheet_facts::texts_with_tags(d))).collect();
    let kept = acs::keep(&mut sp, &sheets);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    progress_line(&format!(
        "  accessory and casework schedules: {} accessory rows, {} toilet partition rows, {} countertop rows, {} casework rows read from {} sheets ({} rows of other trades, {} not used, {} printed again on another sheet) ({:.1} s)",
        kept.count(Trade::Accessory),
        kept.count(Trade::Partition),
        kept.count(Trade::Countertop),
        kept.count(Trade::Casework),
        pages.len(),
        kept.other.len(),
        kept.not_used.len(),
        kept.twice,
        t.elapsed().as_secs_f64()
    ));
    Ok(kept.report(&pages.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>()))
}

/// The sheets [`accessory_schedule_step`] reads: the drawing's sheets with one of its tables'
/// titles on them, cut from it, and the set's architectural, interiors, plumbing and equipment
/// sheets it doesn't hold that are schedule sheets or whose titles name interiors (interior
/// elevations), accessories, toilet rooms, casework, millwork, equipment or enlarged plans, read
/// again.
fn accessory_pages(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<(String, cadaddy_doc::Drawing)> {
    let titles: Vec<(u64, cadaddy_geom::Vec2)> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if t.rotation.abs() < 0.05 && super::accsched::is_title(&t.value) => Some((e.handle.0, t.insert.xy())),
            cadaddy_doc::EntityKind::MText(t) if t.rotation.abs() < 0.05 && super::accsched::is_title(&t.contents) => {
                Some((e.handle.0, t.insert.xy()))
            }
            _ => None,
        })
        .take(MAX_LEGEND_SHEETS * 8)
        .collect();
    let refs = job_sheet_refs(job);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pages = Vec::new();
    if !titles.is_empty() {
        for r in refs.iter().cloned() {
            let number = r.number.split('/').next().unwrap_or("").to_string();
            let [x0, y0, x1, y1] = r.rect;
            let here = titles.iter().any(|(h, at)| match r.span {
                Some((lo, hi)) => *h >= lo && *h < hi,
                None => at.x >= x0 && at.x <= x1 && at.y >= y0 && at.y <= y1,
            });
            if here && seen.insert(number.clone()) {
                pages.push((number, super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r })));
            }
        }
    }
    let ours = |discipline: &str| cadaddy_mepfix::wordrules::words("accessories.page_disciplines").iter().any(|x| discipline.eq_ignore_ascii_case(x));
    let loaded: BTreeSet<String> = refs.iter().map(|r| r.number.split('/').next().unwrap_or("").trim().to_ascii_uppercase()).collect();
    let words = cadaddy_mepfix::wordrules::words("accessories.page_title_words");
    let wanted = |number: &str, discipline: &str, kind: &str, title: &str| {
        let u = title.to_ascii_uppercase();
        !loaded.contains(&number.trim().to_ascii_uppercase())
            && !seen.contains(number)
            && ours(discipline)
            && (kind == "schedule" || words.iter().any(|w| u.contains(w)))
    };
    let more = pages_where(job, &wanted);
    pages.extend(more.into_iter().filter(|(n, _)| seen.insert(n.clone())));
    pages
}
/// Enlarged-plan differences kept for the lighting step, at most.
pub(super) const MAX_PLAN_DIFFS: usize = 5_000;

/// A level's key for matching (its digits: `Level 2`, `L2` and `2` are one).
pub(super) fn level_key(level: &str) -> String {
    let d: String = level.chars().filter(char::is_ascii_digit).collect();
    if d.is_empty() { level.trim().to_ascii_uppercase() } else { d.trim_start_matches('0').to_string() }
}

/// The sheets that may print the set's panel schedules (`panelsched::schedule_sheet_rank`), each
/// once, the likeliest first: those in the job's drawing, then the others read again from the
/// PDFs. A set's schedules can be on any of its electrical sheets (past the few its legends are
/// looked for on), on a combined `MEP` sheet, or on a sheet whose number was read under another
/// code.
pub(crate) fn panel_pages(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<(String, cadaddy_doc::Drawing)> {
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let base = |n: &str| n.split('/').next().unwrap_or("").trim().to_string();
    let title_of = |n: &str| {
        classified
            .iter()
            .find(|c| c.get("number").and_then(Value::as_str).is_some_and(|x| base(x).eq_ignore_ascii_case(n)))
            .and_then(|c| c.get("title").and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    let mut refs: Vec<(u8, super::printmep::SheetRef)> = job_sheet_refs(job)
        .into_iter()
        .filter_map(|r| super::panelsched::schedule_sheet_rank(&r.discipline, &r.kind, &title_of(&base(&r.number))).map(|k| (k, r)))
        .collect();
    refs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.number.cmp(&b.1.number)));
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pages: Vec<(String, cadaddy_doc::Drawing)> = refs
        .iter()
        .filter(|(_, r)| seen.insert(base(&r.number)))
        .take(MAX_PANEL_SHEETS)
        .map(|(_, sh)| (base(&sh.number), super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() })))
        .collect();
    let rank = |_number: &str, disc: &str, kind: &str, title: &str| super::panelsched::schedule_sheet_rank(disc, kind, title);
    pages.extend(sheet_pages_ranked(job, &rank, true, MAX_PANEL_SHEETS, &seen));
    pages
}

/// Most sheets read again with their raster images, looking for a schedule printed as one.
pub(super) const MAX_RASTER_SHEETS: usize = 8;
/// A raster image this share of its sheet or more can be a table pasted as a picture.
pub(super) const RASTER_TABLE_SHARE: f64 = 0.02;

/// No panel schedule read off the set: a job finding, never a silent zero. It names the sheets
/// looked at, the devices whose circuit then has no panel, and the sheets where a raster image
/// (a schedule pasted as a picture, no text to read) sits.
pub(super) fn no_panel_schedules(job: &mut GuidedJob, pages: &[(String, cadaddy_doc::Drawing)], result: &mut Value) {
    let on_circuits = job.devices.iter().filter(|d| !d.circuit.trim().is_empty()).count();
    if pages.is_empty() && on_circuits == 0 {
        return;
    }
    let numbers: Vec<&str> = pages.iter().map(|(n, _)| n.as_str()).collect();
    let rasters = raster_sheets(job, &numbers);
    result["panel_schedules_missing"] = json!({"sheets_searched": numbers, "devices_on_circuits": on_circuits,
        "raster_sheets": rasters.iter().map(|(n, k)| json!({"sheet": n, "share": (k * 1000.0).round() / 1000.0})).collect::<Vec<_>>()});
    let searched = if numbers.is_empty() {
        "no sheet of the set is electrical or titled for panel schedules".to_string()
    } else {
        format!(
            "{} sheets searched ({}{})",
            numbers.len(),
            numbers.iter().take(12).copied().collect::<Vec<_>>().join(", "),
            if numbers.len() > 12 { ", …" } else { "" }
        )
    };
    let raster = if rasters.is_empty() {
        String::new()
    } else {
        format!(
            "; raster images that may be schedules printed as pictures (no text to read): {}",
            rasters.iter().map(|(n, k)| format!("{n} ({:.0}% of the sheet)", k * 100.0)).collect::<Vec<_>>().join(", ")
        )
    };
    progress_line(&format!("  panel schedules: none read: {searched}{raster}"));
    let mut actions = vec![
        "Find the panel schedules in the set and check their sheet's number and discipline in the sheet index (printset.classify)".to_string(),
        "Panels, breakers, circuits and home runs stay unbuilt until a schedule is read".to_string(),
    ];
    if !rasters.is_empty() {
        actions.push("A schedule printed as an image needs OCR of that image, or its rows typed into a table on the sheet".into());
    }
    job.add_finding(
        StageName::BimBuild,
        &format!("No panel schedule read: {searched}; {on_circuits} devices name a circuit with no panel to put it on{raster}"),
        "Panel schedules give each panel its breakers, each circuit its load and each device its breaker; without them no circuit or home run is routed and the load calculation is empty",
        2,
        actions,
        None,
        false,
    );
}

/// The sheets (of `numbers`, the likeliest first) a raster image covers a good part of, read
/// again with their images: each with the largest image's share of the sheet.
pub(super) fn raster_sheets(job: &GuidedJob, numbers: &[&str]) -> Vec<(String, f64)> {
    let Some(read_pdf) = super::file::io().and_then(|h| h.read_pdf) else { return Vec::new() };
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut out = Vec::new();
    for n in numbers.iter().take(MAX_RASTER_SHEETS) {
        let Some(c) = classified.iter().find(|c| c.get("number").and_then(Value::as_str).is_some_and(|x| x.trim().eq_ignore_ascii_case(n))) else {
            continue;
        };
        let (Some(file), Some(page)) = (c.get("file").and_then(Value::as_str), c.get("page").and_then(Value::as_u64)) else { continue };
        if !files.contains_key(file) {
            let Ok(bytes) = crate::readfile::read(set_file_path(&job.pdfs_path, file)) else { continue };
            files.insert(file.to_string(), bytes);
        }
        let Some(bytes) = files.get(file) else { continue };
        let Ok((d, _)) = read_pdf(bytes, &json!({"page": page, "text": false, "images": true})) else { continue };
        let sheet = d.extents(&cadaddy_doc::Space::Model);
        let area = (sheet.max.x - sheet.min.x) * (sheet.max.y - sheet.min.y);
        if !(area.is_finite() && area > 0.0) {
            continue;
        }
        let largest = d
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                // (a seal, stamp or logo in the title block is never a schedule's picture, Q6703)
                cadaddy_doc::EntityKind::Image(i) if !in_title_strip(i, &sheet) => Some(i.u.len() * i.size.x * i.v.len() * i.size.y),
                _ => None,
            })
            .filter(|a| a.is_finite())
            .fold(0.0, f64::max);
        if largest / area >= RASTER_TABLE_SHARE {
            out.push(((*n).to_string(), (largest / area).min(1.0)));
        }
    }
    out
}

/// The share of a sheet along its right edge, and along its bottom, its title block can take: an
/// image wholly inside it is the title block's (the engineer's seal, a stamp, a logo).
pub(super) const SEAL_STRIP_RIGHT: f64 = 0.18;
pub(super) const SEAL_STRIP_BOTTOM: f64 = 0.12;

/// Whether a raster image lies wholly in the sheet's title-block strip (its right or bottom
/// edge, [`SEAL_STRIP_RIGHT`], [`SEAL_STRIP_BOTTOM`]): a seal or a logo, not a table.
pub(crate) fn in_title_strip(i: &cadaddy_doc::Image, sheet: &cadaddy_geom::Bounds2) -> bool {
    let o = i.insert.xy();
    let (u, v) = (i.u.xy() * i.size.x, i.v.xy() * i.size.y);
    let corners = [o, o + u, o + v, o + u + v];
    let (w, h) = (sheet.max.x - sheet.min.x, sheet.max.y - sheet.min.y);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) || corners.iter().any(|c| !c.is_finite()) {
        return false;
    }
    corners.iter().all(|c| c.x >= sheet.max.x - SEAL_STRIP_RIGHT * w) || corners.iter().all(|c| c.y <= sheet.min.y + SEAL_STRIP_BOTTOM * h)
}

/// The job's panel schedules read off its sheets ([`panel_pages`]), and the sheets looked at.
pub(crate) fn job_panel_schedules(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> (Vec<cadaddy_walk3d::PanelSchedule>, Vec<String>) {
    let pages = panel_pages(d, job);
    (panel_schedules(&pages), pages.into_iter().map(|(n, _)| n).collect())
}

/// The panel schedules on the electrical sheets, each panel once (a panel named twice: the
/// schedule with more breakers read; one whose name is not printed as text named from the set's
/// notes and one-line, [`super::panelsched::read_set`]).
pub(crate) fn panel_schedules(pages: &[(String, cadaddy_doc::Drawing)]) -> Vec<cadaddy_walk3d::PanelSchedule> {
    let texts: Vec<(&str, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> =
        pages.iter().map(|(number, sub)| (number.as_str(), super::panelsched::sheet_texts(sub))).collect();
    let set: Vec<(&str, &[cadaddy_mepfix::sheet_facts::TextItem])> = texts.iter().map(|(n, t)| (*n, t.as_slice())).collect();
    let mut out = super::panelsched::read_set(&set);
    mark_picture_panels(&mut out, pages);
    out
}

/// The header fact a schedule read off a picture carries (Q6895): how it was read, `derived`,
/// and how many of its readings were sure. It goes onto its panel's element with its other
/// header facts.
pub(crate) const PICTURE_READ: &str = "schedule read";
/// The element property the same goes on (a panel built from such a schedule, a fixture typed by
/// a fixture schedule read off a picture).
pub(crate) const PICTURE_READ_PROP: &str = "schedule_read";

/// What a page's lettering read off pictures (raster OCR, Q6895) holds inside `within` (the
/// whole page when `None`): (texts, of them read off a picture, of those read sure), and the
/// values read off a picture.
pub(crate) fn picture_texts(d: &cadaddy_doc::Drawing, within: Option<[f64; 4]>) -> (usize, usize, usize, BTreeSet<String>) {
    let (mut all, mut picture, mut sure) = (0usize, 0usize, 0usize);
    let mut values = BTreeSet::new();
    for e in d.model.iter().take(2_000_000) {
        let cadaddy_doc::EntityKind::Text(t) = &e.kind else { continue };
        let at = t.insert.xy();
        if within.is_some_and(|[x0, y0, x1, y1]| at.x < x0 || at.x > x1 || at.y < y0 || at.y > y1) {
            continue;
        }
        all += 1;
        if cadaddy_io::pdf_pictures::is_picture_style(&t.style) {
            picture += 1;
            if !t.style.eq_ignore_ascii_case(cadaddy_io::pdf_pictures::PICTURE_UNSURE_STYLE) {
                sure += 1;
            }
            values.insert(t.value.trim().to_ascii_uppercase());
        }
    }
    (all, picture, sure, values)
}

/// How a table whose lettering is mostly read off a picture was read: `None` when it was read
/// from the sheet's own text.
pub(crate) fn picture_basis(sheet: &str, picture: usize, sure: usize, of: usize) -> Option<String> {
    (picture > 0 && 2 * picture >= of)
        .then(|| format!("derived: read off a picture (raster OCR of the table printed as an image on {sheet}; {sure} of {picture} readings sure)"))
}

/// Marks the plumbing fixtures a fixture schedule read off a picture types (Q6895): each built
/// fixture whose mark one of `tags` is takes [`PICTURE_READ_PROP`], `basis`, the schedule's
/// sheet its source. How many were marked.
pub(crate) fn mark_picture_fixtures(d: &mut cadaddy_doc::Drawing, tags: &BTreeSet<String>, basis: &str, sheet: &str) -> usize {
    use cadaddy_doc::props::{self, Prop, Source, SourceKind};
    let marks = |e: &cadaddy_doc::Entity| {
        let ps = props::read(&e.common.xdata);
        ["type_mark", "tag"].iter().any(|k| ps.get(k).map(Prop::text).is_some_and(|v| tags.contains(&v.trim().to_ascii_uppercase())))
    };
    let handles: Vec<cadaddy_doc::Handle> =
        super::elemprops::elements(d).filter(|(e, base)| base == "plumbing_fixture" && marks(e)).map(|(e, _)| e.handle).take(200_000).collect();
    let mut n = 0usize;
    for h in handles {
        let done = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            ps.set(PICTURE_READ_PROP, Prop::new(basis.to_string(), Source::from_doc(SourceKind::Schedule, sheet)));
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
        if done.is_ok() {
            n += 1;
        }
    }
    n
}

/// Marks the schedules whose circuits were read off a picture on their sheet ([`PICTURE_READ`]).
fn mark_picture_panels(out: &mut [cadaddy_walk3d::PanelSchedule], pages: &[(String, cadaddy_doc::Drawing)]) {
    for p in out.iter_mut() {
        let Some((_, page)) = pages.iter().find(|(n, _)| n.eq_ignore_ascii_case(&p.source)) else { continue };
        let (_, picture, sure, values) = picture_texts(page, None);
        if picture == 0 {
            continue;
        }
        // the circuits whose description or breaker is a reading off the picture
        let lettered: Vec<&cadaddy_walk3d::PanelCircuit> = p.circuits.iter().filter(|c| !c.description.trim().is_empty()).collect();
        let read = lettered
            .iter()
            .filter(|c| {
                values.contains(&c.description.trim().to_ascii_uppercase())
                    || values.iter().any(|v| v.contains(&c.description.trim().to_ascii_uppercase()))
            })
            .count();
        if !lettered.is_empty() && 2 * read >= lettered.len() {
            let basis = format!(
                "derived: read off a picture (raster OCR of the schedule printed as an image on {}; {read} of its {} circuits' descriptions read off it, {sure} of the sheet's {picture} picture readings sure)",
                p.source,
                lettered.len()
            );
            p.header.insert(PICTURE_READ.into(), basis);
        }
    }
}

/// One sheet's legend rows into `out` ([`legend_symbols`]).
pub(super) fn legend_rows(sub: &cadaddy_doc::Drawing, number: &str, out: &mut BTreeMap<Shape, (String, String)>) {
    let texts = cadaddy_mepfix::sheet_facts::texts(sub);
    let tables = legend_tables(&texts);
    if tables.is_empty() {
        return;
    }
    let symbols: Vec<(String, cadaddy_geom::Vec2)> = sub
        .model
        .iter()
        .filter_map(|e| {
            let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { return None };
            let b = cadaddy_doc::entity_bounds(sub, e, 0);
            (!b.is_empty()).then(|| (ins.block.clone(), b.center()))
        })
        .take(MAX_LEGEND_SYMBOLS)
        .collect();
    for tb in &tables {
        for (block, c) in symbols.iter().filter(|(_, c)| tb.in_column(*c)) {
            let Some(shape) = symbol_shape(sub, block) else { continue };
            if out.contains_key(&shape) {
                continue;
            }
            let Some(row) = tb.row_of(*c) else { continue };
            out.insert(shape, (row.value.trim().to_string(), number.to_string()));
        }
        // A symbol drawn once (the import blocks only what repeats on a page): the linework in
        // the row's symbol cell, left of its description, on its first line.
        for (row, cell) in tb.loose_cells(sub, 2) {
            let Some(shape) = shape_of(cell.into_iter()) else { continue };
            out.entry(shape).or_insert_with(|| (row.value.trim().to_string(), number.to_string()));
        }
    }
}

/// One SYMBOL | DESCRIPTION table of a legend: its SYMBOL header, where its descriptions start,
/// how far down it reaches, and its description lines.
pub(super) struct LegendTable<'a> {
    pub(super) head: &'a cadaddy_mepfix::sheet_facts::TextItem,
    /// Its DESCRIPTION header's words (`DESCRIPTION - LOW VOLTAGE DEVICES`).
    pub(super) title: &'a str,
    pub(super) desc_x: f64,
    pub(super) below: f64,
    pub(super) rows: Vec<&'a cadaddy_mepfix::sheet_facts::TextItem>,
}

impl LegendTable<'_> {
    pub(super) fn h(&self) -> f64 {
        self.head.height.max(1e-6)
    }

    /// Whether `c` lies in the table's symbol column.
    pub(super) fn in_column(&self, c: cadaddy_geom::Vec2) -> bool {
        c.x > self.head.at.x - 3.0 * self.h() && c.x < self.desc_x && c.y < self.head.at.y && c.y > self.below
    }

    /// The description line a symbol in the column at `c` stands for: the one nearest its middle.
    pub(super) fn row_of(&self, c: cadaddy_geom::Vec2) -> Option<&cadaddy_mepfix::sheet_facts::TextItem> {
        let h = self.h();
        self.rows
            .iter()
            .filter(|t| (t.at.y - c.y).abs() <= 2.0 * t.height.max(h))
            .min_by(|a, b| (a.at.y - c.y).abs().total_cmp(&(b.at.y - c.y).abs()))
            .copied()
    }

    /// The loose linework of each row's symbol cell (left of its description, on its first
    /// line), for the rows that draw `least` objects or more.
    pub(super) fn loose_cells<'d>(
        &self,
        sub: &'d cadaddy_doc::Drawing,
        least: usize,
    ) -> Vec<(&cadaddy_mepfix::sheet_facts::TextItem, Vec<&'d cadaddy_doc::EntityKind>)> {
        self.loose_cells_of(sub, sub.model.iter().map(|e| &**e), least)
    }

    /// [`Self::loose_cells`] among `objects` of `d` (a sheet's own objects in a drawing of many).
    pub(super) fn loose_cells_of<'d>(
        &self,
        d: &'d cadaddy_doc::Drawing,
        objects: impl Iterator<Item = &'d cadaddy_doc::Entity>,
        least: usize,
    ) -> Vec<(&cadaddy_mepfix::sheet_facts::TextItem, Vec<&'d cadaddy_doc::EntityKind>)> {
        let h = self.h();
        let (x0, x1) = (self.head.at.x - 3.0 * h, self.desc_x - 0.5 * h);
        let drawn: Vec<(cadaddy_geom::Bounds2, &cadaddy_doc::EntityKind)> = objects
            .filter(|e| {
                matches!(
                    e.kind,
                    cadaddy_doc::EntityKind::Line(_)
                        | cadaddy_doc::EntityKind::Circle(_)
                        | cadaddy_doc::EntityKind::Arc(_)
                        | cadaddy_doc::EntityKind::LwPolyline(_)
                )
            })
            .filter_map(|e| {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                (!b.is_empty() && b.min.x >= x0 && b.max.x <= x1 && b.min.y > self.below && b.max.y < self.head.at.y).then_some((b, &e.kind))
            })
            .take(MAX_LEGEND_SYMBOLS)
            .collect();
        // Each row's band, and the objects drawn inside it.
        let bands: Vec<(f64, f64, f64)> = self
            .rows
            .iter()
            .map(|row| {
                let th = row.height.max(1e-6);
                (row.at.y - 1.0 * th, row.at.y + 1.8 * th, th)
            })
            .collect();
        let mut cells: Vec<Vec<usize>> = bands
            .iter()
            .map(|(y0, y1, _)| drawn.iter().enumerate().filter(|(_, (b, _))| b.min.y >= *y0 && b.max.y <= *y1).map(|(i, _)| i).collect())
            .collect();
        // A symbol drawn taller than its row's band (a camera's body under its row's words and its
        // lens over them, fix-lv-keyed-marks-beside-drawing): a small object of the column with its
        // middle in a row's band, or touching an object of a row's cell, is a part of that row's
        // symbol (of the row nearest its middle).
        let mut placed: BTreeSet<usize> = cells.iter().flatten().copied().collect();
        for _ in 0..LEGEND_CELL_GROW_PASSES {
            let mut grew = false;
            for (i, (b, _)) in drawn.iter().enumerate() {
                if placed.contains(&i) {
                    continue;
                }
                let mid = (b.min.y + b.max.y) / 2.0;
                let touches = |cell: &[usize], th: f64| {
                    let tol = 0.05 * th;
                    cell.iter()
                        .filter_map(|j| drawn.get(*j))
                        .any(|(o, _)| b.min.x <= o.max.x + tol && o.min.x <= b.max.x + tol && b.min.y <= o.max.y + tol && o.min.y <= b.max.y + tol)
                };
                let row = bands
                    .iter()
                    .zip(&cells)
                    .enumerate()
                    .filter(|(_, ((y0, y1, th), cell))| {
                        let small = (b.max.x - b.min.x).max(b.max.y - b.min.y) <= LEGEND_SYMBOL_H * th;
                        small && ((mid >= *y0 && mid <= *y1) || touches(cell, *th))
                    })
                    .min_by(|a, c| {
                        let d = |((y0, y1, _), _): &(&(f64, f64, f64), &Vec<usize>)| ((y0 + y1) / 2.0 - mid).abs();
                        d(&a.1).total_cmp(&d(&c.1))
                    })
                    .map(|(r, _)| r);
                if let Some(cell) = row.and_then(|r| cells.get_mut(r)) {
                    cell.push(i);
                    placed.insert(i);
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        self.rows
            .iter()
            .zip(cells)
            .filter_map(|(row, cell)| {
                let cell: Vec<&cadaddy_doc::EntityKind> = cell.iter().filter_map(|i| drawn.get(*i)).map(|(_, k)| *k).collect();
                (cell.len() >= least.max(1)).then_some((*row, cell))
            })
            .collect()
    }
}

/// The SYMBOL | DESCRIPTION tables of a sheet's lettering: each SYMBOL header with the
/// DESCRIPTION header beside it on its row, down to the next SYMBOL header under it (or a long
/// way).
pub(super) fn legend_tables(texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<LegendTable<'_>> {
    let heads: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
        texts.iter().filter(|t| t.value.trim().eq_ignore_ascii_case("SYMBOL")).take(20).collect();
    heads
        .into_iter()
        .filter_map(|head| {
            let h = head.height.max(1e-6);
            // Its description column: the DESCRIPTION header beside it, on its row.
            let desc = texts
                .iter()
                .filter(|t| t.value.trim().to_ascii_uppercase().starts_with("DESCRIPTION") && (t.at.y - head.at.y).abs() <= h && t.at.x > head.at.x)
                .min_by(|a, b| (a.at.x - head.at.x).total_cmp(&(b.at.x - head.at.x)))?;
            // The table: down to the next SYMBOL header under this one (or a long way).
            let below = texts
                .iter()
                .filter(|t| t.value.trim().eq_ignore_ascii_case("SYMBOL") && (t.at.x - head.at.x).abs() <= 2.0 * h && t.at.y < head.at.y - h)
                .map(|t| t.at.y)
                .fold(head.at.y - LEGEND_ROWS_H * h, f64::max);
            let rows: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
                texts.iter().filter(|t| (t.at.x - desc.at.x).abs() <= 1.5 * h && t.at.y < head.at.y - 0.5 * h && t.at.y > below).collect();
            Some(LegendTable { head, title: desc.value.trim(), desc_x: desc.at.x, below, rows })
        })
        .collect()
}

/// The legends' device symbols as drawings to look for on the plans (Q6159): each row whose
/// words name a device kind ([`legend_kind`]), drawn by a symbol block (its pieces where the
/// sheet draws it) or loose in its cell. And the row that says a lower-case letter after a
/// circuit is a fixture's switch leg, when a legend has one (its sheet and words).
pub(super) fn legend_templates(pages: &[(String, cadaddy_doc::Drawing)]) -> (Vec<super::unitmarks::Template>, Option<(String, String)>) {
    let mut out: Vec<super::unitmarks::Template> = Vec::new();
    let mut leg_rule = None;
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        page_templates(sub, number, &texts, || sub.model.iter().map(|e| &**e), &mut out, &mut leg_rule);
    }
    (out, leg_rule)
}

/// Each legend row's keyed lines (fix-lv-keyed-marks-beside-drawing), by its sheet and words
/// (upper case): the lines under the row in its table's description column that key a mark
/// (`C = CEILING MOUNTED DOME ...`, `W/B= EXTERIOR BULLET ...`, mepfix `keyed_line`), each
/// written as the row's words, a colon and the line's words (the lines it runs on to included).
pub(super) fn legend_keyed_lines(pages: &[(String, cadaddy_doc::Drawing)]) -> BTreeMap<(String, String), Vec<super::symtable::Key>> {
    let mut out: BTreeMap<(String, String), Vec<super::symtable::Key>> = BTreeMap::new();
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        for tb in legend_tables(&texts) {
            let h = tb.h();
            let mut rows: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = tb.rows.clone();
            rows.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
            for (i, row) in rows.iter().enumerate() {
                let next = rows.get(i + 1).map_or(tb.below, |r| r.at.y);
                let th = row.height.max(1e-6);
                // The lettering under the row, down to the next row, in its description column.
                let mut under: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
                    .iter()
                    .filter(|t| {
                        t.at.y < row.at.y - 0.3 * th
                            && t.at.y > next + 0.3 * th
                            && t.at.x >= tb.desc_x - 0.5 * h
                            && t.at.x <= tb.desc_x + KEYED_LINE_REACH_H * h
                    })
                    .take(MAX_KEYED_TEXTS)
                    .collect();
                under.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
                let mut lines: Vec<Vec<&cadaddy_mepfix::sheet_facts::TextItem>> = Vec::new();
                for t in under {
                    match lines.last_mut() {
                        Some(line) if line.first().is_some_and(|f| (f.at.y - t.at.y).abs() <= 0.5 * f.height.min(t.height).max(1e-9)) => line.push(t),
                        _ => lines.push(vec![t]),
                    }
                }
                let words = row.value.trim().trim_end_matches(':').trim();
                let mut keys: Vec<super::symtable::Key> = Vec::new();
                // The last key's line and where its words start (the lines it runs on to).
                let mut open: Option<f64> = None;
                for line in &lines {
                    if let Some((mark, said, x)) = cadaddy_mepfix::device_types::keyed_line(line) {
                        keys.push(super::symtable::Key {
                            mark,
                            line: format!("{words}: {said}"),
                            table: tb.title.to_string(),
                            sheet: number.clone(),
                        });
                        open = Some(x);
                    } else if let (Some(x), Some(k)) = (open, keys.last_mut())
                        && line.iter().map(|t| t.at.x).fold(f64::INFINITY, f64::min) >= x - TYPE_COLUMN_RUN_H * h
                    {
                        let more: Vec<&str> = run_on(line).into_iter().map(|t| t.value.trim()).filter(|v| !v.is_empty()).collect();
                        k.line = format!("{} {}", k.line, more.join(" ")).chars().take(MAX_KEYED_LINE).collect();
                    } else {
                        open = None;
                    }
                }
                if !keys.is_empty() {
                    out.entry((number.clone(), words.to_ascii_uppercase())).or_default().extend(keys);
                }
            }
        }
    }
    out
}

/// A line's texts left to right while they run on (each starts within [`RUN_ON_GAP_H`] heights of
/// where the one before ends, a letter [`RUN_ON_LETTER_W`] of its height wide): the next table
/// across the sheet (an abbreviations list beside the legend) is no part of the line.
pub(super) fn run_on<'a>(line: &[&'a cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<&'a cadaddy_mepfix::sheet_facts::TextItem> {
    let mut texts: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = line.to_vec();
    texts.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
    let mut out: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = Vec::new();
    for t in texts {
        if let Some(last) = out.last() {
            let end = last.at.x + RUN_ON_LETTER_W * last.height * last.value.chars().count() as f64;
            if t.at.x - end > RUN_ON_GAP_H * last.height.max(t.height) {
                break;
            }
        }
        out.push(t);
    }
    out
}

/// A letter's width over its height, and the gap (text heights) that ends a line ([`run_on`]).
pub(super) const RUN_ON_LETTER_W: f64 = 0.75;
pub(super) const RUN_ON_GAP_H: f64 = 3.0;

/// A keyed line's words start at most this many header heights right of the description column.
pub(super) const KEYED_LINE_REACH_H: f64 = 60.0;
/// A line running on from a keyed line starts no more than this many header heights left of
/// where the keyed line's words start.
pub(super) const TYPE_COLUMN_RUN_H: f64 = 1.0;
/// Texts under one legend row looked at, and a keyed line's length, at most.
pub(super) const MAX_KEYED_TEXTS: usize = 400;
pub(super) const MAX_KEYED_LINE: usize = 400;

/// The keyed lines of a legend row (`row` on `sheet`, [`legend_keyed_lines`]).
pub(super) fn row_keys(keyed: &BTreeMap<(String, String), Vec<super::symtable::Key>>, sheet: &str, row: &str) -> Vec<super::symtable::Key> {
    keyed.get(&(sheet.to_string(), row.trim().to_ascii_uppercase())).cloned().unwrap_or_default()
}

/// One sheet's legend drawings into `out` ([`legend_templates`]): its lettering `texts` and its
/// objects (`objects`, of `d`), and the leg rule's row into `leg_rule` when none is there yet.
pub(super) fn page_templates<'d, I: Iterator<Item = &'d cadaddy_doc::Entity>>(
    d: &'d cadaddy_doc::Drawing,
    number: &str,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    objects: impl Fn() -> I,
    out: &mut Vec<super::unitmarks::Template>,
    leg_rule: &mut Option<(String, String)>,
) {
    let tables = legend_tables(texts);
    // The letters in the symbols' boxes the import kept as their blocks' attributes.
    let tags = if tables.is_empty() { Vec::new() } else { symbol_lettering(objects()) };
    for tb in &tables {
        if leg_rule.is_none()
            && let Some(row) = tb.rows.iter().find(|r| says_leg_rule(&r.value))
        {
            *leg_rule = Some((number.to_string(), row.value.trim().to_string()));
        }
        let mut cells: Vec<(&cadaddy_mepfix::sheet_facts::TextItem, Vec<super::unitmarks::Piece>)> = Vec::new();
        for e in objects().filter(|e| matches!(e.kind, cadaddy_doc::EntityKind::Insert(_))).take(MAX_LEGEND_SYMBOLS) {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            if b.is_empty() || !tb.in_column(b.center()) {
                continue;
            }
            let Some(row) = tb.row_of(b.center()) else { continue };
            let mut pieces = Vec::new();
            for part in super::modify::explode_kind(d, e).unwrap_or_default().iter().take(MAX_TEMPLATE_PARTS) {
                super::unitmarks::pieces(&part.kind, &mut pieces);
            }
            cells.push((row, pieces));
        }
        // (One object may draw a symbol: a closed polyline's triangle.)
        for (row, cell) in tb.loose_cells_of(d, objects(), 1) {
            let mut pieces = Vec::new();
            for k in cell.into_iter().take(MAX_TEMPLATE_PARTS) {
                super::unitmarks::pieces(k, &mut pieces);
            }
            cells.push((row, pieces));
        }
        // A table of low voltage devices: its symbols are on no power circuit.
        let low_voltage = tb.title.to_ascii_uppercase().contains("LOW VOLTAGE");
        for (row, pieces) in cells {
            let Some((kind, ifc)) = legend_kind(&row.value) else { continue };
            let pieces = without_fill_specks(pieces);
            if let Some(mut tp) = super::unitmarks::Template::new(&row.value, number, kind, ifc, &pieces, row.height) {
                tp.low_voltage = low_voltage;
                // The lettering printed inside its drawing (`CR` in a card reader's box, `P` in a
                // pull station's, `H` in a heat sensor's hexagon): legends draw several devices the
                // same and tell them apart by it, so a copy on a plan is the row's only with it
                // (fix-lv-keyed-marks-beside-drawing).
                tp.letters = letters_inside(texts.iter().chain(&tags), &pieces);
                if !out.contains(&tp) {
                    out.push(tp);
                }
            }
        }
    }
}

/// A legend drawing's pieces without the specks a fill leaves (a filled triangle's edge read as a
/// stroke a twentieth of the symbol long, at a corner that differs from copy to copy on the
/// plans): straight pieces shorter than [`FILL_SPECK_SHARE`] of the drawing's size, when there
/// are one or two of them and [`MIN_PIECES_LEFT`] or more pieces are left
/// (fix-lv-keyed-marks-beside-drawing).
pub(super) fn without_fill_specks(pieces: Vec<super::unitmarks::Piece>) -> Vec<super::unitmarks::Piece> {
    use super::unitmarks::Piece;
    let b = pieces.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| {
        let q = match *p {
            Piece::Seg(a, b) => [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)],
            Piece::Round(c, r) => [c.x - r, c.y - r, c.x + r, c.y + r],
        };
        [a[0].min(q[0]), a[1].min(q[1]), a[2].max(q[2]), a[3].max(q[3])]
    });
    let size = (b[2] - b[0]).max(b[3] - b[1]);
    if !(size.is_finite() && size > 0.0) {
        return pieces;
    }
    let speck = |p: &Piece| matches!(*p, Piece::Seg(a, b) if a.dist(b) < FILL_SPECK_SHARE * size);
    let specks = pieces.iter().filter(|p| speck(p)).count();
    // Many short strokes are drawing (a letter drawn as strokes, a strobe's rays), not specks.
    if specks == 0 || specks > MAX_FILL_SPECKS || pieces.len() - specks < MIN_PIECES_LEFT {
        return pieces;
    }
    pieces.into_iter().filter(|p| !speck(p)).collect()
}

/// A straight piece of a legend drawing shorter than this share of its size is a fill's speck.
pub(super) const FILL_SPECK_SHARE: f64 = 0.08;
/// Specks are left out only while this many pieces are left.
pub(super) const MIN_PIECES_LEFT: usize = 3;
/// A drawing with more short strokes than this draws with them: none is a speck.
pub(super) const MAX_FILL_SPECKS: usize = 2;

/// The short lettering printed inside a legend drawing's box (its `pieces`): each text of one to
/// [`MAX_INSIDE_LETTERS`] letters or digits whose middle is inside the box, upper case, once each.
pub(super) fn letters_inside<'t>(
    texts: impl Iterator<Item = &'t cadaddy_mepfix::sheet_facts::TextItem>,
    pieces: &[super::unitmarks::Piece],
) -> Vec<String> {
    let b = pieces.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| {
        let q = match *p {
            super::unitmarks::Piece::Seg(a, b) => [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)],
            super::unitmarks::Piece::Round(c, r) => [c.x - r, c.y - r, c.x + r, c.y + r],
        };
        [a[0].min(q[0]), a[1].min(q[1]), a[2].max(q[2]), a[3].max(q[3])]
    });
    if !b.iter().all(|v| v.is_finite()) {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for t in texts {
        let v = t.value.trim().to_ascii_uppercase();
        let n = v.chars().count();
        if !(1..=MAX_INSIDE_LETTERS).contains(&n) || !v.chars().all(|c| c.is_ascii_alphanumeric()) || out.contains(&v) {
            continue;
        }
        let m = super::symtable::text_middle(t);
        if m.x >= b[0] && m.x <= b[2] && m.y >= b[1] && m.y <= b[3] && out.len() < 4 {
            out.push(v);
        }
    }
    out
}

/// The visible attribute lettering of the symbol blocks among `objects` (a PDF import keeps the
/// letters in a symbol's box, `DH` in a door holder's, as its block's attribute), as texts.
pub(super) fn symbol_lettering<'d>(objects: impl Iterator<Item = &'d cadaddy_doc::Entity>) -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
    let mut out = Vec::new();
    for e in objects {
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
        for a in ins.attribs.iter().filter(|a| !a.invisible) {
            let t = &a.text;
            let value = t.value.trim();
            let at = t.insert.xy();
            if value.is_empty() || !at.is_finite() || !(t.height.is_finite() && t.height > 0.0) {
                continue;
            }
            if out.len() >= MAX_SYMBOL_LETTERING {
                return out;
            }
            let rotation = if t.rotation.is_finite() { t.rotation } else { 0.0 };
            out.push(cadaddy_mepfix::sheet_facts::TextItem { value: value.to_string(), at, height: t.height, rotation });
        }
    }
    out
}

/// Symbol blocks' lettering read from one sheet, at most.
pub(super) const MAX_SYMBOL_LETTERING: usize = 50_000;

/// Lettering inside a legend drawing: at most this many characters.
pub(super) const MAX_INSIDE_LETTERS: usize = 4;

/// What the legends' drawings say a symbol block a circuit label is printed by is (Q6719).
#[derive(Clone, Debug, PartialEq)]
pub(super) enum LabelledGlyph {
    /// The legend's receptacle (or another outlet's) drawing is found in it.
    Outlet,
    /// Another legend row's drawing is (its words, its sheet): an exhaust fan's, a motor's.
    Other(String, String),
    /// No legend drawing is found in it.
    Unmatched,
    /// Nothing to tell by: no lettering height, nothing drawn.
    Unknown,
}

/// The legend drawings `glyphs` found in a symbol block's insert `e` (its lettering `text_h`
/// high): an outlet's first, else another row's, else none ([`LabelledGlyph`]).
pub(super) fn labelled_glyph(d: &cadaddy_doc::Drawing, e: &cadaddy_doc::Entity, glyphs: &[super::unitmarks::Template], text_h: f64) -> LabelledGlyph {
    if !(text_h.is_finite() && text_h > 0.0) {
        return LabelledGlyph::Unknown;
    }
    let b = cadaddy_doc::entity_bounds(d, e, 0);
    if b.is_empty() {
        return LabelledGlyph::Unknown;
    }
    let mut pieces = Vec::new();
    for part in super::modify::explode_kind(d, e).unwrap_or_default().iter().take(MAX_LABELLED_PARTS) {
        super::unitmarks::pieces(&part.kind, &mut pieces);
    }
    if pieces.is_empty() {
        return LabelledGlyph::Unknown;
    }
    let scene = super::unitmarks::Scene::new(pieces, 4.0 * text_h);
    let area = [b.min.x - text_h, b.min.y - text_h, b.max.x + text_h, b.max.y + text_h];
    let found = super::unitmarks::find_symbols(glyphs, &scene, area, text_h);
    let rows: Vec<&super::unitmarks::Template> = found.iter().filter_map(|f| glyphs.get(f.template)).collect();
    if rows.iter().any(|tp| tp.ifc == "IfcOutlet") {
        return LabelledGlyph::Outlet;
    }
    // (A low voltage outlet's drawing carries no power circuit: the label is a receptacle's drawn
    // by it, as the device reading takes it.)
    match rows.iter().find(|tp| !tp.low_voltage && !super::keynotes::lv_kind(&tp.kind)) {
        Some(tp) => LabelledGlyph::Other(tp.row.clone(), tp.sheet.clone()),
        None if rows.is_empty() => LabelledGlyph::Unmatched,
        None => LabelledGlyph::Unknown,
    }
}

/// Objects of one labelled symbol block looked at, at most.
pub(super) const MAX_LABELLED_PARTS: usize = 256;

/// Objects of one legend symbol looked at, at most.
pub(super) const MAX_TEMPLATE_PARTS: usize = 64;

/// Whether a legend row says a lower-case letter by a circuit is the switch leg of the fixture
/// it feeds ("LOWER CASE LETTERING INDICATES SWITCHING SCHEME (I.E. CONNECT LIGHT FIXTURE TO
/// SWITCH LEG "A")").
pub(super) fn says_leg_rule(row: &str) -> bool {
    let u = row.to_ascii_uppercase();
    u.contains("LOWER CASE") && (u.contains("SWITCH") || u.contains("LEG"))
}

/// A legend table's rows reach at most this many header heights down.
pub(super) const LEGEND_ROWS_H: f64 = 150.0;
/// A part of a legend symbol is at most this many of its row's lettering heights across.
pub(super) const LEGEND_SYMBOL_H: f64 = 3.0;
/// Passes a row's cell grows by the parts touching it, at most.
pub(super) const LEGEND_CELL_GROW_PASSES: usize = 4;
/// Symbols looked at on one legend sheet, at most.
pub(super) const MAX_LEGEND_SYMBOLS: usize = 50_000;

/// Each device whose symbol is a legend row's: that row's kind and IFC class, the row its source.
/// How many took one.
pub(super) fn kinds_from_legend(
    d: &cadaddy_doc::Drawing,
    legend: &BTreeMap<Shape, (String, String)>,
    devices: &mut [super::readers::ReadDevice],
) -> usize {
    let mut n = 0usize;
    let mut shapes: BTreeMap<String, Option<Shape>> = BTreeMap::new();
    for dv in devices.iter_mut() {
        if !(dv.kind.is_empty() || dv.kind == "device") {
            continue;
        }
        let Some(cadaddy_doc::EntityKind::Insert(ins)) = cadaddy_doc::Handle::parse_hex(&dv.handle).and_then(|h| d.model.get(h)).map(|e| &e.kind)
        else {
            continue;
        };
        let shape = shapes.entry(ins.block.clone()).or_insert_with(|| symbol_shape(d, &ins.block));
        let Some((desc, sheet)) = shape.as_ref().and_then(|sh| legend.get(sh)) else { continue };
        let Some((kind, ifc)) = legend_kind(desc) else { continue };
        dv.kind = kind.into();
        dv.ifc_class = ifc.into();
        dv.kind_source = format!("{sheet} legend: {desc}");
        n += 1;
    }
    n
}
