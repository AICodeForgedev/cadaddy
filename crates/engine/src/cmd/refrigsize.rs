//! Refrigerant line-set sizes (Q6751): what each line of a split system's line set is sized by.
//!
//! A schedule often says only "refrigerant piping sized per manufacturer", and the unit bought is
//! often another maker's than the schedule's (a substitution). The field runs the sizes the
//! approved unit's data sheet gives for its connections. So a line set's suction and liquid lines
//! take, each on its own and in this order:
//! 1. a size the drawings print for the unit (its schedule row's suction or liquid line column);
//! 2. the connection sizes on the approved submittal of the unit actually bought, the outdoor
//!    section's first, else the indoor one's (read with the unit's box, [`super::equipsize`]);
//! 3. only then the usual size for the unit's capacity (rules data: `M-REFRIG-LINESET`
//!    `capacity_sizes`), marked as assumed; with no capacity known, the rule's default.
//!
//! Every line names its basis (the document and page, or the rule). A submittal's size reads
//! `Pipe Connection Size - Liquid  in (mm)  3/8in(9.52mm)`, `Suction: 3/4"`, `Liquid line 1/4 O.D.`,
//! or a header row (`Liquid  Suction`) over its values. A size whose inches and millimetres
//! disagree (`1/2in (9.52mm)`) is a misprint and is not read; neither is a row of several
//! different sizes (a model family's table) nor a `gas` size on a page with no liquid line
//! (a gas-fired unit's fuel connection).

use cadaddy_walk3d::MepEquipment;
use serde_json::Value;
use std::collections::BTreeMap;

/// The rule a line set is laid by (rules data: `tradepractice.json`).
pub(crate) const RULE: &str = "M-REFRIG-LINESET";
/// The connection sizes an approved submittal gives a unit (inches), and where they came from.
pub(crate) const LIQUID_KEY: &str = "LIQUID_LINE_IN";
pub(crate) const SUCTION_KEY: &str = "SUCTION_LINE_IN";
pub(crate) const FROM_KEY: &str = "LINE_SIZES_FROM";
/// Lines of one page and words of one line looked at.
const MAX_LINES: usize = 4_000;
const MAX_TOKENS: usize = 400;
/// Words after a label its size may be, and lines under a header row its values may be.
const REACH: usize = 6;
const HEADER_REACH: usize = 2;
/// A refrigerant tube's outside diameter, inches: anything outside is not one.
const MIN_IN: f64 = 0.12;
const MAX_IN: f64 = 4.2;
/// Inches and millimetres of one size further apart than this (inches) disagree.
const AGREE_IN: f64 = 0.04;
/// Properties of a unit looked at.
const MAX_PROPS: usize = 64;

/// The two lines of a line set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Line {
    Liquid,
    Suction,
}

/// The rules data's words for the lines, and the capacity table.
#[derive(Clone, Debug, Default)]
pub(crate) struct Words {
    liquid: Vec<String>,
    suction: Vec<String>,
    /// Words that name the suction line only on a page that names a liquid line too (`GAS`).
    gas: Vec<String>,
    /// Words before a gas word that make it no refrigerant line (`HOT` gas, `NATURAL` gas).
    not_after: Vec<String>,
    /// (up to Btu/h, suction, liquid), smallest first.
    capacity: Vec<(f64, f64, f64)>,
    default_suction: f64,
    default_liquid: f64,
}

impl Words {
    pub(crate) fn load() -> Self {
        let data = super::provenance::rule_data(RULE);
        let list = |k: &str| -> Vec<String> {
            data.get(k)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|w| w.trim().to_ascii_uppercase())
                .filter(|w| !w.is_empty())
                .take(50)
                .collect()
        };
        let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0);
        let mut capacity: Vec<(f64, f64, f64)> = data
            .get("capacity_sizes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(50)
            .filter_map(|r| Some((num(r, "up_to_btuh")?, num(r, "suction_in")?, num(r, "liquid_in")?)))
            .collect();
        capacity.sort_by(|a, b| a.0.total_cmp(&b.0));
        let default_suction = num(&data, "default_size_in").unwrap_or(0.875);
        let default_liquid = num(&data, "default_liquid_in").unwrap_or(0.375);
        Words {
            liquid: list("liquid_words"),
            suction: list("suction_words"),
            gas: list("gas_words"),
            not_after: list("not_after_words"),
            capacity,
            default_suction,
            default_liquid,
        }
    }
}

/// The sizes one page gives (inches).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Conn {
    pub liquid_in: Option<f64>,
    pub suction_in: Option<f64>,
}

impl Conn {
    pub(crate) fn any(&self) -> bool {
        self.liquid_in.is_some() || self.suction_in.is_some()
    }
}

/// A word without the marks around it (`•PIPE`, `LIQUID:`, `(MM)`).
fn bare(t: &str) -> &str {
    t.trim_matches(|c: char| !c.is_ascii_alphanumeric())
}

/// A plain number: `3`, `0.375`.
fn number(s: &str) -> Option<f64> {
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit() || c == '.') || s.chars().filter(|c| *c == '.').count() > 1 {
        return None;
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A fraction of an inch, whole or mixed: `3/8`, `1-1/8`, `1.1/8` (some sheets print a dot).
fn fraction(s: &str) -> Option<f64> {
    let (whole, part) = match s.rsplit_once(['-', '.']) {
        Some((w, p)) if p.contains('/') => (number(w)?, p),
        _ => (0.0, s),
    };
    let (a, b) = part.split_once('/')?;
    let (a, b) = (number(a)?, number(b)?);
    (b >= 1.0 && a < b).then(|| whole + a / b)
}

/// A length in millimetres: `9.52MM` (with its unit).
fn mm(s: &str) -> Option<f64> {
    number(s.strip_suffix("MM")?.trim())
}

/// What a word is as a tube size: `None` no size at all; `Some(None)` a size not to be read
/// (its inches and millimetres disagree); `Some(Some(inches))`. `next`: the word after it (its
/// millimetres in brackets: `1/4in (6.35mm)`).
fn tube(tok: &str, next: Option<&str>) -> Option<Option<f64>> {
    let t = tok.trim().trim_start_matches(['Ø', '⌀']).to_ascii_uppercase();
    let t = t.trim_end_matches([',', ';', ':']);
    let (main, paren) = match t.split_once('(') {
        Some((m, p)) => (m.trim(), Some(p.trim_end_matches(')').trim())),
        None => (t.trim(), None),
    };
    let main = main.trim_end_matches(['.', ')']);
    let metric = |p: Option<&str>| p.and_then(mm);
    let (inches, mm_in) = if let Some(v) = mm(main) {
        (None, Some(v / 25.4))
    } else {
        let marked = ["INCHES", "INCH", "IN", "\"", "”", "''"].iter().find_map(|u| main.strip_suffix(u));
        let body = marked.unwrap_or(main).trim();
        let v = match fraction(body) {
            Some(v) => v,
            // A decimal is a size only with its unit (`0.375in`); a bare one is another value.
            None if marked.is_some() => number(body)?,
            None => return None,
        };
        let paren_mm = metric(paren).or_else(|| next.filter(|n| n.trim().starts_with('(')).and_then(|n| mm(&bare(n).to_ascii_uppercase())));
        (Some(v), paren_mm.map(|m| m / 25.4))
    };
    let v = match (inches, mm_in) {
        (Some(i), Some(m)) if (i - m).abs() > AGREE_IN => return Some(None),
        (Some(i), _) => i,
        // Millimetres alone: the tube's nominal size, the nearest eighth.
        (None, Some(m)) => (m * 8.0).round() / 8.0,
        (None, None) => return None,
    };
    (MIN_IN..=MAX_IN).contains(&v).then_some(Some(v))
}

/// What a word labels: a line's label (`Some(Some(line))`), a gas word (`Some(None)`).
fn label(words: &Words, w: &str, before: &str) -> Option<Option<Line>> {
    if words.liquid.iter().any(|x| x == w) {
        Some(Some(Line::Liquid))
    } else if words.suction.iter().any(|x| x == w) {
        Some(Some(Line::Suction))
    } else if words.gas.iter().any(|x| x == w) && !words.not_after.iter().any(|x| x == before) {
        Some(None)
    } else {
        None
    }
}

/// The connection sizes one page gives (see the module doc).
pub(crate) fn connections_in(page: &str, words: &Words) -> Conn {
    let mut liquid: Option<f64> = None;
    let mut suction: Option<f64> = None;
    let mut gas: Option<f64> = None;
    let lines: Vec<Vec<&str>> = page.lines().take(MAX_LINES).map(|l| l.split_whitespace().take(MAX_TOKENS).collect()).collect();
    let mut put = |which: Option<Line>, v: f64| {
        let slot = match which {
            Some(Line::Liquid) => &mut liquid,
            Some(Line::Suction) => &mut suction,
            None => &mut gas,
        };
        if slot.is_none() {
            *slot = Some(v);
        }
    };
    for (li, toks) in lines.iter().enumerate() {
        let up: Vec<String> = toks.iter().map(|t| bare(t).to_ascii_uppercase()).collect();
        // The labels on the line, and whether each found its size after it.
        let mut labels: Vec<(Option<Line>, bool)> = Vec::new();
        for (i, w) in up.iter().enumerate() {
            let before = i.checked_sub(1).and_then(|p| up.get(p)).map_or("", String::as_str);
            let Some(which) = label(words, w, before) else { continue };
            let mut found = false;
            for j in i + 1..(i + 1 + REACH).min(toks.len()) {
                let (Some(tok), Some(w2)) = (toks.get(j), up.get(j)) else { break };
                if label(words, w2, up.get(j - 1).map_or("", String::as_str)).is_some() {
                    break;
                }
                match tube(tok, toks.get(j + 1).copied()) {
                    Some(size) => {
                        // A row of several sizes (a family's table) is no one unit's.
                        let more: Vec<f64> = (j + 1..(j + 4).min(toks.len()))
                            .map_while(|k| toks.get(k).and_then(|t| tube(t, toks.get(k + 1).copied())))
                            .flatten()
                            .collect();
                        if let Some(v) = size.filter(|v| more.iter().all(|m| (m - v).abs() < 1e-6)) {
                            put(which, v);
                        }
                        found = true;
                        break;
                    }
                    // Another value (a flow, a length): not this label's.
                    None if number(w2).is_some() => break,
                    None => {}
                }
            }
            labels.push((which, found));
        }
        // A header row (`Liquid  Suction`) over its values: the sizes of the first line below
        // with as many, in the labels' order.
        if labels.len() >= 2 && labels.iter().all(|(_, f)| !f) {
            for below in lines.iter().skip(li + 1).take(HEADER_REACH) {
                let sizes: Vec<Option<f64>> = below.iter().enumerate().filter_map(|(k, t)| tube(t, below.get(k + 1).copied())).collect();
                if sizes.len() == labels.len() {
                    for ((which, _), v) in labels.iter().zip(sizes) {
                        if let Some(v) = v {
                            put(*which, v);
                        }
                    }
                    break;
                }
            }
        }
    }
    // A gas line is the suction line only beside a liquid line.
    Conn { liquid_in: liquid, suction_in: suction.or(gas.filter(|_| liquid.is_some())) }
}

/// A size as the trade writes it: `3/4`, `1-1/8`, else to 3 places.
pub(crate) fn frac(v: f64) -> String {
    let n = (v * 16.0).round();
    if (v * 16.0 - n).abs() > 1e-3 || !(1.0..=1600.0).contains(&n) {
        return format!("{:.3}", v);
    }
    let n = n as u32;
    let (whole, mut num, mut den) = (n / 16, n % 16, 16u32);
    while num > 0 && num % 2 == 0 {
        num /= 2;
        den /= 2;
    }
    match (whole, num) {
        (w, 0) => format!("{w}"),
        (0, a) => format!("{a}/{den}"),
        (w, a) => format!("{w}-{a}/{den}"),
    }
}

/// The size a property's value gives (`3/8"`, `7/8 O.D.`, `9.52 mm`), if one.
fn size_in_text(v: &str) -> Option<f64> {
    let toks: Vec<&str> = v.split_whitespace().take(8).collect();
    let mut out = None;
    for (k, t) in toks.iter().enumerate() {
        let joined;
        // `9.52 mm`: the number and its unit.
        let t = match toks.get(k + 1) {
            Some(u) if u.eq_ignore_ascii_case("mm") || u.eq_ignore_ascii_case("in") || *u == "\"" => {
                joined = format!("{t}{u}");
                joined.as_str()
            }
            _ => t,
        };
        if let Some(s) = tube(t, toks.get(k + 1).copied()) {
            // Two different sizes in one cell (`3/8 / 7/8`): not one line's.
            match (out, s) {
                (None, Some(v)) => out = Some(v),
                (Some(a), Some(b)) if (a - b).abs() > 1e-6 => return None,
                _ => {}
            }
        }
    }
    out
}

/// What a unit's schedule row prints for a line (its column's name says which): the size, and
/// the column.
fn scheduled(e: &MepEquipment, line: Line, words: &Words) -> Option<(f64, String)> {
    let mine = match line {
        Line::Liquid => &words.liquid,
        Line::Suction => &words.suction,
    };
    e.properties.iter().take(MAX_PROPS).filter(|(k, _)| ![LIQUID_KEY, SUCTION_KEY, FROM_KEY].contains(&k.as_str())).find_map(|(k, v)| {
        let key: Vec<String> = k.split(|c: char| !c.is_ascii_alphanumeric()).map(str::to_ascii_uppercase).collect();
        key.iter().any(|w| mine.contains(w)).then(|| size_in_text(v)).flatten().map(|s| (s, k.clone()))
    })
}

/// A unit's cooling capacity (Btu/h) by its schedule row: tons (`NOMINAL 3`, `TONS`), MBH or Btu/h.
pub(crate) fn capacity_btuh(e: &MepEquipment) -> Option<f64> {
    for (k, v) in e.properties.iter().take(MAX_PROPS) {
        let key = k.to_ascii_uppercase();
        let val = v.to_ascii_uppercase();
        let Some(n) = val.split(|c: char| !(c.is_ascii_digit() || c == '.')).find_map(number).filter(|n| *n > 0.0) else { continue };
        let says = |w: &str| key.contains(w) || val.contains(w);
        let tons = key.contains("TON") || val.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w == "TON" || w == "TONS");
        let btuh = if tons || (key == "NOMINAL" && n <= 50.0) {
            n * 12_000.0
        } else if says("MBH") {
            n * 1_000.0
        } else if says("BTU") && n >= 1_000.0 {
            n
        } else {
            continue;
        };
        if btuh.is_finite() && (1_000.0..=2_000_000.0).contains(&btuh) {
            return Some(btuh);
        }
    }
    None
}

/// One line's size and what it is by: `schedule`, `submittal` or `rule`, and the basis in words.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sized {
    pub size_in: f64,
    pub source: &'static str,
    pub basis: String,
}

/// The sizes of the line set from `out` (the outdoor section) to `to` (the unit it serves), in
/// the module doc's order: (suction, liquid).
pub(crate) fn line_sizes(out: &MepEquipment, to: &MepEquipment, words: &Words) -> (Sized, Sized) {
    let one = |line: Line| -> Sized {
        let name = match line {
            Line::Liquid => "liquid",
            Line::Suction => "suction",
        };
        for e in [out, to] {
            if let Some((v, col)) = scheduled(e, line, words) {
                return Sized { size_in: v, source: "schedule", basis: format!("{name} {} in: {}'s schedule ({col})", frac(v), e.tag) };
            }
        }
        let key = match line {
            Line::Liquid => LIQUID_KEY,
            Line::Suction => SUCTION_KEY,
        };
        for e in [out, to] {
            if let Some(v) = e.properties.get(key).and_then(|v| number(v.trim())).filter(|v| (MIN_IN..=MAX_IN).contains(v)) {
                let from = e.properties.get(FROM_KEY).map_or("its approved submittal", String::as_str);
                return Sized { size_in: v, source: "submittal", basis: format!("{name} {} in: {}'s connection, {from}", frac(v), e.tag) };
            }
        }
        let cap = capacity_btuh(out).or_else(|| capacity_btuh(to));
        let row = cap.and_then(|c| words.capacity.iter().find(|(up, _, _)| c <= *up + 1e-6));
        let (v, why) = match (row, cap) {
            (Some(&(_, s, l)), Some(c)) => {
                (if line == Line::Suction { s } else { l }, format!("assumed, the usual size for {:.0} Btu/h (capacity table)", c))
            }
            _ => (
                if line == Line::Suction { words.default_suction } else { words.default_liquid },
                "assumed, the rule's default (no capacity known)".to_string(),
            ),
        };
        Sized { size_in: v, source: "rule", basis: format!("{name} {} in: {why}; the approved unit's data governs", frac(v)) }
    };
    (one(Line::Suction), one(Line::Liquid))
}

/// Writes what an approved submittal gives each unit's connections onto it (`got`: by unit tag,
/// the sizes and their source). A size the unit already has from another submittal stays. How
/// many units took one.
pub(crate) fn apply(eq: &mut [MepEquipment], got: &BTreeMap<String, (Conn, String)>) -> usize {
    let mut n = 0usize;
    for e in eq.iter_mut() {
        let Some((c, src)) = super::equipsize::canon(&e.tag).and_then(|t| got.get(&t)) else { continue };
        let mut took = false;
        for (key, v) in [(LIQUID_KEY, c.liquid_in), (SUCTION_KEY, c.suction_in)] {
            if let Some(v) = v {
                e.properties.insert(key.to_string(), format!("{v}"));
                took = true;
            }
        }
        if took {
            e.properties.insert(FROM_KEY.to_string(), src.clone());
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Words {
        Words::load()
    }

    #[test]
    fn a_tube_size_reads_in_its_usual_forms_and_a_misprint_is_not_read() {
        assert_eq!(tube("3/8in(9.52mm)", None), Some(Some(0.375)));
        assert_eq!(tube("3/4\"", None), Some(Some(0.75)));
        assert_eq!(tube("1-1/8\"", None), Some(Some(1.125)));
        assert_eq!(tube("Ø15.88mm", None), Some(Some(0.625)));
        assert_eq!(tube("0.375in", None), Some(Some(0.375)));
        assert_eq!(tube("1/4in", Some("(6.35mm)")), Some(Some(0.25)));
        // Inches and millimetres that disagree: a misprint.
        assert_eq!(tube("1/2in", Some("(9.52mm)")), Some(None));
        // Not sizes: a flow, a voltage, a bare decimal.
        assert_eq!(tube("1188.97~865.24", None), None);
        assert_eq!(tube("208-230/1/60", None), None);
        assert_eq!(tube("49.02(1245)", None), None);
        assert_eq!(frac(1.125), "1-1/8");
        assert_eq!(frac(0.375), "3/8");
    }

    #[test]
    fn a_data_sheets_connection_rows_give_both_lines() {
        let w = words();
        let page = "Piping Lift   ft (m)   98.42(30)   Number of Fan Speeds   4\n\
                    Pipe Connection Size - Liquid   in (mm)   3/8in(9.52mm)   Indoor Unit   Airflow   CFM   1100~800\n\
                    Pipe Connection Size - Suction   in (mm)   3/4in(19mm)   Sound Pressure   dB(A)   25\n";
        assert_eq!(connections_in(page, &w), Conn { liquid_in: Some(0.375), suction_in: Some(0.75) });
        // Bullets, a misprint left out.
        let bullets = "•Pipe Connection Size - Liquid: 1/4in (6.35mm)\n•Pipe Connection Size - Suction: 1/2in (9.52mm)\n";
        assert_eq!(connections_in(bullets, &w), Conn { liquid_in: Some(0.25), suction_in: None });
        // A header row over its values; the gas line beside a liquid line is the suction line.
        let header = "REFRIGERANT CONNECTIONS\nLIQUID LINE   GAS LINE\n1/4\" O.D.   1/2\" O.D.\n";
        assert_eq!(connections_in(header, &w), Conn { liquid_in: Some(0.25), suction_in: Some(0.5) });
        // A fuel connection is no suction line; hot gas neither.
        assert_eq!(connections_in("Gas connection 1/2\" NPT\nHot gas bypass 5/8\"\n", &w), Conn::default());
        // A model family's row: no one unit's.
        assert_eq!(connections_in("Liquid line 1/4\" 1/4\" 3/8\" 3/8\"\n", &w).liquid_in, None);
    }

    #[test]
    fn the_drawings_then_the_submittal_then_the_capacity_table() {
        let w = words();
        let unit = |tag: &str, props: &[(&str, &str)]| MepEquipment {
            tag: tag.into(),
            properties: props.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        };
        // A 3-ton unit, per manufacturer, its approved substitute's sheet giving the sizes.
        let out = unit(
            "CU-9",
            &[
                ("NOMINAL", "3"),
                ("SUCTION LINE", "PER MANUFACTURER"),
                (SUCTION_KEY, "0.75"),
                (LIQUID_KEY, "0.375"),
                (FROM_KEY, "submittal s.pdf p.4"),
            ],
        );
        let to = unit("AHU-9", &[]);
        let (s, l) = line_sizes(&out, &to, &w);
        assert_eq!((s.size_in, s.source, l.size_in, l.source), (0.75, "submittal", 0.375, "submittal"));
        assert!(s.basis.contains("s.pdf p.4") && s.basis.contains("3/4"), "{}", s.basis);
        // A size the schedule prints governs.
        let printed = unit("CU-9", &[("SUCTION LINE", "7/8\""), (SUCTION_KEY, "0.75"), (FROM_KEY, "submittal s.pdf p.4")]);
        let (s, _) = line_sizes(&printed, &to, &w);
        assert_eq!((s.size_in, s.source), (0.875, "schedule"));
        // Nothing but the capacity: the table's size, marked as assumed.
        let bare_unit = unit("CU-9", &[("NOMINAL", "1")]);
        let (s, l) = line_sizes(&bare_unit, &to, &w);
        assert_eq!((s.size_in, s.source, l.size_in), (0.375, "rule", 0.25));
        assert!(s.basis.contains("assumed"), "{}", s.basis);
        // The indoor unit's sheet when the outdoor one's gives none.
        let indoor = unit("AHU-9", &[(LIQUID_KEY, "0.25"), (FROM_KEY, "submittal t.pdf p.2")]);
        let (_, l) = line_sizes(&bare_unit, &indoor, &w);
        assert_eq!((l.size_in, l.source), (0.25, "submittal"));
    }
}
