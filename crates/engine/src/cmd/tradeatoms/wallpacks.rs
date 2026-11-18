//! Stud packs at a wall's conditions (Q6792): where one wall meets another's face (an
//! intersection), where two walls' ends meet (a corner), and the jack studs under an engineered
//! header's ends, as the documents give them for that condition, that storey and that kind of
//! wall.
//!
//! What the documents say, in order of authority:
//! - a structural typical detail (`TYPICAL WALL INTERSECTION` with its `(4) 2X6 ...` callouts) or
//!   a framing note (`(4) 2X6 STUDS AT THE LOWER TWO FLOORS, (2) ABOVE`), read off the structural
//!   sheets by the job, or a line of a specification section or submittal: the trades' facts
//!   [`INTERSECTION`], [`CORNER`] and [`ENGINEERED_JACKS`], each kept to the storeys and the kind
//!   of wall its words name;
//! - else the rules' data (`framing.intersection_studs`, `framing.corner_studs`; trade practice).
//!
//! The words a note is read by are rule data (`wordrules.json` `wall_packs.*`); nothing here names
//! a job.

use super::*;
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_mepfix::wordrules;

/// The trades' facts: the studs of the pack at a wall intersection, at a corner, and the jack
/// studs each end of an engineered header (its scope names the header's product word).
pub(crate) const INTERSECTION: &str = "framing.intersection_studs";
pub(crate) const CORNER: &str = "framing.corner_studs";
pub(crate) const ENGINEERED_JACKS: &str = "framing.engineered_jack_studs";

/// Most texts per sheet, sheets, characters of a text and facts kept.
const MAX_TEXTS: usize = 50_000;
const MAX_SHEETS: usize = 64;
const MAX_CHARS: usize = 600;
const MAX_FACTS: usize = 64;
/// A detail's callouts are within this many title heights of its title.
const DETAIL_REACH_H: f64 = 40.0;
/// Most studs a pack is laid with.
pub(crate) const MAX_PACK: usize = 8;

/// The storeys a pack is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Band {
    /// Every storey.
    All,
    /// The lowest `n` storeys.
    Lowest(usize),
    /// The storeys no other band of the same documents' packs names (`ABOVE`).
    Rest,
    /// One level (a set's level code).
    Level(String),
    /// A level and the ones above it.
    From(String),
}

/// A fact's scope: its storeys, the kind of wall (a word its type names) and the header product.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Scope {
    pub band: Band,
    pub walls: Option<String>,
    pub header: Option<String>,
}

impl Scope {
    pub(crate) fn text(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        match &self.band {
            Band::All => {}
            Band::Lowest(n) => parts.push(format!("storeys:lowest:{n}")),
            Band::Rest => parts.push("storeys:rest".into()),
            Band::Level(c) => parts.push(docs::level_scope(c)),
            Band::From(c) => parts.push(format!("storeys:from:{c}")),
        }
        if let Some(w) = &self.walls {
            parts.push(format!("walls:{w}"));
        }
        if let Some(h) = &self.header {
            parts.push(format!("header:{h}"));
        }
        parts.join(";")
    }

    pub(crate) fn parse(s: &str) -> Scope {
        let mut out = Scope { band: Band::All, walls: None, header: None };
        for p in s.split(';').take(8).map(str::trim) {
            if let Some(n) = p.strip_prefix("storeys:lowest:").and_then(|n| n.parse::<usize>().ok()) {
                out.band = Band::Lowest(n.min(200));
            } else if p == "storeys:rest" {
                out.band = Band::Rest;
            } else if let Some(c) = p.strip_prefix("storeys:from:") {
                out.band = Band::From(c.to_string());
            } else if let Some(c) = p.strip_prefix(docs::LEVEL_SCOPE) {
                out.band = Band::Level(c.to_string());
            } else if let Some(w) = p.strip_prefix("walls:") {
                out.walls = Some(w.to_string());
            } else if let Some(h) = p.strip_prefix("header:") {
                out.header = Some(h.to_string());
            }
        }
        out
    }
}

/// Upper case, quotes straightened, the words split out (` A B `, each word padded by spaces).
fn words_of(t: &str) -> String {
    let u: String = t.chars().take(MAX_CHARS).collect::<String>().to_ascii_uppercase();
    let toks: Vec<&str> =
        u.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.')).map(|w| w.trim_end_matches('.')).filter(|w| !w.is_empty()).collect();
    format!(" {} ", toks.join(" "))
}

fn has_word(w: &str, list: &[&str]) -> bool {
    list.iter().any(|x| w.contains(&format!(" {x} ")))
}

/// The stud counts of a text, with where each stands (byte offset of the upper-case text):
/// `(4) 2X6`, `3-2X STUDS`, `(2) STUDS`, and a bare `(2)` in a text about studs (`(2) ABOVE`).
fn counts(text: &str) -> Vec<(usize, usize)> {
    let u: String = text.chars().take(MAX_CHARS).collect::<String>().to_ascii_uppercase();
    let chars: Vec<(usize, char)> = u.char_indices().collect();
    let studs = wordrules::words("wall_packs.stud_words");
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let (at, c) = chars.get(i).copied().unwrap_or((0, ' '));
        let before = if i == 0 { ' ' } else { chars.get(i - 1).map_or(' ', |x| x.1) };
        if !(c.is_ascii_digit() && !before.is_ascii_alphanumeric() && before != '/' && before != '.' && before != '-') {
            i += 1;
            continue;
        }
        let mut j = i;
        let mut n = 0usize;
        while let Some(d) = chars.get(j).and_then(|x| x.1.to_digit(10)) {
            n = n.saturating_mul(10).saturating_add(d as usize);
            j += 1;
        }
        let next = chars.get(j).map_or(' ', |x| x.1);
        let rest: String = chars.iter().skip(j).take(16).map(|x| x.1).collect();
        let rest = rest.trim_start_matches([')', ' ', '-']);
        let stud_next = studs.iter().any(|w| rest.starts_with(w));
        let bracketed = before == '(' && next == ')';
        if (1..=12).contains(&n) && ((stud_next && matches!(next, ')' | ' ' | '-')) || bracketed) {
            out.push((at, n));
        }
        i = j.max(i + 1);
    }
    out
}

/// A count of storeys: digits or a number word.
fn storey_count(w: &str) -> Option<usize> {
    w.parse::<usize>()
        .ok()
        .filter(|n| (1..=60).contains(n))
        .or_else(|| wordrules::first_rule("wall_packs.number_words", |x| x == w).and_then(|r| r.value.parse().ok()))
}

/// The storeys a clause names: `LOWER TWO FLOORS`, `FIRST 3 LEVELS`, `1ST & 2ND FLOOR` (a band
/// per level), `LEVEL 3 AND ABOVE`, `ABOVE`; none when it names none.
fn bands_of(clause: &str) -> Vec<Band> {
    let w = words_of(clause);
    let toks: Vec<&str> = w.split_whitespace().collect();
    let lower = wordrules::words("wall_packs.lower_words");
    let storey = wordrules::words("wall_packs.storey_words");
    for (i, t) in toks.iter().enumerate() {
        if lower.contains(t)
            && let Some(n) = toks.get(i + 1).and_then(|x| storey_count(x))
            && toks.get(i + 2).is_some_and(|x| storey.contains(x))
        {
            return vec![Band::Lowest(n)];
        }
    }
    let rest = has_word(&w, wordrules::words("wall_packs.rest_words"));
    if toks.iter().any(|t| storey.contains(t)) {
        // The clause's level words alone (its stud counts and sizes left out).
        let lead_count =
            clause.trim_start().starts_with(|c: char| c == '(' || c.is_ascii_digit()) && toks.first().is_some_and(|t| t.parse::<u32>().is_ok());
        let levels: String = toks.iter().skip(usize::from(lead_count)).filter(|t| !t.starts_with("2X")).copied().collect::<Vec<_>>().join(" ");
        let codes: Vec<String> = cadaddy_mepfix::sheet_reader::detect_levels(&levels).into_iter().filter(|c| c != "T").take(16).collect();
        if let Some(c) = codes.first() {
            return if rest { vec![Band::From(c.clone())] } else { codes.into_iter().map(Band::Level).collect() };
        }
    }
    if rest { vec![Band::Rest] } else { Vec::new() }
}

/// The kind of wall a text keeps its pack to (`AT SHEAR WALLS` → `SHEAR`).
fn walls_of(w: &str) -> Option<String> {
    wordrules::words("wall_packs.wall_words")
        .iter()
        .find(|x| w.contains(&format!(" {x} WALL ")) || w.contains(&format!(" {x} WALLS ")))
        .map(|x| (*x).to_string())
}

/// The packs one text gives (a note, or a detail's callout read with its title `title`): the
/// facts with `source`, the text quoted.
fn text_facts(text: &str, title: Option<&str>, source: &str, r: &Rules, out: &mut Vec<Fact>) {
    let all = match title {
        Some(t) => format!("{t} {text}"),
        None => text.to_string(),
    };
    let w = words_of(&all);
    let found = counts(text);
    if found.is_empty() {
        return;
    }
    let quote: String = match title {
        Some(t) => format!("{}: {}", t.trim(), text.trim()),
        None => text.trim().to_string(),
    };
    let walls = walls_of(&w);
    // The jacks under an engineered header's ends.
    let jacks = has_word(&w, wordrules::words("wall_packs.jack_words"));
    if jacks {
        let engineered = r.words("framing.header_docs_engineered");
        let (_, n) = found.first().copied().unwrap_or((0, 0));
        for e in engineered.iter().filter(|e| w.contains(&format!(" {e} ")) || w.contains(&format!(" {e}S "))).take(8) {
            let scope = Scope { band: Band::All, walls: walls.clone(), header: Some(e.clone()) };
            push(
                out,
                Fact::new(ENGINEERED_JACKS, format!("({n}) jack studs each end of {e} headers"), Some(n as f64), source, &quote)
                    .scoped(&scope.text()),
            );
        }
        return;
    }
    let mut keys: Vec<&str> = Vec::new();
    if has_word(&w, wordrules::words("wall_packs.intersection_words")) {
        keys.push(INTERSECTION);
    }
    if has_word(&w, wordrules::words("wall_packs.corner_words")) {
        keys.push(CORNER);
    }
    if keys.is_empty() {
        return;
    }
    // Each count with the storeys of its clause (to the next count): `(4) ... LOWER TWO FLOORS,
    // (2) ... ABOVE`; a clause naming none takes the words before the first count (`LOWER TWO
    // FLOORS: (4) 2X6`), else every storey.
    let up: String = text.chars().take(MAX_CHARS).collect::<String>().to_ascii_uppercase();
    let lead = bands_of(up.get(..found.first().map_or(0, |f| f.0)).unwrap_or_default());
    for (k, (at, n)) in found.iter().enumerate() {
        let end = found.get(k + 1).map_or(up.len(), |f| f.0);
        let clause = up.get(*at..end).unwrap_or_default();
        let mut bands = bands_of(clause);
        if bands.is_empty() && k == 0 {
            bands = lead.clone();
        }
        if bands.is_empty() {
            bands.push(Band::All);
        }
        for band in bands {
            let scope = Scope { band, walls: walls.clone(), header: None };
            for key in &keys {
                let what = if *key == CORNER { "corners" } else { "wall intersections" };
                push(out, Fact::new(key, format!("({n}) stud pack at {what}"), Some(*n as f64), source, &quote).scoped(&scope.text()));
            }
        }
    }
}

/// Keep one fact per key and scope: the larger pack (the conservative one).
fn push(out: &mut Vec<Fact>, f: Fact) {
    if out.len() >= MAX_FACTS {
        return;
    }
    if let Some(have) = out.iter_mut().find(|x| x.key == f.key && x.scope == f.scope) {
        if f.number.unwrap_or(0.0) > have.number.unwrap_or(0.0) {
            *have = f;
        }
        return;
    }
    out.push(f);
}

/// A specification section's or submittal's lines that give the packs (`PROVIDE (3) 2X JACK
/// STUDS EACH END OF LVL HEADERS`, `WALL INTERSECTIONS: (4) 2X STUDS AT THE LOWER TWO FLOORS`).
pub(super) fn line_facts(lines: &[(usize, &str)], src: &dyn Fn(usize) -> String, out: &mut Vec<Fact>) {
    let r = Rules::default();
    let mut mine: Vec<Fact> = Vec::new();
    for (at, l) in lines.iter().take(400_000) {
        if l.len() > 4 * MAX_CHARS {
            continue;
        }
        text_facts(l, None, &src(*at), &r, &mut mine);
    }
    for f in mine {
        out.retain(|x| !(x.key == f.key && x.scope == f.scope));
        out.push(f);
    }
}

/// The packs the structural sheets' notes and typical details give: a note naming the condition
/// and its studs in one text, or a detail titled for the condition (`TYPICAL WALL INTERSECTION
/// DETAIL`) with its stud callouts drawn over or beside the title.
pub(crate) fn sheet_facts(sheets: &[(String, Vec<TextItem>)]) -> Vec<Fact> {
    let r = Rules::default();
    let mut out: Vec<Fact> = Vec::new();
    let condition = |w: &str| {
        has_word(w, wordrules::words("wall_packs.intersection_words"))
            || has_word(w, wordrules::words("wall_packs.corner_words"))
            || has_word(w, wordrules::words("wall_packs.jack_words"))
    };
    for (sheet, texts) in sheets.iter().take(MAX_SHEETS) {
        let src = format!("sheet {}", sheet.chars().take(40).collect::<String>());
        let texts: Vec<&TextItem> = texts.iter().take(MAX_TEXTS).collect();
        for t in &texts {
            let w = words_of(&t.value);
            if !condition(&w) {
                continue;
            }
            if !counts(&t.value).is_empty() {
                text_facts(&t.value, None, &src, &r, &mut out);
                continue;
            }
            if !has_word(&w, wordrules::words("wall_packs.title_words")) {
                continue;
            }
            let h = t.height.max(1e-9);
            let reach = DETAIL_REACH_H * h;
            let near = texts
                .iter()
                .filter(|c| !std::ptr::eq(**c, *t))
                .filter(|c| (c.at.x - t.at.x).abs() <= reach && c.at.y >= t.at.y - 2.0 * h && c.at.y <= t.at.y + reach)
                .filter(|c| !counts(&c.value).is_empty() && !condition(&words_of(&c.value)))
                .take(16);
            for c in near {
                text_facts(&c.value, Some(&t.value), &src, &r, &mut out);
            }
        }
    }
    out
}

/// Keep the sheets' facts in the spec beside the trades' documents' (a later reading of the same
/// key and scope replaces it).
pub(crate) fn store(sp: &mut BuildingSpec, facts: Vec<Fact>) {
    if facts.is_empty() {
        return;
    }
    let read = docs::Read { facts, ..docs::Read::default() };
    docs::store(sp, &read, false);
}

/// The storeys of a building, lowest first: each wall's level by the lowest floor of its walls.
pub(crate) fn storeys(levels: &[(String, f64)]) -> Vec<String> {
    let mut v: Vec<(String, f64)> = Vec::new();
    for (l, z) in levels {
        match v.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(l)) {
            Some(x) => x.1 = x.1.min(*z),
            None => v.push((l.clone(), *z)),
        }
    }
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v.into_iter().map(|(l, _)| l).collect()
}

/// A wall's place for the packs: its level, its storey (1: the lowest) of `storeys`, and the
/// words of its type (mark, description, notes; `EXTERIOR` for an exterior type).
pub(crate) struct WallKind<'a> {
    pub level: &'a str,
    pub storey: usize,
    pub storeys: &'a [String],
    pub words: String,
}

/// The pack the documents give `key` for a wall of `kind` (a header product `header` for the
/// engineered jacks): its studs, source and the words it was read from. A pack kept to that
/// kind of wall outranks one for every wall, one kept to storeys outranks one for all; a pack
/// for another kind of wall or other storeys is not this one's.
pub(crate) fn pick(r: &Rules, key: &str, kind: &WallKind, header: Option<&str>) -> Option<(usize, Source, String)> {
    let facts: Vec<(&Fact, Scope)> = r.facts_of(key).take(MAX_FACTS).map(|f| (f, Scope::parse(&f.scope))).collect();
    let storey_of = |code: &str| kind.storeys.iter().position(|l| docs::same_level(code, l)).map(|i| i + 1);
    let walls_ok = |s: &Scope| s.walls.as_deref().is_none_or(|w| kind.words.contains(&format!(" {w} ")));
    let header_ok = |s: &Scope| match (header, s.header.as_deref()) {
        (_, None) => true,
        (Some(h), Some(want)) => h.to_ascii_uppercase().contains(want),
        (None, Some(_)) => false,
    };
    // A band naming this storey (`Rest`: no other band of the same kind of wall names it).
    let names = |b: &Band| match b {
        Band::All | Band::Rest => false,
        Band::Lowest(n) => kind.storey <= *n,
        Band::Level(c) => docs::same_level(c, kind.level),
        Band::From(c) => storey_of(c).is_some_and(|i| kind.storey >= i),
    };
    let matches = |s: &Scope| match &s.band {
        Band::All => true,
        Band::Rest => !facts.iter().any(|(_, o)| o.walls == s.walls && names(&o.band)),
        b => names(b),
    };
    facts
        .iter()
        .filter(|(f, s)| walls_ok(s) && header_ok(s) && matches(s) && f.number.is_some_and(|n| n >= 1.0))
        .max_by_key(|(f, s)| (s.walls.is_some(), s.band != Band::All, f.number.map_or(0, |n| n.round().clamp(0.0, 64.0) as usize)))
        .map(|(f, _)| (f.number.map_or(1, |n| n.round().clamp(1.0, MAX_PACK as f64) as usize), f.source_of(), f.quote.clone()))
}

/// The studs at `key`'s condition for a wall of `kind`: the documents' pack, else the rules'.
pub(crate) fn studs_for(r: &Rules, key: &str, kind: &WallKind) -> (usize, Source, String) {
    pick(r, key, kind, None).unwrap_or_else(|| {
        let n = r.num(key, 2.0).round().clamp(1.0, MAX_PACK as f64) as usize;
        (n, r.source(key), r.source_text(key))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(v: &str, x: f64, y: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: 2.0, rotation: 0.0 }
    }

    fn kind<'a>(level: &'a str, storey: usize, storeys: &'a [String], words: &str) -> WallKind<'a> {
        WallKind { level, storey, storeys, words: format!(" {words} ") }
    }

    #[test]
    fn a_note_gives_packs_by_storey_band() {
        let mut out = Vec::new();
        let lines = [(0usize, "TYPICAL WALL INTERSECTION AT SHEAR WALLS: (4) 2x6 on the lower two floors, (2) above.")];
        line_facts(&lines, &|_| "specification 06 10 00 p.2".into(), &mut out);
        let scopes: Vec<(String, Option<f64>)> = out.iter().map(|f| (f.scope.clone(), f.number)).collect();
        assert_eq!(
            scopes,
            vec![("storeys:lowest:2;walls:SHEAR".to_string(), Some(4.0)), ("storeys:rest;walls:SHEAR".to_string(), Some(2.0))],
            "{out:?}"
        );
        assert!(out.iter().all(|f| f.key == INTERSECTION));
        // The band before the count; a level named.
        let mut out = Vec::new();
        let lines = [(0usize, "CORNERS - LOWER 3 LEVELS: (3) 2X STUDS"), (1, "WALL CORNERS AT 4TH FLOOR AND ABOVE: (2) 2X STUDS")];
        line_facts(&lines, &|_| "s".into(), &mut out);
        let scopes: Vec<(&str, String, Option<f64>)> = out.iter().map(|f| (f.key.as_str(), f.scope.clone(), f.number)).collect();
        assert_eq!(scopes, vec![(CORNER, "storeys:lowest:3".to_string(), Some(3.0)), (CORNER, "storeys:from:4".to_string(), Some(2.0))], "{out:?}");
        // The jacks under engineered headers; a header's jacks never a wall pack.
        let mut out = Vec::new();
        line_facts(&[(0usize, "1. PROVIDE (3) 2X JACK STUDS EACH END OF LVL HEADERS.")], &|_| "s".into(), &mut out);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!((out[0].key.as_str(), out[0].scope.as_str(), out[0].number), (ENGINEERED_JACKS, "header:LVL", Some(3.0)));
        // No condition, no count: nothing.
        let mut out = Vec::new();
        line_facts(&[(0usize, "STUDS AT 16\" O.C."), (1, "WALL INTERSECTION PER DETAIL 5/S-501")], &|_| "s".into(), &mut out);
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_titled_detail_reads_its_callouts() {
        let sheets = vec![(
            "S-9".to_string(),
            vec![
                t("TYPICAL WALL INTERSECTION DETAIL", 100.0, 100.0),
                t("(4) 2X6 STUDS - 1ST & 2ND FLOOR", 95.0, 130.0),
                t("(2) 2X6 STUDS - 3RD FLOOR AND ABOVE", 95.0, 120.0),
                // A note across the sheet, not the detail's.
                t("(6) 2X6 STUD PACK UNDER GIRDER", 900.0, 900.0),
            ],
        )];
        let f = sheet_facts(&sheets);
        let got: Vec<(String, Option<f64>)> = f.iter().map(|x| (x.scope.clone(), x.number)).collect();
        assert!(got.contains(&("level:1".into(), Some(4.0))) && got.contains(&("level:2".into(), Some(4.0))), "{got:?}");
        assert!(got.contains(&("storeys:from:3".into(), Some(2.0))), "{got:?}");
        assert!(f.iter().all(|x| x.key == INTERSECTION && x.source.contains("S-9")), "{f:?}");
    }

    #[test]
    fn the_pick_follows_storey_wall_kind_and_header() {
        let mut r = Rules::default();
        let mut out = Vec::new();
        line_facts(
            &[
                (0usize, "WALL INTERSECTIONS AT SHEAR WALLS: (4) 2X STUDS AT THE LOWER TWO FLOORS, (2) 2X STUDS ABOVE"),
                (1, "(3) JACK STUDS EACH END OF LVL HEADERS"),
            ],
            &|_| "specification 06 10 00".into(),
            &mut out,
        );
        r.facts = out;
        let storeys: Vec<String> = ["1", "2", "3", "4"].iter().map(|s| s.to_string()).collect();
        let n = |level: &str, i: usize, words: &str| pick(&r, INTERSECTION, &kind(level, i, &storeys, words), None).map(|x| x.0);
        assert_eq!(n("1", 1, "S1 SHEAR WALL"), Some(4));
        assert_eq!(n("2", 2, "S1 SHEAR WALL"), Some(4));
        assert_eq!(n("3", 3, "S1 SHEAR WALL"), Some(2));
        assert_eq!(n("4", 4, "S1 SHEAR WALL"), Some(2));
        // Not a shear wall: the rules' default.
        assert_eq!(n("1", 1, "P1 PARTITION"), None);
        assert_eq!(studs_for(&r, INTERSECTION, &kind("1", 1, &storeys, "P1 PARTITION")).0, 2);
        let jacks = |h: Option<&str>| pick(&r, ENGINEERED_JACKS, &kind("1", 1, &storeys, "X"), h).map(|x| x.0);
        assert_eq!(jacks(Some("1 3/4x9 1/4 LVL header")), Some(3));
        assert_eq!(jacks(Some("2x8 header, 2 plies")), None);
        assert_eq!(jacks(None), None);
    }

    #[test]
    fn hostile_text_never_panics() {
        let long = "(9) ".repeat(5_000);
        for s in ["", "(", "()", "(0) 2X", "(99999999999999999999) STUDS AT INTERSECTION", long.as_str(), "INTERSECTION (4) ½ 2X é"] {
            let mut out = Vec::new();
            line_facts(&[(0usize, s)], &|_| "s".into(), &mut out);
            let _ = sheet_facts(&[("S".into(), vec![t(s, 0.0, 0.0), t("TYPICAL CORNER DETAIL", 0.0, -1.0)])]);
        }
    }
}
