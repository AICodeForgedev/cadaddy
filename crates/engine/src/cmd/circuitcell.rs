//! A circuit as a schedule cell or a plan note writes it, read into its parts (Q6733).
//!
//! An equipment schedule's or a typical unit's cell often prints more than the circuit: the panel
//! copy the unit's room takes, the circuit numbers, and the row's load and breaker,
//! `U-101 13,15 (ROOM HEAT PUMP, 20 A 2 P)`. The element's circuit is the schedule's numbers on
//! the panel's schedule name (`U-13,15`), its panel that schedule's name (a typical panel's copy
//! `U-101` is panel `U`, the copy kept as the unit's own panel), its breaker and poles the row's,
//! and the words its `circuit_description`.
//!
//! Nothing here knows one job: the schedule names and the typical copies are the spec's.

use std::collections::BTreeMap;

use cadaddy_walk3d::BuildingSpec;

/// A cell's characters read, at most.
const MAX_CELL: usize = 300;
/// Panels and copies looked at, at most.
const MAX_PANELS: usize = 50_000;
/// Circuit numbers one cell may name (a three-pole breaker's).
const MAX_NUMBERS: usize = 3;
/// A panel name's characters, at most (a typical copy's `U-101` with a long room number).
const MAX_PANEL_NAME: usize = 16;

/// The panel names the documents give a schedule to, and each typical panel copy's schedule.
#[derive(Clone, Debug, Default)]
pub(crate) struct Panels {
    /// The schedules by name (upper case) and as printed.
    schedules: BTreeMap<String, String>,
    /// A copy's tag (upper case) and its schedule's name as printed.
    copies: BTreeMap<String, String>,
}

impl Panels {
    /// The spec's panel schedules (printed, or a panel's own circuit list) and its typical
    /// panels' copies (an equipment record whose `PANEL` names a schedule other than its tag).
    pub(crate) fn of(sp: &BuildingSpec) -> Self {
        let mut schedules = BTreeMap::new();
        for p in sp.mep.panel_schedules.iter().take(MAX_PANELS) {
            let name = p.panel.trim();
            if !name.is_empty() {
                schedules.entry(name.to_ascii_uppercase()).or_insert_with(|| name.to_string());
            }
        }
        for e in sp.mep.equipment.iter().filter(|e| !e.circuits.is_empty()).take(MAX_PANELS) {
            let name = e.tag.trim();
            if !name.is_empty() {
                schedules.entry(name.to_ascii_uppercase()).or_insert_with(|| name.to_string());
            }
        }
        let mut copies = BTreeMap::new();
        for e in sp.mep.equipment.iter().take(MAX_PANELS) {
            let Some(of) = e.properties.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case("PANEL")).map(|(_, v)| v.trim().to_ascii_uppercase())
            else {
                continue;
            };
            let tag = e.tag.trim().to_ascii_uppercase();
            if tag.is_empty() || tag == of {
                continue;
            }
            if let Some(name) = schedules.get(&of) {
                copies.insert(tag, name.clone());
            }
        }
        Panels { schedules, copies }
    }

    /// The schedule a panel name is (its own, or, a typical panel's copy, its schedule's), and
    /// the copy's own name when it is one. None: no schedule of that name.
    pub(crate) fn schedule_of(&self, name: &str) -> Option<(String, Option<String>)> {
        let up = name.trim().to_ascii_uppercase();
        if up.is_empty() {
            return None;
        }
        if let Some(s) = self.schedules.get(&up) {
            return Some((s.clone(), None));
        }
        if let Some(s) = self.copies.get(&up) {
            return Some((s.clone(), Some(name.trim().to_string())));
        }
        // A copy no record lists: the schedule's name, a dash, the copy's number or room
        // (`U-101`), when that schedule is a typical one or the name is no schedule's.
        let (base, copy) = up.rsplit_once('-')?;
        let ok_copy = !copy.is_empty() && copy.chars().all(|c| c.is_ascii_alphanumeric()) && copy.chars().any(|c| c.is_ascii_digit());
        let s = self.schedules.get(base).filter(|_| ok_copy)?;
        Some((s.clone(), Some(name.trim().to_string())))
    }
}

/// A circuit cell read into its parts.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    /// The panel's schedule name (as printed), else the panel the cell names (upper case).
    pub panel: String,
    /// The circuit numbers (`13,15`).
    pub numbers: String,
    /// The typical panel copy the cell names (`U-101`), when it names one.
    pub copy: Option<String>,
    /// Whether the panel is one the documents give a schedule to.
    pub scheduled: bool,
    /// The breaker's trip (amperes) the cell prints.
    pub breaker: Option<String>,
    /// The poles the cell prints.
    pub poles: Option<u32>,
    /// The cell's other words: the load it describes.
    pub description: String,
}

impl Cell {
    /// The circuit as one label: `U-13,15`.
    pub(crate) fn circuit(&self) -> String {
        format!("{}-{}", self.panel, self.numbers)
    }

    /// Whether the cell says more than a plain label (`U-13,15`): a typical copy, the load or
    /// the breaker. A plain one is kept as it was read.
    pub(crate) fn says_more(&self) -> bool {
        self.copy.is_some() || !self.description.is_empty() || self.breaker.is_some() || self.poles.is_some()
    }
}

/// A list of circuit numbers (`13,15`; `13, 15`): each 1 to 84, no leading zero, up to three.
fn numbers_of(s: &str) -> Option<String> {
    let nums: Vec<&str> = s.split(',').map(str::trim).collect();
    let ok = !nums.is_empty()
        && nums.len() <= MAX_NUMBERS
        && nums.iter().all(|n| {
            (1..=2).contains(&n.len())
                && !n.starts_with('0')
                && n.chars().all(|c| c.is_ascii_digit())
                && n.parse::<u32>().is_ok_and(|v| (1..=84).contains(&v))
        });
    ok.then(|| nums.join(","))
}

/// A panel name as a cell writes one: a letter first, then letters, digits and dashes.
fn panel_name(s: &str) -> Option<String> {
    let p = s.trim().trim_end_matches(['-', '/', ':']).trim().to_ascii_uppercase();
    let ok = (1..=MAX_PANEL_NAME).contains(&p.len())
        && p.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !cadaddy_mepfix::wordrules::words("tags.not_panel_words").contains(&p.as_str());
    ok.then_some(p)
}

/// The circuit part of a cell: `U-13,15`, `U/13,15`, `U-101 13,15`, `U-101-13, 15`, or bare
/// numbers with `panel` beside them. Its panel (upper case) and numbers.
fn circuit_part(head: &str, panel: Option<&str>) -> Option<(String, String)> {
    let head = head.trim().trim_end_matches([',', ';', ':']).trim();
    let mut tokens = head.split_whitespace();
    let first = tokens.next()?;
    // After the first token only numbers and commas (`13, 15`): never words joined into a name.
    let rest: String = tokens.collect();
    if !rest.chars().all(|c| c.is_ascii_digit() || c == ',') {
        return None;
    }
    if rest.is_empty() {
        if let Some(n) = numbers_of(first) {
            return Some((panel_name(panel?)?, n));
        }
    } else if let (Some(p), Some(n)) = (panel_name(first), numbers_of(&rest)) {
        // `U 13,15`, `U-101 13,15`, `U-101: 13,15`.
        return Some((p, n));
    }
    let compact = format!("{first}{rest}");
    let (p, n) = compact.rsplit_once(['-', '/'])?;
    Some((panel_name(p)?, numbers_of(n)?))
}

/// A rating part of a cell (`20 A 2 P`, `20A/2P`, `20A`, `2P`, `2 POLE`): its trip and poles.
fn rating(part: &str) -> Option<(Option<String>, Option<u32>)> {
    let up = part.trim().to_ascii_uppercase();
    if up.is_empty() {
        return None;
    }
    // Numbers each followed by a unit word: `A`/`AMP(S)` a trip, `P`/`POLE(S)` poles.
    let mut trip = None;
    let mut poles = None;
    let mut rest = up.as_str();
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/' || c == ',' || c == '-');
        if rest.is_empty() {
            break;
        }
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || digits.len() > 4 {
            return None;
        }
        rest = rest.get(digits.len()..).unwrap_or("").trim_start();
        let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
        rest = rest.get(word.len()..).unwrap_or("");
        match word.as_str() {
            "A" | "AMP" | "AMPS" if trip.is_none() => trip = Some(digits),
            "P" | "POLE" | "POLES" if poles.is_none() => poles = digits.parse::<u32>().ok().filter(|p| (1..=3).contains(p)),
            _ => return None,
        }
    }
    (trip.is_some() || poles.is_some()).then_some((trip, poles))
}

/// A circuit cell read: its panel (a schedule's name where `panels` has one; a typical copy's
/// schedule, the copy kept), numbers, the breaker and poles it prints and the rest of its words.
/// `panel`: the panel printed beside a cell of bare numbers. None: it names no circuit.
pub(crate) fn read(cell: &str, panel: Option<&str>, panels: &Panels) -> Option<Cell> {
    let cell: String = cell.chars().take(MAX_CELL).collect();
    let cell = cell.trim();
    if cell.is_empty() {
        return None;
    }
    // The words after it: in brackets, else after the circuit's first tokens.
    let (head, words) = match cell.split_once('(') {
        Some((h, w)) => (h.to_string(), w.trim_end().trim_end_matches(')').to_string()),
        None => {
            let tokens: Vec<&str> = cell.split_whitespace().collect();
            // The longest lead of up to three tokens that reads as a circuit.
            let n = (1..=tokens.len().min(3)).rev().find(|n| circuit_part(&tokens.get(..*n).unwrap_or_default().join(" "), panel).is_some())?;
            // A list of labels (`SP-11, SP-13`: a sign on two circuits) is no cell.
            if tokens.get(n).is_some_and(|t| super::printcond::parse_circuit(t.trim_matches([',', ';'])).is_some()) {
                return None;
            }
            (tokens.get(..n).unwrap_or_default().join(" "), tokens.get(n..).unwrap_or_default().join(" "))
        }
    };
    let (named, numbers) = circuit_part(&head, panel)?;
    let mut out = Cell { panel: named.clone(), numbers, ..Cell::default() };
    if let Some((schedule, copy)) = panels.schedule_of(&named) {
        out.panel = schedule;
        out.copy = copy;
        out.scheduled = true;
    }
    // The words: a rating part is the breaker's; the rest the load.
    let mut said = Vec::new();
    for part in words.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        // A part's rating may follow its words (`WATER HEATER 30 A 2 P`): the longest tail of
        // it that reads as one.
        let tokens: Vec<&str> = part.split_whitespace().collect();
        let tail = (0..tokens.len()).find_map(|k| rating(&tokens.get(k..).unwrap_or_default().join(" ")).map(|r| (k, r)));
        match tail {
            Some((k, (trip, poles))) => {
                out.breaker = out.breaker.take().or(trip);
                out.poles = out.poles.or(poles);
                if k > 0 {
                    said.push(tokens.get(..k).unwrap_or_default().join(" "));
                }
            }
            None => said.push(part.to_string()),
        }
    }
    out.description = said.join(", ").trim_matches(|c: char| c == '-' || c.is_whitespace()).to_string();
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn panels() -> Panels {
        let sp: BuildingSpec = serde_json::from_value(json!({
            "version": 1, "units_per_foot": 12, "levels": [],
            "mep": {
                "equipment": [
                    {"tag": "Q-1", "kind": "panel", "level": "L1", "min": [0, 0], "max": [1, 1], "properties": {"PANEL": "Q"}},
                    {"tag": "Q-2", "kind": "panel", "level": "L1", "min": [0, 0], "max": [1, 1], "properties": {"PANEL": "Q"}},
                    {"tag": "LP2", "kind": "panel", "level": "L1", "min": [0, 0], "max": [1, 1],
                     "circuits": [{"number": "1", "description": "X", "breaker": "20", "poles": 1}]}
                ],
                "panel_schedules": [
                    {"panel": "Q", "typical_of": 3, "circuits": []},
                    {"panel": "LP1", "circuits": []}
                ]
            }
        }))
        .unwrap_or_else(|e| panic!("{e}"));
        Panels::of(&sp)
    }

    #[test]
    fn a_cell_with_the_copy_the_numbers_and_the_row_reads_as_the_schedules_circuit() {
        let p = panels();
        let c = read("Q-1 13,15 (UNIT HEAT PUMP-1, 20 A 2 P)", None, &p).unwrap_or_else(|| panic!("no read"));
        assert_eq!(c.circuit(), "Q-13,15");
        assert_eq!(c.panel, "Q");
        assert_eq!(c.copy.as_deref(), Some("Q-1"));
        assert_eq!((c.breaker.as_deref(), c.poles), (Some("20"), Some(2)));
        assert_eq!(c.description, "UNIT HEAT PUMP-1");
        assert!(c.scheduled);
        // A copy no record lists (`Q-3`, typical of 3) is the schedule's too.
        let c = read("Q-3 13,15 (UNIT HEAT PUMP-1, 20A/2P)", None, &p).unwrap_or_else(|| panic!("no read"));
        assert_eq!((c.circuit(), c.copy.as_deref()), ("Q-13,15".to_string(), Some("Q-3")));
        assert_eq!((c.breaker.as_deref(), c.poles), (Some("20"), Some(2)));
    }

    #[test]
    fn other_layouts_of_the_cell_read_the_same() {
        let p = panels();
        let want = |c: Option<Cell>| c.map(|c| (c.circuit(), c.copy, c.breaker, c.poles, c.description));
        let one = Some(("Q-13,15".to_string(), Some("Q-2".to_string()), Some("30".to_string()), Some(2), "WATER HEATER".to_string()));
        assert_eq!(want(read("Q-2-13,15 WATER HEATER 30 A 2 P", None, &p)), one);
        assert_eq!(want(read("Q-2-13, 15 (WATER HEATER; 30A; 2 POLE)", None, &p)), one);
        assert_eq!(want(read("13,15 (WATER HEATER, 30 AMPS, 2 POLES)", Some("Q-2"), &p)), one);
        assert_eq!(want(read("Q-2: 13,15 (WATER HEATER, 30A 2P)", None, &p)), one);
        // Plain labels stay what they are; a panel with its own circuit list is a schedule.
        let c = read("LP1-7", None, &p).unwrap_or_else(|| panic!("no read"));
        assert_eq!((c.circuit(), c.copy, c.description.as_str()), ("LP1-7".to_string(), None, ""));
        assert!(read("LP2/1", None, &p).is_some_and(|c| c.scheduled && c.circuit() == "LP2-1"));
        let more = |c: &str| read(c, None, &p).is_some_and(|c| c.says_more());
        assert!(!more("LP1-7") && !more("Q-13,15") && more("Q-1-13,15") && more("Q-1 13,15 (X)") && more("Q-13 (20A)"));
    }

    #[test]
    fn a_cell_naming_no_circuit_is_none_and_an_unknown_panel_stays_unscheduled() {
        let p = panels();
        for bad in ["", "SEE PLANS", "UNIT HEAT PUMP-1", "(20 A 2 P)", "Q-1 99 (X)", "Q-1 13,15,17,19 (X)"] {
            assert_eq!(read(bad, None, &p), None, "{bad}");
        }
        // Several labels are several circuits, not one cell.
        assert_eq!(read("LP1-11, LP1-13", None, &p), None);
        assert_eq!(read("LP1-11 LP1-13", None, &p), None);
        let c = read("ZZ-4 (PUMP)", None, &p).unwrap_or_else(|| panic!("no read"));
        assert_eq!((c.circuit(), c.scheduled, c.description.as_str()), ("ZZ-4".to_string(), false, "PUMP"));
        // No schedules at all: no copy is guessed.
        let none = Panels::default();
        assert!(read("Q-1 13,15 (X)", None, &none).is_some_and(|c| c.panel == "Q-1" && c.copy.is_none() && !c.scheduled));
    }
}
