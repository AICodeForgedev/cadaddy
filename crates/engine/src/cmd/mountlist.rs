//! The mounting heights a set's notes list (Q6158): a general note's list of device heights
//!
//! ```text
//! 9. WIRING DEVICE MOUNTED HEIGHTS (UNLESS NOTED):
//!     • LIGHT SWITCH        3'-10" AFF TO TOP
//!     • RECEPTACLES          1'-4" CENTERLINE
//! ```
//!
//! and an accessibility sheet's numbered list of what goes how high
//!
//! ```text
//! 3. WATER CLOSETS (TO TOP OF SEAT): STANDARD = 15" TO 16". ADA (TO TOP OF
//!    SEAT) = 17" TO 19". ADA TRIP LEVER = 44" MAX.
//! ```
//!
//! Each entry keeps what it is for (its subject), the height for a standard room and for an
//! accessible one, what the height is measured to on the item (its middle, top or bottom), and
//! the words read. A keyed note (`4. RECEPTACLE FOR THE UNIT HEATER … MOUNT 24" AFF`) is no list: only a
//! numbered note whose heading says it lists heights, or one written `STANDARD =` / `ADA =` (an
//! accessible reach too: `ADA FORWARD REACH = 48" MAX.`), is read. Every scan is capped; nothing
//! here panics.

use std::collections::BTreeSet;

use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::MountNote;

/// Numbered notes looked at, at most.
const MAX_ITEMS: usize = 5_000;
/// Lines one numbered note may run to.
const MAX_LINES: usize = 16;
/// A note's next line starts within this many text heights below the one before.
const LINE_GAP: f64 = 2.5;
/// A note's lines start this far right of its number at most (text heights): its values'
/// column too (`1'-4" CENTERLINE` beside `RECEPTACLES`).
const NOTE_WIDTH: f64 = 30.0;
/// Entries read off one set, at most.
pub const MAX_ENTRIES: usize = 2_000;
/// The heights a list gives, inches: 0 (in the floor) to 20'.
const RANGE: (f64, f64) = (0.0, 240.0);

/// What a height is measured to on the item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Datum {
    /// Its middle (`CENTERLINE`, `TO C.L.`, a plain `48" AFF`).
    #[default]
    Centre,
    /// Its top (`AFF TO TOP`, `TO TOP OF SEAT`, `TO SINK RIM`).
    Top,
    /// Its bottom (`AFF TO BOTTOM`, `TO B.O. …`).
    Bottom,
}

impl Datum {
    /// What `text` (upper case or not) says a height is measured to.
    pub fn of(text: &str) -> Datum {
        let u = norm(text).to_ascii_uppercase();
        let has = |w: &str| u.contains(w);
        if has("TO BOTTOM") || has("TO BOT.") || has("TO BOT ") || has("B.O.") || has("BOTTOM OF") || has("TO BASE") {
            Datum::Bottom
        } else if has("TO TOP") || has("TOP OF") || has("T.O.") || has(" RIM") || has("(RIM") {
            Datum::Top
        } else {
            Datum::Centre
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Datum::Centre => "centre",
            Datum::Top => "top",
            Datum::Bottom => "bottom",
        }
    }
    pub fn parse(s: &str) -> Datum {
        match s.trim().to_ascii_lowercase().as_str() {
            "top" => Datum::Top,
            "bottom" => Datum::Bottom,
            _ => Datum::Centre,
        }
    }
    /// The words a property's note uses: `to its top`.
    pub fn words(self) -> &'static str {
        match self {
            Datum::Centre => "to its middle",
            Datum::Top => "to its top",
            Datum::Bottom => "to its bottom",
        }
    }
}

/// Typographic quotes as the plain ones heights are written with (`18”` → `18"`).
pub fn norm(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{201C}' | '\u{201D}' | '\u{2033}' | '\u{201E}' => '"',
            '\u{2018}' | '\u{2019}' | '\u{2032}' => '\'',
            '\u{2013}' | '\u{2014}' => '-',
            _ => c,
        })
        .collect()
}

/// A height written in a text: inches, and whether `MIN` or `MAX` follows it, and whether `TO`
/// joins it to the next one (a range).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dim {
    pub inches: f64,
    pub min: bool,
    pub max: bool,
    /// `20" TO 22"`: this one is the range's start.
    pub to_next: bool,
}

/// A number at `b[i..]` (digits, maybe a decimal part): its value and the end.
fn number(b: &[u8], mut i: usize) -> Option<(f64, usize)> {
    let start = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    let t = std::str::from_utf8(b.get(start..i)?).ok()?;
    if t.is_empty() || t.len() > 12 {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| (v, i))
}

/// A fraction ` 3/4` at `b[i..]` (after a space): its value and the end.
fn fraction(b: &[u8], i: usize) -> Option<(f64, usize)> {
    let mut j = i;
    while b.get(j) == Some(&b' ') {
        j += 1;
    }
    if j == i {
        return None;
    }
    let (n, k) = number(b, j)?;
    if b.get(k) != Some(&b'/') {
        return None;
    }
    let (d, end) = number(b, k + 1)?;
    (d > 0.0 && n < d).then_some((n / d, end))
}

fn skip_spaces(b: &[u8], mut i: usize) -> usize {
    while b.get(i) == Some(&b' ') {
        i += 1;
    }
    i
}

/// The height a text gives as written, when it measures it to the item's top or bottom
/// (`TOGGLE SWITCH 4'-0" AFF TO TOP`): inches and the datum. None when it gives no height or
/// several (a range, a standard and an ADA one), or measures to the item's middle. A record that
/// cites such words is read by them, never by a number turned to the item's middle elsewhere.
pub fn as_written(text: &str) -> Option<(f64, Datum)> {
    let datum = Datum::of(text);
    if datum == Datum::Centre {
        return None;
    }
    match dims(text).as_slice() {
        [one] if !one.to_next && (RANGE.0..=RANGE.1).contains(&one.inches) && one.inches > 0.0 => Some((one.inches, datum)),
        _ => None,
    }
}

/// The heights written in `text` (`18"`, `1'-8"`, `4' - 2"`, `41 1/2"`, `52 INCHES`), in order.
pub fn dims(text: &str) -> Vec<Dim> {
    let u = norm(text).to_ascii_uppercase();
    let b = u.as_bytes();
    let mut out: Vec<Dim> = Vec::new();
    let mut i = 0;
    while i < b.len() && out.len() < 64 {
        let starts = b.get(i).is_some_and(u8::is_ascii_digit)
            && (i == 0 || !b.get(i - 1).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'.' || *c == b'/'));
        if !starts {
            i += 1;
            continue;
        }
        let Some((n, j)) = number(b, i) else {
            i += 1;
            continue;
        };
        let mut k = skip_spaces(b, j);
        let inches = if b.get(k) == Some(&b'\'') {
            // Feet, maybe with inches: 4'-0", 4' - 6 1/2".
            k = skip_spaces(b, k + 1);
            if b.get(k) == Some(&b'-') {
                k = skip_spaces(b, k + 1);
            }
            match number(b, k) {
                Some((m, e)) => {
                    let (f, e2) = fraction(b, e).unwrap_or((0.0, e));
                    let e3 = skip_spaces(b, e2);
                    if b.get(e3) == Some(&b'"') {
                        k = e3 + 1;
                        Some(n * 12.0 + m + f)
                    } else {
                        Some(n * 12.0)
                    }
                }
                None => Some(n * 12.0),
            }
        } else {
            let (f, e) = fraction(b, j).unwrap_or((0.0, j));
            let e = skip_spaces(b, e);
            if b.get(e) == Some(&b'"') {
                k = e + 1;
                Some(n + f)
            } else if u.get(e..).is_some_and(|r| r.starts_with("INCHES") || r.starts_with("IN.") || r.starts_with("IN ")) {
                k = e + 2;
                Some(n + f)
            } else {
                None
            }
        };
        let Some(inches) = inches.filter(|v| v.is_finite() && (RANGE.0..=RANGE.1).contains(v)) else {
            i = j.max(i + 1);
            continue;
        };
        // What follows it: MIN / MAX, then maybe TO and the range's end.
        let rest = u.get(k..).unwrap_or("");
        let after: String = rest.trim_start_matches(['.', ',', ' ']).chars().take(12).collect();
        let min = after.starts_with("MIN");
        let max = after.starts_with("MAX");
        let tail = if min || max { after.get(3..).unwrap_or("").trim_start_matches(['.', ',', ' ']).to_string() } else { after.clone() };
        let to_next = tail.starts_with("TO ") && tail.get(3..).is_some_and(|r| r.trim_start().starts_with(|c: char| c.is_ascii_digit()));
        out.push(Dim { inches, min, max, to_next });
        i = k.max(i + 1);
    }
    out
}

/// The height a run of written heights gives: a maximum's (`36" MAX`: what the item is built
/// to), else a range's middle (`20" TO 22"`), else the first.
pub fn pick(ds: &[Dim]) -> Option<f64> {
    if let Some(d) = ds.iter().find(|d| d.max) {
        return Some(d.inches);
    }
    if let Some(w) = ds.windows(2).find(|w| w.first().is_some_and(|a| a.to_next)) {
        let (a, b) = (w.first()?, w.get(1)?);
        return Some((a.inches + b.inches) / 2.0);
    }
    ds.first().map(|d| d.inches)
}

/// The `STANDARD =` and `ADA =` heights of a note's text, and whether it puts the item at the
/// ceiling (`STANDARD = CEILING HEIGHT`). An `ADA` with other words before its `=` (`ADA TRIP
/// LEVER =`) is another item's; `(TO TOP OF SEAT)` or a reach (`ADA SIDE REACH =`) is its own.
fn standard_and_ada(text: &str) -> (Option<f64>, Option<f64>, bool) {
    let (mut standard, mut accessible, mut ceiling) = (None, None, false);
    for (ada, v) in own_values(text) {
        if v.starts_with("CEILING") {
            ceiling = true;
            continue;
        }
        let h = pick(&dims(&v));
        match (ada, h) {
            (false, Some(h)) if standard.is_none() => standard = Some(h),
            (true, Some(h)) if accessible.is_none() => accessible = Some(h),
            _ => {}
        }
    }
    (standard, accessible, ceiling)
}

/// The most a note lets an accessible room's item be (`ADA = 48" MAX.`, `ADA FORWARD REACH = 48"
/// MAX. ADA SIDE REACH = 46" MAX.`: the least of its maximums), inches; none when its accessible
/// heights give no maximum (`ADA = 15" MIN.`, `ADA = 17" TO 19"`).
pub fn ada_max(text: &str) -> Option<f64> {
    own_values(text)
        .into_iter()
        .filter(|(ada, _)| *ada)
        .flat_map(|(_, v)| dims(&v))
        .filter(|d| d.max && d.inches > 0.0)
        .map(|d| d.inches)
        .min_by(f64::total_cmp)
}

/// Whether a note gives heights the way an accessibility list writes them: a `STANDARD` or `ADA`
/// word and an `=` (whose own heights [`standard_and_ada`] then reads).
fn writes_heights(up: &str) -> bool {
    let word = |w: &str| up.split(|c: char| !c.is_ascii_alphanumeric()).any(|x| x == w);
    up.contains('=') && (word("STANDARD") || word("ADA"))
}

/// The values after each `STANDARD … =` and `ADA … =` of a note that are its item's own (upper
/// case, trimmed): whether each is the accessible one.
fn own_values(text: &str) -> Vec<(bool, String)> {
    let u = norm(text).to_ascii_uppercase();
    let mut at: Vec<(usize, bool)> = Vec::new();
    for (word, ada) in [("STANDARD", false), ("ADA", true)] {
        let mut from = 0;
        while let Some(p) = u.get(from..).and_then(|r| r.find(word)).map(|p| p + from) {
            let before_ok = p == 0 || !u.as_bytes().get(p - 1).is_some_and(u8::is_ascii_alphanumeric);
            let after_ok = !u.as_bytes().get(p + word.len()).is_some_and(u8::is_ascii_alphanumeric);
            if before_ok && after_ok {
                at.push((p, ada));
            }
            from = p + word.len();
            if at.len() > 32 {
                break;
            }
        }
    }
    at.sort_by_key(|(p, _)| *p);
    let mut out = Vec::new();
    for (i, (p, ada)) in at.iter().enumerate() {
        let end = at.get(i + 1).map_or(u.len(), |(q, _)| *q);
        let Some(seg) = u.get(*p..end) else { continue };
        let Some((head, value)) = seg.split_once('=') else { continue };
        let head = head.get(if *ada { 3 } else { 8 }..).unwrap_or("").trim();
        let own = head.is_empty() || (head.starts_with('(') && head.ends_with(')')) || head.contains("REACH");
        if own {
            out.push((*ada, value.trim().to_string()));
        }
    }
    out
}

/// Whether a note's subject says it lists its items' heights by name (rules
/// `devices.mount_item_lists`: `DOOR HARDWARE`).
fn lists_items_by_name(subject: &str) -> bool {
    names_words(subject, cadaddy_mepfix::wordrules::words("devices.mount_item_lists"))
}

/// Words that only say an item's size, not where it goes (`KICKPLATES: WIDTH = …, HEIGHT = 16"`;
/// rules `devices.mount_item_size_words`).
fn is_size_word(word: &str) -> bool {
    cadaddy_mepfix::wordrules::words("devices.mount_item_size_words").contains(&word)
}

/// The items a note lists by name, each written `NAME = value` (`PUSH PLATES = 42"`, `PANIC EXIT =
/// 42" CENTERLINE OF BAR`), upper case: (name, value). A sub-heading (`THRESHOLDS:`) names the
/// items after it that have no name of their own (`STANDARD = 1/2" MAX.`); the list's own heading
/// (`STANDARD MOUNTING HEIGHTS:`) is none. A size (`WIDTH =`, `HEIGHT =`) is no mounting height,
/// and an accessible range (`ADA HARDWARE = 34" MIN. TO 48" MAX.`) is a check, not a value: both
/// left out. Capped; never panics.
fn named_items(body: &str) -> Vec<(String, String)> {
    let u = norm(body).to_ascii_uppercase();
    // Its clauses, each with the mark that ended it.
    let mut clauses: Vec<(String, char)> = Vec::new();
    let mut cur = String::new();
    let mut chars = u.chars().peekable();
    let (mut p1, mut p2) = (' ', ' ');
    while let Some(c) = chars.next() {
        // A full stop ends a clause, not an abbreviation's (`B.O.`, `C.L.`).
        let sentence_end = c == '.' && chars.peek().is_none_or(|n| n.is_whitespace()) && (!p1.is_ascii_alphabetic() || p2.is_ascii_alphanumeric());
        (p2, p1) = (p1, c);
        if matches!(c, ',' | ';' | ':') || sentence_end {
            clauses.push((std::mem::take(&mut cur), c));
            if clauses.len() >= 200 {
                break;
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.trim().is_empty() && clauses.len() < 200 {
        clauses.push((cur, '.'));
    }
    let words_of = |t: &str| -> Vec<String> {
        t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '/' || c == '&'))
            .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()))
            .map(str::to_string)
            .collect()
    };
    let mut out: Vec<(String, String)> = Vec::new();
    let mut group = String::new();
    // A value runs on past a full stop or a comma until the next clause that names an item.
    let mut open: Option<usize> = None;
    for (text, end) in &clauses {
        if let Some((name, value)) = text.split_once('=') {
            open = None;
            let name = words_of(name).join(" ");
            let first = name.split(' ').next().unwrap_or_default();
            let last = name.rsplit(' ').next().unwrap_or_default();
            if first == "ADA" || is_size_word(last) {
                continue;
            }
            let name = if name.is_empty() || name == "STANDARD" {
                if group.is_empty() {
                    continue;
                }
                group.clone()
            } else if group.is_empty() {
                name
            } else {
                format!("{group} {name}")
            };
            if out.len() < 64 {
                out.push((name, value.trim().to_string()));
                open = Some(out.len() - 1);
            }
        } else if *end == ':' {
            open = None;
            let w = words_of(text).join(" ");
            // The list's own heading (`STANDARD MOUNTING HEIGHTS`) starts no group.
            group = if w.contains("HEIGHT") || w.contains("MOUNTING") { String::new() } else { w };
        } else if let Some(i) = open
            && let Some((_, v)) = out.get_mut(i)
            && v.len() < 200
        {
            // `42"` then `CENTERLINE OF BAR`: the same value's words.
            v.push_str(", ");
            v.push_str(text.trim());
        }
    }
    out
}

/// Whether `text` names any of `words` (whole words, singular: `KNOBS/ LEVERS` names `LEVER`).
pub fn names_words(text: &str, words: &[impl AsRef<str>]) -> bool {
    let w = word_line(text);
    words.iter().take(64).any(|x| {
        let x = word_line(x.as_ref());
        let x = x.trim_matches('_');
        !x.is_empty() && w.contains(&format!("_{x}_"))
    })
}

/// A numbered note's start: `9.WIRING …`, `3. WATER CLOSETS …` (not `1.6 GPF`).
fn numbered(t: &str) -> bool {
    let t = t.trim_start();
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    (1..=2).contains(&digits)
        && t.get(digits..).is_some_and(|r| r.starts_with('.') && !r.get(1..).is_some_and(|x| x.starts_with(|c: char| c.is_ascii_digit())))
}

/// The text after a note's number (all of it when it has none).
fn after_number(t: &str) -> &str {
    let t = t.trim_start();
    if !numbered(t) {
        return t.trim();
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    t.get(digits + 1..).unwrap_or("").trim()
}

/// A heading over a list of heights with no number of its own (`DEVICE MOUNTING HEIGHTS`,
/// `MOUNTING HEIGHTS:`).
fn heights_heading(t: &str) -> bool {
    let u = t.trim().to_ascii_uppercase();
    u.len() <= 60 && (u.contains("MOUNTING HEIGHT") || u.contains("MOUNTED HEIGHT")) && dims(&u).is_empty()
}

/// The words of a one-text row before its height (`RECEPTACLES ..... 18" AFF` → `RECEPTACLES`),
/// leaders and punctuation dropped.
fn subject_before_height(t: &str) -> String {
    let cut = t.char_indices().find(|(i, c)| c.is_ascii_digit() && !dims(t.get(*i..).unwrap_or("")).is_empty()).map_or(t.len(), |(i, _)| i);
    let head = t.get(..cut).unwrap_or("");
    let words: Vec<&str> =
        head.split(|c: char| !(c.is_ascii_alphanumeric() || c == '/' || c == '&')).filter(|w| w.chars().any(|c| c.is_ascii_alphabetic())).collect();
    words.join(" ")
}

fn bullet(t: &str) -> bool {
    matches!(t.trim(), "•" | "·" | "-" | "*" | "\u{25AA}" | "\u{25CF}" | "o")
}

/// One list entry read: what it is for, its heights, its datum, the words and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub subject: String,
    pub inches: Option<f64>,
    pub ada_inches: Option<f64>,
    pub datum: Datum,
    pub ceiling: bool,
    pub text: String,
    pub at: Vec2,
}

impl Listed {
    pub fn to_note(&self, sheet: &str) -> MountNote {
        MountNote {
            sheet: sheet.to_string(),
            subject: self.subject.clone(),
            inches: self.inches,
            ada_inches: self.ada_inches,
            datum: self.datum.name().to_string(),
            ceiling: self.ceiling,
            text: self.text.chars().take(240).collect(),
        }
    }
}

/// The subject of a numbered note's heading: before its datum's brackets or its colon.
fn subject_of(head: &str) -> String {
    let end = head.find(['(', ':', '=']).unwrap_or(head.len());
    head.get(..end).unwrap_or(head).trim().trim_end_matches(['-', ',', ' ']).trim().to_string()
}

/// The mounting-height lists in a sheet's texts.
pub fn read_lists(texts: &[TextItem]) -> Vec<Listed> {
    let mut used = vec![false; texts.len()];
    read_lists_marking(texts, &mut used)
}

/// [`read_lists`], marking in `used` the texts its entries were read from (they are no plan
/// notes of their own).
pub fn read_lists_marking(texts: &[TextItem], used: &mut [bool]) -> Vec<Listed> {
    // By x, for each note's column.
    let mut by_x: Vec<usize> = (0..texts.len()).collect();
    by_x.sort_by(|a, b| {
        let (ta, tb) = (texts.get(*a).map_or(0.0, |t| t.at.x), texts.get(*b).map_or(0.0, |t| t.at.x));
        ta.total_cmp(&tb)
    });
    let xs: Vec<f64> = by_x.iter().map(|i| texts.get(*i).map_or(0.0, |t| t.at.x)).collect();
    let in_x = |lo: f64, hi: f64| -> &[usize] {
        let a = xs.partition_point(|x| *x < lo);
        let b = xs.partition_point(|x| *x <= hi);
        by_x.get(a..b.max(a)).unwrap_or(&[])
    };
    let starts: Vec<usize> = texts
        .iter()
        .enumerate()
        .filter(|(_, t)| (numbered(&t.value) || heights_heading(&t.value)) && t.height.is_finite() && t.height > 0.0 && t.at.is_finite())
        .map(|(i, _)| i)
        .take(MAX_ITEMS)
        .collect();
    let mut out: Vec<Listed> = Vec::new();
    for &si in &starts {
        if out.len() >= MAX_ENTRIES {
            break;
        }
        let Some(s) = texts.get(si) else { continue };
        let h = s.height;
        let (lo, hi) = (s.at.x - 0.5 * h, s.at.x + NOTE_WIDTH * h);
        let column = in_x(lo, hi);
        // The next numbered note of the column below this one ends it.
        let stop = column
            .iter()
            .filter_map(|i| texts.get(*i))
            .filter(|t| (numbered(&t.value) || heights_heading(&t.value)) && (t.at.x - s.at.x).abs() <= h && t.at.y < s.at.y - 0.3 * h)
            .map(|t| t.at.y)
            .fold(f64::NEG_INFINITY, f64::max);
        let mut lines: Vec<(usize, &TextItem)> = column
            .iter()
            .filter_map(|i| texts.get(*i).map(|t| (*i, t)))
            .filter(|(_, t)| t.at.y <= s.at.y + 0.3 * h && t.at.y > stop + 0.3 * h && t.at.y >= s.at.y - (MAX_LINES as f64) * LINE_GAP * h)
            .filter(|(_, t)| (t.height - h).abs() <= 0.5 * h)
            .collect();
        lines.sort_by(|(_, a), (_, b)| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
        // Rows, top down, until a gap.
        let mut rows: Vec<Vec<&TextItem>> = Vec::new();
        let mut taken: Vec<usize> = Vec::new();
        let mut last_y = s.at.y;
        for (i, t) in lines {
            if last_y - t.at.y > LINE_GAP * h {
                break;
            }
            match rows.last_mut() {
                Some(row) if row.first().is_some_and(|f| (f.at.y - t.at.y).abs() <= 0.5 * h) => row.push(t),
                _ => {
                    if rows.len() >= MAX_LINES {
                        break;
                    }
                    rows.push(vec![t]);
                }
            }
            taken.push(i);
            last_y = t.at.y;
        }
        let before = out.len();
        for row in &mut rows {
            row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        }
        let Some(first) = rows.first() else { continue };
        // A note listing its items by name (`DOOR HARDWARE (TO CENTER OF HARDWARE): … KNOBS/LEVERS
        // = 40", PANIC EXIT = 42" …`): each item its own entry, under the note's subject.
        // Its lines: a line that ends at a value (`… = 40" AFF.`) and a next one that starts an
        // item (`DEADBOLT = 46"`) are two clauses, a name wrapped onto the next line one.
        let mut all = String::new();
        for r in &rows {
            let line = r.iter().map(|t| norm(&t.value)).collect::<Vec<_>>().join(" ");
            let starts_item = line.split_once('=').is_some_and(|(a, _)| a.chars().any(|c| c.is_ascii_alphabetic()));
            let ended = (all.trim_end().ends_with(['"', '\'', '.']) && all.contains('=')) || (!all.contains('=') && heights_heading(&all));
            if !all.is_empty() {
                all.push_str(if starts_item && ended { "; " } else { " " });
            }
            all.push_str(&line);
        }
        let all_body = after_number(&all).to_string();
        let note_subject = subject_of(all_body.split(';').next().unwrap_or_default());
        if lists_items_by_name(&note_subject) {
            let head_part = all_body.split([':', ';']).next().unwrap_or_default().trim().to_string();
            // Its items: after the subject's heading (`DOOR HARDWARE (TO C.L.):`).
            let rest = all_body.split_once(':').filter(|(a, _)| !a.contains('=')).map_or(all_body.as_str(), |(_, b)| b);
            for (name, value) in named_items(rest) {
                if out.len() >= MAX_ENTRIES {
                    break;
                }
                let Some(inches) = pick(&dims(&value)) else { continue };
                let own = Datum::of(&value);
                let datum = if own == Datum::Centre { Datum::of(&head_part) } else { own };
                out.push(Listed {
                    subject: format!("{note_subject}: {name}"),
                    inches: Some(inches),
                    ada_inches: None,
                    datum,
                    ceiling: false,
                    text: format!("{head_part}: {name} = {value}").chars().take(240).collect(),
                    at: s.at,
                });
            }
            if out.len() > before {
                for i in &taken {
                    if let Some(u) = used.get_mut(*i) {
                        *u = true;
                    }
                }
                continue;
            }
        }
        let head: String = first.iter().map(|t| norm(&t.value)).collect::<Vec<_>>().join(" ");
        let head_up = head.to_ascii_uppercase();
        // A list under a heading that says it lists heights: each row an item.
        if head_up.contains("HEIGHT") && rows.len() > 1 {
            for row in rows.iter().skip(1) {
                let (vals, words): (Vec<&&TextItem>, Vec<&&TextItem>) =
                    row.iter().filter(|t| !bullet(&t.value)).partition(|t| !dims(&t.value).is_empty());
                // A row written in one text (`RECEPTACLES ..... 18" AFF`): its words before the
                // height are what it is for.
                let lead: Vec<String> = vals.iter().map(|t| subject_before_height(&norm(&t.value))).filter(|w| !w.is_empty()).collect();
                let subject = words.iter().map(|t| norm(&t.value)).chain(lead).collect::<Vec<_>>().join(" ").trim().to_string();
                let value = vals.iter().map(|t| norm(&t.value)).collect::<Vec<_>>().join(" ");
                let Some(inches) = pick(&dims(&value)) else { continue };
                if subject.is_empty() || numbered(&subject) {
                    continue;
                }
                let at = row.first().map_or(s.at, |t| t.at);
                let said = row.iter().filter(|t| !bullet(&t.value)).map(|t| norm(&t.value)).collect::<Vec<_>>().join(" ");
                out.push(Listed {
                    text: format!("{}: {said}", subject_of(after_number(&head))),
                    subject,
                    inches: Some(inches),
                    ada_inches: None,
                    datum: Datum::of(&value),
                    ceiling: false,
                    at,
                });
            }
            if out.len() > before {
                for i in &taken {
                    if let Some(u) = used.get_mut(*i) {
                        *u = true;
                    }
                }
            }
            continue;
        }
        // A note written `SUBJECT (TO …): STANDARD = …. ADA = ….`
        let joined: String = rows.iter().map(|r| r.iter().map(|t| norm(&t.value)).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" ");
        let body = after_number(&joined).to_string();
        let up = body.to_ascii_uppercase();
        if !writes_heights(&up) {
            continue;
        }
        let subject = subject_of(&body);
        if subject.is_empty() || subject.len() > 80 {
            continue;
        }
        let (inches, ada_inches, ceiling) = standard_and_ada(&body);
        if inches.is_none() && ada_inches.is_none() && !ceiling {
            continue;
        }
        // Its datum: the heading's brackets (`(TO TOP OF SEAT)`), else the value's (`(TO TOP)`).
        let head_part = body.split_once(':').map_or(body.as_str(), |(a, _)| a);
        let datum = if head_part.contains('(') { Datum::of(head_part) } else { Datum::of(&body) };
        out.push(Listed { subject, inches, ada_inches, datum, ceiling, text: body.chars().take(240).collect(), at: s.at });
        for i in &taken {
            if let Some(u) = used.get_mut(*i) {
                *u = true;
            }
        }
    }
    out
}

// ---------------------------------------------------------------- what an entry is for

/// Words of `text` as `_A_B_` (upper case, singular).
fn word_line(text: &str) -> String {
    let up = norm(text).to_ascii_uppercase();
    let ws: Vec<String> = up
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            if w.len() > 4 && (w.ends_with("CHES") || w.ends_with("SHES") || w.ends_with("XES")) {
                w.get(..w.len() - 2).unwrap_or(w).to_string()
            } else if w.len() > 3 && w.ends_with("IES") {
                format!("{}Y", w.get(..w.len() - 3).unwrap_or(w))
            } else if w.len() > 3 && w.ends_with('S') && !w.ends_with("SS") {
                w.get(..w.len() - 1).unwrap_or(w).to_string()
            } else {
                w.to_string()
            }
        })
        .collect();
    format!("_{}_", ws.join("_"))
}

/// The topics `text` names.
pub fn topics(text: &str) -> BTreeSet<&'static str> {
    let w = word_line(text);
    cadaddy_mepfix::wordrules::groups("devices.mount_topics")
        .iter()
        .filter(|(_, ws)| ws.iter().any(|x| w.contains(&format!("_{}_", word_line(x).trim_matches('_')))))
        .map(|(t, _)| *t)
        .collect()
}

/// Is a list entry about `subject` for an item of `kind` (the model's kind words), type `name`
/// and mark `mark`? Their topics meet; a fire alarm detector, an exit sign or a horn is not a
/// plain light or device.
pub fn names_item(subject: &str, kind: &str, name: Option<&str>, mark: Option<&str>) -> bool {
    let want = topics(subject);
    if want.is_empty() {
        return false;
    }
    let own = format!("{} {}", kind.replace('_', " "), name.unwrap_or_default());
    let mut have = topics(&own);
    // A door hardware list's item (`DOOR HARDWARE: PANIC EXIT`) is no exit sign or pull station.
    if want.contains("door_hardware") && !have.contains("door_hardware") {
        return false;
    }
    // Its mark says what it is only when its kind says little (`CR` a card reader among the low
    // voltage outlets; a receptacle marked `TV` stays a receptacle).
    let generic = matches!(kind, "device" | "low_voltage_outlet" | "fixture" | "plumbing_fixture" | "equipment_connection");
    if let Some(m) = mark.filter(|_| generic || have.is_empty()) {
        have.extend(topics(m));
    }
    // A data outlet is no receptacle, though it is an outlet.
    if have.contains("data") && !word_line(&own).contains("_RECEPTACLE_") {
        have.remove("receptacle");
    }
    // A pull box (a raceway's box) is no fire alarm pull station, though it says pull.
    if word_line(&own).contains("_BOX_") {
        have.remove("pull_station");
    }
    !want.is_disjoint(&have)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(value: &str, x: f64, y: f64, h: f64) -> TextItem {
        TextItem { value: value.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 }
    }

    /// Q6913: a note listing door hardware heights by name, wrapped over lines, gives each item
    /// its own entry (a size or an accessible range none); a list under a heading, one item a
    /// line, the same; a grab bar note naming fixtures (`WATER CLOSETS = 33" MIN. …`) is no list
    /// of items by name and gives none.
    #[test]
    fn a_note_listing_door_hardware_by_name_gives_each_item() {
        let lines = [
            "6. DOOR HARDWARE (TO C.L. OF",
            "HARDWARE): TYPICAL MOUNTING",
            "HEIGHTS: PUSH PLATES = 44\", DOOR PULLS",
            "= 43\", KNOBS/ LEVERS = 41\", PANIC EXIT = 39\"",
            "CENTERLINE OF BAR, KICK PLATES: WIDTH =",
            "LEAF LESS 2\", HEIGHT = 10\" FROM B.O. DOOR.",
            "ADA HARDWARE = 34\" MIN. TO 48\" MAX.",
            "7. MIRRORS (TO B.O. GLASS): STANDARD = 40\" MAX.",
        ];
        let texts: Vec<TextItem> = lines.iter().enumerate().map(|(i, l)| t(l, 0.0, -(i as f64) * 1.5, 1.0)).collect();
        let l = read_lists(&texts);
        let got: Vec<(String, Option<f64>, Datum)> = l.iter().map(|x| (x.subject.clone(), x.inches, x.datum)).collect();
        assert_eq!(
            got,
            vec![
                ("DOOR HARDWARE: PUSH PLATES".to_string(), Some(44.0), Datum::Centre),
                ("DOOR HARDWARE: DOOR PULLS".to_string(), Some(43.0), Datum::Centre),
                ("DOOR HARDWARE: KNOBS/ LEVERS".to_string(), Some(41.0), Datum::Centre),
                ("DOOR HARDWARE: PANIC EXIT".to_string(), Some(39.0), Datum::Centre),
                ("MIRRORS".to_string(), Some(40.0), Datum::Bottom),
            ],
            "{l:?}"
        );
        assert!(l.iter().any(|x| x.text.contains("PANIC EXIT = 39\"") && x.text.contains("CENTERLINE OF BAR")), "{l:?}");

        // A heading, one item a line, no commas; its datum on the line.
        let rows = ["FINISH HARDWARE MOUNTING HEIGHTS", "LEVER SETS = 40\" AFF TO C.L.", "EXIT BAR = 42\" AFF.", "DEADBOLT = 46\" AFF TO TOP"];
        let texts: Vec<TextItem> = rows.iter().enumerate().map(|(i, l)| t(l, 0.0, -(i as f64) * 1.5, 1.0)).collect();
        let l = read_lists(&texts);
        let got: Vec<(String, Option<f64>, Datum)> = l.iter().map(|x| (x.subject.clone(), x.inches, x.datum)).collect();
        assert_eq!(
            got,
            vec![
                ("FINISH HARDWARE MOUNTING HEIGHTS: LEVER SETS".to_string(), Some(40.0), Datum::Centre),
                ("FINISH HARDWARE MOUNTING HEIGHTS: EXIT BAR".to_string(), Some(42.0), Datum::Centre),
                ("FINISH HARDWARE MOUNTING HEIGHTS: DEADBOLT".to_string(), Some(46.0), Datum::Top),
            ],
            "{l:?}"
        );

        // A grab bar note naming fixtures: not a door hardware list, so no fixture entries.
        let rows = ["11. GRAB BARS - ADA (TO TOP OF BAR): WATER", "CLOSETS = 33\" MIN. TO 36\" MAX. SHOWERS =", "33\" MIN. TO 36\" MAX."];
        let texts: Vec<TextItem> = rows.iter().enumerate().map(|(i, l)| t(l, 0.0, -(i as f64) * 1.5, 1.0)).collect();
        assert!(read_lists(&texts).iter().all(|x| !x.subject.contains("CLOSET") && !x.subject.contains("SHOWER")), "{:?}", read_lists(&texts));
    }

    /// A door hardware list's item is no exit sign, pull station or lever-flushed fixture.
    #[test]
    fn a_door_hardware_entry_names_no_device() {
        assert!(!names_item("DOOR HARDWARE: PANIC EXIT", "exit_sign", Some("EXIT SIGN"), None));
        assert!(!names_item("DOOR HARDWARE: PULL HANDLES", "pull_station", Some("MANUAL PULL STATION"), None));
        assert!(names_item("FIRE ALARM PULL STATIONS", "pull_station", Some("MANUAL PULL STATION"), None));
        assert!(names_words("KNOBS/ LEVERS", &["LEVER"]));
        assert!(!names_words("CLEVER LEVERAGE", &["LEVER"]));
    }

    #[test]
    fn heights_as_lists_write_them() {
        let d = dims("STANDARD = 15\u{201D} TO 16\". ADA (TO TOP OF SEAT) = 17\" TO 19\u{201D}.");
        assert_eq!(d.iter().map(|d| d.inches).collect::<Vec<_>>(), vec![15.0, 16.0, 17.0, 19.0]);
        assert!(d.first().is_some_and(|d| d.to_next));
        assert_eq!(pick(&dims("20\" TO 22\"")), Some(21.0));
        assert_eq!(pick(&dims("36\u{201D} MIN., 42\" MAX.")), Some(42.0));
        assert_eq!(pick(&dims("1'-4\" CENTERLINE")), Some(16.0));
        assert_eq!(pick(&dims("4' - 2\" AFF TO TOP")), Some(50.0));
        assert_eq!(pick(&dims("41 1/2\" AFF")), Some(41.5));
        assert_eq!(pick(&dims("SET AT 52 INCHES")), Some(52.0));
        assert_eq!(pick(&dims("1.6 GPF TOILET")), None, "a flow is no height");
        assert_eq!(pick(&dims("4\" SQUARE BOX")), Some(4.0), "a size reads as one; the lists' subjects keep sizes out");
        assert_eq!(Datum::of("3'-10\" AFF TO TOP"), Datum::Top);
        assert_eq!(Datum::of("8'-0\" AFF TO BOTTOM"), Datum::Bottom);
        assert_eq!(Datum::of("1'-4\" CENTERLINE"), Datum::Centre);
        assert_eq!(Datum::of("LAVATORIES (TO RIM)"), Datum::Top);
        assert_eq!(Datum::of("(TO C.L. OF OUTLET)"), Datum::Centre);
    }

    #[test]
    fn standard_and_accessible_heights() {
        assert_eq!(
            standard_and_ada(
                "WATER CLOSETS (TO TOP OF SEAT): STANDARD = 15\" TO 16\". ADA (TO TOP OF SEAT) = 17\" TO 19\". ADA TRIP LEVER = 44\" MAX."
            ),
            (Some(15.5), Some(18.0), false)
        );
        assert_eq!(
            standard_and_ada("LAVATORIES (TO RIM): STANDARD = 35\" MAX. ADA = 34\" MAX. (27\" MIN. KNEE CLEARANCE)"),
            (Some(35.0), Some(34.0), false)
        );
        assert_eq!(standard_and_ada("COUNTERS (TO TOP): ADA = 28\" MIN. TO 34\" MAX."), (None, Some(34.0), false));
        assert_eq!(standard_and_ada("DETECTORS: STANDARD = CEILING HEIGHT"), (None, None, true));
        assert_eq!(standard_and_ada("SWITCHES AND CARD READERS (TO C.L.): KEEP 4\" FROM THE DOOR FRAME. ADA = 48\" MAX."), (None, Some(48.0), false));
        assert_eq!(standard_and_ada("MIRRORS (TO B.O. GLASS): STANDARD = VARIES. ADA = 40\" MAX."), (None, Some(40.0), false));
        // Q6555: a note giving only accessible reaches is the item's own accessible height.
        let reach = "CONTROLS (TO TOP): ADA FORWARD REACH = 46\u{201D} MAX. ADA SIDE REACH = 44\" MAX.";
        assert_eq!(standard_and_ada(reach), (None, Some(46.0), false));
        assert_eq!(ada_max(reach), Some(44.0), "the least of its maximums");
        assert_eq!(ada_max("OUTLETS (TO C.L.): STANDARD = 18\". ADA = 15\" MIN."), None, "a minimum is no maximum");
        assert_eq!(ada_max("SEATS: STANDARD = 15\" MAX. ADA = 17\" TO 19\"."), None, "nor is a standard room's maximum");
        assert_eq!(ada_max("HOOKS: STANDARD = 68\". ADA = 48\" MAX."), Some(48.0));
    }

    #[test]
    fn an_accessible_reach_note_wrapped_inside_its_brackets_is_read() {
        // Q6555: the subject's brackets run onto the next line and only reaches are given.
        let h = 1.0;
        let texts = vec![
            t("12. THERMOSTATS AND CONTROLS (TO", 0.0, 10.0, h),
            t("TOP): ADA FORWARD REACH = 46\" MAX. ADA", 2.6, 8.4, h),
            t("SIDE REACH = 46\" MAX.", 2.6, 6.8, h),
            t("13. SHELVES: ADA = 44\" MAX.", 0.0, 5.2, h),
            // A keyed note with an `=` and no standard or accessible height: no list.
            t("14. PANEL TAG = ROOM NUMBER.", 0.0, 3.6, h),
        ];
        let l = read_lists(&texts);
        let tstat = l.iter().find(|x| x.subject == "THERMOSTATS AND CONTROLS").expect("the reach note");
        assert_eq!((tstat.inches, tstat.ada_inches, tstat.datum), (None, Some(46.0), Datum::Top), "{l:?}");
        assert_eq!(ada_max(&tstat.text), Some(46.0));
        assert!(names_item(&tstat.subject, "thermostat", None, Some("T")));
        assert!(l.iter().any(|x| x.subject == "SHELVES"), "{l:?}");
        assert_eq!(l.len(), 2, "{l:?}");
    }

    #[test]
    fn a_general_notes_height_list_and_an_accessibility_list() {
        // A general note listing heights, its values in a column right of the items.
        let h = 1.0;
        let mut texts = vec![
            t("8. OUTLETS SHALL NOT SHARE A STUD CAVITY.", 0.0, 10.0, h),
            t("9.WIRING DEVICE MOUNTED HEIGHTS (UNLESS NOTED):", 0.0, 8.0, h),
            t("\u{2022}", 2.0, 6.5, h),
            t("LIGHT SWITCH", 4.0, 6.5, h),
            t("3'-10\" AFF TO TOP", 23.0, 6.5, h),
            t("\u{2022}", 2.0, 5.0, h),
            t("RECEPTACLES", 4.0, 5.0, h),
            t("1'-4\" CENTERLINE", 23.0, 5.0, h),
            t("10.LABEL EVERY PANEL DIRECTORY.", 0.0, 2.0, h),
            // A keyed note with a height: not a list.
            t("4. 30A RECEPTACLE FOR THE UNIT HEATER. MOUNT 24\" AFF.", 100.0, 10.0, h),
            // An accessibility sheet's list, wrapped.
            t("3. WATER CLOSETS (TO TOP OF SEAT):", 200.0, 10.0, h),
            t("STANDARD = 15\u{201D} TO 16\". ADA (TO TOP OF", 202.6, 8.4, h),
            t("SEAT) = 17\" TO 19\u{201D}. ADA TRIP LEVER =", 202.6, 6.8, h),
            t("44\" MAX.", 202.6, 5.2, h),
            t("4. LAVATORIES (TO RIM):", 200.0, 3.6, h),
            t("STANDARD = 35\" MAX. ADA = 34\" MAX.", 202.6, 2.0, h),
        ];
        // Text far right (a title block) is no part of a note.
        texts.push(t("11500 SOME DRIVE, STE 330", 60.0, 6.5, h));
        let l = read_lists(&texts);
        let by = |s: &str| l.iter().find(|x| x.subject == s).cloned();
        let sw = by("LIGHT SWITCH").expect("switch row");
        assert_eq!((sw.inches, sw.datum), (Some(46.0), Datum::Top));
        let rec = by("RECEPTACLES").expect("receptacle row");
        assert_eq!((rec.inches, rec.datum), (Some(16.0), Datum::Centre));
        let wc = by("WATER CLOSETS").expect("water closets");
        assert_eq!((wc.inches, wc.ada_inches, wc.datum), (Some(15.5), Some(18.0), Datum::Top));
        let lav = by("LAVATORIES").expect("lavatories");
        assert_eq!((lav.inches, lav.ada_inches, lav.datum), (Some(35.0), Some(34.0), Datum::Top));
        assert!(!l.iter().any(|x| x.text.contains("30A")), "a keyed note is no list: {l:?}");
        assert_eq!(l.len(), 4, "{l:?}");
    }

    #[test]
    fn a_heights_list_in_other_layouts() {
        let h = 2.0;
        let texts = vec![
            // An unnumbered heading, each row one text with leaders.
            t("DEVICE MOUNTING HEIGHTS:", 0.0, 20.0, h),
            t("THERMOSTATS ........ 3'-10\" AFF TO TOP", 0.0, 17.0, h),
            t("RECEPTACLES ........ 18\" AFF", 0.0, 14.0, h),
            // The value left of the item.
            t("+52\"", 0.0, 11.0, h),
            t("CHIME", 8.0, 11.0, h),
        ];
        let l = read_lists(&texts);
        let by = |s: &str| l.iter().find(|x| x.subject == s).cloned();
        assert_eq!(by("THERMOSTATS").map(|x| (x.inches, x.datum)), Some((Some(46.0), Datum::Top)), "{l:?}");
        assert_eq!(by("RECEPTACLES").map(|x| x.inches), Some(Some(18.0)), "{l:?}");
        assert_eq!(by("CHIME").map(|x| x.inches), Some(Some(52.0)), "{l:?}");
        assert!(names_item("THERMOSTATS", "thermostat", None, Some("T")));
    }

    #[test]
    fn entries_name_items_by_their_words() {
        assert!(names_item("RECEPTACLES", "receptacle", None, Some("REC")));
        assert!(names_item("LIGHT SWITCH", "switch", Some("switch SD"), Some("SD")));
        assert!(names_item("WATER CLOSETS", "plumbing_fixture", Some("water closet P-1"), Some("P-1")));
        assert!(names_item("LAVATORIES", "plumbing_fixture", Some("lavatory P-2"), Some("P-2")));
        assert!(names_item("COUNTERS", "plumbing_fixture", Some("kitchen sink P-5"), Some("P-5")));
        assert!(!names_item("WATER CLOSETS", "plumbing_fixture", Some("lavatory P-2"), Some("P-2")));
        assert!(!names_item("RECEPTACLES", "low_voltage_outlet", Some("data outlet"), Some("DA")), "a data outlet is no receptacle");
        assert!(names_item("SWITCHES AND CARD READERS", "low_voltage_outlet", None, Some("CR")));
        assert!(names_item("FIRE ALARM PULL STATIONS", "pull_station", None, Some("P")));
        assert!(!names_item("PANELBOARDS", "receptacle", None, Some("REC")));
        assert!(!names_item("FIRE ALARM PULL STATIONS", "pull_box", None, None), "a pull box is no pull station");
        assert!(names_item("FIRE ALARM PULL STATIONS", "pull_station", None, None));
    }
}
