//! The service letters a set's plumbing legend gives its line types (Q6872): `—— D ——
//! CONDENSATE LINE (D)` makes a line broken by `D` letters condensate. A one- or two-letter code
//! is only trusted through the set's own legend (never a global `D` = drain): the pipe reader
//! ([`super::mep`]) takes the legend's word for a code the trade's letters don't know, and for
//! one too short to be sure of alone (`pipes.size_only_letters`: `SW` soil waste or soft water).

use cadaddy_doc::Drawing;
use cadaddy_mepfix::sheet_facts::TextItem;

/// Most texts of one page looked at.
const MAX_LEGEND_TEXTS: usize = 20_000;

/// Most codes kept from a set's legends.
const MAX_CODES: usize = 64;

/// Longest code a legend row's description gives in brackets (`(HWR)`): a longer word there is
/// a calculation's or a note's (`DEMAND (FLOW)`).
const MAX_BRACKETED_CHARS: usize = 3;

/// Longest code a legend row letters left of its description (`—D—`, `—ST—`): a longer word
/// there is an abbreviation list's, not a line type's sample.
const MAX_SAMPLE_CHARS: usize = 2;

/// How far left of its description (its lettering's heights) a row's sample code may stand.
const SAMPLE_REACH_H: f64 = 15.0;

/// How far off its description's line (its lettering's heights) a row's sample code may stand.
const SAMPLE_ROW_H: f64 = 0.6;

/// One code of a legend: the code (upper case), our system, and the legend's words for it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LegendCode {
    pub code: String,
    pub system: &'static str,
    pub words: String,
}

/// The codes a set's legends give its line types that the pipe reader takes their word for
/// (see the module's notes).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LineLegend {
    pub codes: Vec<LegendCode>,
}

impl LineLegend {
    /// The system the legend gives `code`: the code exactly, any case (lettering read with a
    /// stray mark, `V'`, `G,`, is no code).
    pub(crate) fn system(&self, code: &str) -> Option<&'static str> {
        let c = code.trim();
        if c.is_empty() {
            return None;
        }
        self.codes.iter().find(|k| k.code.eq_ignore_ascii_case(c)).map(|k| k.system)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    /// Adds `other`'s codes this legend doesn't have (the first legend read decides a code).
    pub(crate) fn add(&mut self, other: LineLegend) {
        for k in other.codes {
            if self.codes.len() >= MAX_CODES {
                break;
            }
            if !self.codes.iter().any(|c| c.code == k.code) {
                self.codes.push(k);
            }
        }
    }

    /// How the job's log says it: `D = CD ("CONDENSATE LINE (D)")`, ...
    pub(crate) fn said(&self) -> String {
        self.codes.iter().map(|k| format!("{} = {} (\"{}\")", k.code, k.system, k.words)).collect::<Vec<_>>().join(", ")
    }
}

/// The system a legend's words give a line: the first of the rules data's
/// `pipes.legend_service_phrases` the words have (`INDIRECT WASTE` is no sanitary line, `HOT
/// WATER RETURN` no hot water), else the last word that writes a system out
/// (`pipes.size_label_system_names`: `CONDENSATE` → `CD`), the line's name ending on what it is
/// (`SANITARY VENT` is a vent).
fn service_of(words: &str) -> Option<&'static str> {
    let up = format!(" {} ", words.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).collect::<Vec<_>>().join(" "));
    let phrased = cadaddy_mepfix::wordrules::pairs("pipes.legend_service_phrases")
        .iter()
        .find(|(phrase, _)| up.contains(&format!(" {} ", phrase.to_ascii_uppercase())))
        .and_then(|(_, code)| super::mep::system_code(code));
    phrased.or_else(|| up.split_whitespace().rev().find_map(super::mep::system_name))
}

/// Whether the legend decides `code`: one the trade's letters don't know, or one too short to be
/// sure of alone.
fn legend_decides(code: &str) -> bool {
    super::mep::system_code(code).is_none() || super::mep::size_only_code(code)
}

/// Whether a legend row's words are a line type's name: a few words with no figure in them
/// (not a note's `3/4" FILTERED COLD WATER TO ...`, a size's `4"GREASE`, a formula).
fn plain_name(s: &str) -> bool {
    let n = s.split_whitespace().count();
    n > 0 && n <= MAX_NAME_WORDS && !s.chars().any(|c| c.is_ascii_digit() || c == '"')
}

/// Most words of a line type's name in a legend.
const MAX_NAME_WORDS: usize = 6;

/// A code as a legend letters one: letters only, upper case, at most `max` of them.
fn code_word(s: &str, max: usize) -> Option<String> {
    let c = s.trim();
    (!c.is_empty() && c.chars().count() <= max && c.chars().all(|ch| ch.is_ascii_uppercase())).then(|| c.to_string())
}

/// The line-type codes one page's legend gives (see the module's notes): a row whose description
/// names a service and gives its code in brackets (`CONDENSATE LINE (D)`, `STORM LINE (ST)-
/// BELOW SLAB`), or letters a short code left of it in its row (the line type's sample: `—D—`
/// before `CONDENSATE LINE`). A code two rows give different services is no code of the legend.
pub(crate) fn read_page(texts: &[TextItem]) -> LineLegend {
    let texts: Vec<&TextItem> =
        texts.iter().filter(|t| t.rotation.abs() < 0.05 && t.height.is_finite() && t.height > 0.0).take(MAX_LEGEND_TEXTS).collect();
    let mut found: Vec<LegendCode> = Vec::new();
    let mut torn: Vec<String> = Vec::new();
    let mut put = |code: String, system: &'static str, words: &str| {
        if !legend_decides(&code) || torn.contains(&code) {
            return;
        }
        match found.iter().position(|k| k.code == code) {
            Some(i) if found.get(i).is_some_and(|k| k.system != system) => {
                found.remove(i);
                torn.push(code);
            }
            Some(_) => {}
            None => found.push(LegendCode { code, system, words: words.trim().to_string() }),
        }
    };
    for t in &texts {
        let v = t.value.trim();
        // A description with its code in brackets, ending its name (`COLD WATER (CW)- BELOW
        // SLAB`): not a word's plural (`CARBONATOR(S)`) nor a quantity's unit (`AT METER (LB):`).
        if let Some((name, rest)) = v.split_once('(')
            && name.ends_with(char::is_whitespace)
            && let Some((inside, after)) = rest.split_once(')')
            && after.trim_start().chars().next().is_none_or(|c| c == '-')
            && plain_name(name)
            && let Some(code) = code_word(inside, MAX_BRACKETED_CHARS)
            && let Some(system) = service_of(name)
        {
            put(code, system, v);
            continue;
        }
        // A description with its line type's sample code left of it in its row (its name: the
        // words before what it says in brackets, `SANITARY WASTE (ABOVE FLOOR)`).
        let name = v.split('(').next().unwrap_or(v);
        let Some(system) = Some(name).filter(|n| plain_name(n)).and_then(service_of) else { continue };
        let h = t.height;
        let sample = texts
            .iter()
            .filter(|s| {
                let dx = t.at.x - s.at.x;
                dx > 0.0 && dx <= SAMPLE_REACH_H * h && (s.at.y - t.at.y).abs() <= SAMPLE_ROW_H * h
            })
            .min_by(|a, b| (t.at.x - a.at.x).total_cmp(&(t.at.x - b.at.x)));
        if let Some(code) = sample.and_then(|s| code_word(&s.value, MAX_SAMPLE_CHARS)) {
            put(code, system, v);
        }
    }
    found.truncate(MAX_CODES);
    LineLegend { codes: found }
}

/// The codes of the legends on `pages` (`(sheet, page)`), the first page's word on a code first.
pub(crate) fn read_pages(pages: &[(String, Drawing)]) -> LineLegend {
    let mut out = LineLegend::default();
    for (_, d) in pages {
        out.add(read_page(&cadaddy_mepfix::sheet_facts::texts(d)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec2;

    fn t(x: f64, y: f64, v: &str) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 0.1, rotation: 0.0 }
    }

    /// A plumbing legend's line types: the codes it decides are read, with their services; a code
    /// the trade's letters already know for certain is left to them.
    #[test]
    fn a_legends_line_type_codes_are_read() {
        let page = [
            t(26.7, 18.5, "LINETYPES:"),
            t(28.0, 17.95, "COLD WATER (CW)"),
            t(27.2, 17.46, "FW"),
            t(28.0, 17.46, "FILTERED WATER SUPPLY (FW)"),
            t(28.0, 17.2, "SOFT COLD WATER (SW)"),
            t(27.27, 16.2, "D"),
            t(28.0, 16.19, "CONDENSATE LINE (D)"),
            t(27.2, 14.94, "ST"),
            t(28.0, 14.94, "STORM LINE (ST)- ABOVE SLAB/GRADE"),
            t(20.0, 12.0, "IW"),
            t(21.0, 12.0, "INDIRECT WASTE"),
            t(20.0, 11.0, "CO"),
            t(21.0, 11.0, "CLEANOUT"),
            t(20.0, 10.0, "V"),
            t(21.0, 10.0, "SANITARY VENT"),
            t(20.0, 9.0, "W"),
            t(21.0, 9.0, "SANITARY WASTE (ABOVE FLOOR)"),
            t(10.0, 9.0, "TOTAL HOT WATER DEMAND (FLOW):"),
            t(20.0, 8.0, "T"),
            t(21.0, 8.0, "4\"GREASE"),
            t(10.0, 7.0, "3/4\" FILTERED COLD WATER TO CARBONATOR(S). INSTALL BACKFLOW"),
            t(10.0, 6.0, "GAS PRESSURE AT METER (LB):"),
        ];
        let l = read_page(&page);
        assert_eq!(l.system("D"), Some("CD"), "{l:?}");
        assert_eq!(l.system("d"), Some("CD"));
        assert_eq!(l.system("D'"), None, "lettering read with a stray mark is no code");
        assert_eq!(l.system("SW"), Some("CW"), "soft water, not soil waste: {l:?}");
        assert_eq!(l.system("IW"), Some("CD"), "an indirect waste is no sanitary line: {l:?}");
        assert_eq!(l.system("ST"), None, "storm's own code stays the trade's");
        assert_eq!(l.system("CW"), None);
        assert_eq!(l.system("FW"), None, "a description naming no service decides nothing");
        assert_eq!(l.system("CO"), None);
        assert_eq!(l.system("V"), Some("V"), "a sanitary vent is a vent: {l:?}");
        assert_eq!(l.system("W"), Some("SAN"), "{l:?}");
        assert_eq!(l.system("FLOW"), None, "a calculation's word in brackets is no code: {l:?}");
        assert_eq!(l.system("T"), None, "a size's label is no line type's name: {l:?}");
        assert_eq!(l.system("S"), None, "a word's plural is no code: {l:?}");
        assert_eq!(l.system("LB"), None, "a quantity's unit is no code: {l:?}");
    }

    /// Two rows giving one code different services: the legend decides nothing for it.
    #[test]
    fn a_code_two_rows_give_different_services_is_dropped() {
        let l = read_page(&[t(28.0, 16.0, "CONDENSATE LINE (D)"), t(28.0, 15.0, "STORM DRAIN (D)")]);
        assert_eq!(l.system("D"), None, "{l:?}");
    }
}
