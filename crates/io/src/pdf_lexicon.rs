//! Stroke-OCR readings checked against the words the set prints (Q6905).
//!
//! The OCR's templates are one plot font's; a sheet lettered in another font reads with the same
//! few look-alikes over and over (`PLAW` for `PLAN`, `L/GHT/WG` for `LIGHTING`, `3HEET` for
//! `SHEET`). Before a reader classifies, titles or scales the sheet by its readings, each reading's
//! words are matched against a vocabulary: the words a title block and a view title are lettered
//! in (rule data, `pdf_lexicon.json`), the words the page (or the set, given by the caller)
//! prints as real text, and the marks they print. A word that matches one vocabulary word within
//! the OCR's known confusions (and none other as well) is that word, and the replacement is
//! recorded. A real text is never changed: only the OCR's readings come here.

use std::collections::HashSet;

#[derive(serde::Deserialize, Default)]
struct LexiconData {
    words: Listed,
    confusions: Pairs,
    sequences: Sequences,
    specks: Specks,
}

#[derive(serde::Deserialize, Default)]
struct Sequences {
    pairs: Vec<[String; 2]>,
}

#[derive(serde::Deserialize, Default)]
struct Listed {
    words: Vec<String>,
}

#[derive(serde::Deserialize, Default)]
struct Pairs {
    pairs: Vec<String>,
}

#[derive(serde::Deserialize, Default)]
struct Specks {
    chars: String,
}

fn data() -> &'static LexiconData {
    static DATA: std::sync::OnceLock<LexiconData> = std::sync::OnceLock::new();
    // the shipped data is checked by a test; unreadable data matches nothing (no reading changes)
    DATA.get_or_init(|| serde_json::from_str(include_str!("pdf_lexicon.json")).unwrap_or_default())
}

/// The cost of a letter read as its look-alike, and of any other change (a wrong letter, one
/// missing or one too many): the match takes the fewest real changes first.
const LOOK_ALIKE: u32 = 1;
const CHANGE: u32 = 100;

/// Longest word the lexicon compares (a reading's longer runs are no words of a title).
const MAX_WORD: usize = 24;

/// Most vocabulary words kept: the page's or the set's text gives a few thousand at most.
const MAX_WORDS: usize = 20_000;

/// The vocabulary one page's readings are checked against.
#[derive(Clone, Debug, Default)]
pub struct Lexicon {
    /// Words of three letters or more, upper case, as characters.
    words: Vec<Vec<char>>,
    known: HashSet<String>,
    /// Marks (two or three characters, a letter and a digit: `L6`, `P1`) the set prints.
    marks: Vec<Vec<char>>,
    known_marks: HashSet<String>,
    /// The vocabulary prints sizes as `NxN` (a duct's `18x12`): two numbers read with nothing
    /// between them are such a size whose `x` didn't read.
    sizes: bool,
    confusions: Confusions,
}

/// The OCR's known misreadings ([`LexiconData`]).
#[derive(Clone, Debug, Default)]
struct Confusions {
    /// One letter read as another (both ways).
    pairs: HashSet<(char, char)>,
    /// A letter read as several glyphs: what is read, the letter.
    sequences: Vec<(Vec<char>, Vec<char>)>,
    /// Specks read beside a letter.
    specks: HashSet<char>,
}

/// What [`Lexicon::correct`] made of one word.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Word {
    /// A vocabulary word as read.
    Known,
    /// Read with look-alikes or a change: replaced.
    Changed,
    /// Matches no vocabulary word.
    Unknown,
}

impl Lexicon {
    /// The rule-data vocabulary and the words of `texts` (the page's or the set's real text).
    pub fn new<'a>(texts: impl IntoIterator<Item = &'a str>) -> Lexicon {
        let d = data();
        let mut lex = Lexicon::default();
        for p in &d.confusions.pairs {
            let mut c = p.chars();
            if let (Some(a), Some(b), None) = (c.next(), c.next(), c.next()) {
                lex.confusions.pairs.insert((a, b));
                lex.confusions.pairs.insert((b, a));
            }
        }
        for [read, is] in &d.sequences.pairs {
            if !read.is_empty() && !is.is_empty() {
                lex.confusions.sequences.push((read.chars().collect(), is.chars().collect()));
            }
        }
        lex.confusions.specks = d.specks.chars.chars().collect();
        for w in &d.words.words {
            lex.add(w);
        }
        for t in texts {
            lex.add_text(t);
        }
        lex
    }

    fn add_text(&mut self, t: &str) {
        for w in t.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '/' | '&')) {
            if self.known.len() >= MAX_WORDS {
                break;
            }
            self.add(w);
        }
    }

    /// The set's words beside the page's (its other sheets' text): words and marks. Sizes the
    /// other sheets print don't make the page's two numbers a size; only the page's own do.
    pub fn with_set<'a>(mut self, words: impl IntoIterator<Item = &'a str>) -> Lexicon {
        let sizes = self.sizes;
        for w in words {
            self.add_text(w);
        }
        self.sizes = sizes;
        self
    }

    /// The page's own OCR readings print sizes `NxN` too: its other two-number readings are sizes.
    pub fn note_sizes<'a>(&mut self, readings: impl IntoIterator<Item = &'a str>) {
        // (a size of a duct or a grille: `2x4` is a troffer's, no sign of duct sizes)
        let sized = |t: &str| {
            let t = t.to_uppercase();
            is_size(&t) && t.split('X').all(|n| n.parse::<u32>().is_ok_and(|v| (MIN_SIZE..=MAX_SIZE).contains(&v)))
        };
        self.sizes |= readings.into_iter().any(|r| r.split_whitespace().any(sized));
    }

    fn add(&mut self, w: &str) {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric()).to_uppercase();
        let n = w.chars().count();
        let letters = w.chars().filter(|c| c.is_alphabetic()).count();
        let digits = w.chars().filter(|c| c.is_ascii_digit()).count();
        if is_size(&w) {
            self.sizes = true;
            return;
        }
        if (2..=3).contains(&n) && letters >= 1 && digits >= 1 && w.chars().all(|c| c.is_ascii_alphanumeric()) {
            if self.known_marks.insert(w.clone()) {
                self.marks.push(w.chars().collect());
            }
            return;
        }
        // a short word the set prints (`LG`, `EF`) is known as printed: nothing is read as it
        if (2..=3).contains(&n) && w.chars().all(|c| c.is_ascii_alphabetic()) {
            self.known_marks.insert(w);
            return;
        }
        if !(3..=MAX_WORD).contains(&n) || letters < 2 || letters * 2 < n || !w.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '.') {
            return;
        }
        if self.known.insert(w.clone()) {
            self.words.push(w.chars().collect());
        }
    }

    /// Whether `word` (any case) is a word of the vocabulary.
    pub fn knows(&self, word: &str) -> bool {
        let w = word.to_uppercase();
        self.known.contains(&w) || self.known_marks.contains(&w)
    }

    /// Whether every word of `reading` (two letters or more) is a vocabulary word as read, one
    /// of four letters at least among them: the vocabulary confirms a reading the strokes read
    /// unsure.
    pub fn confirms(&self, reading: &str) -> bool {
        let words: Vec<&str> =
            reading.split_whitespace().map(|t| t.trim_matches(|c: char| !c.is_alphanumeric())).filter(|t| letters(t) >= 2).collect();
        !words.is_empty() && words.iter().any(|t| letters(t) >= 4) && words.iter().all(|t| self.knows(t))
    }

    /// The reading with its words matched to the vocabulary, when any changed; `None` keeps it.
    /// `confirmed` says each word of it is a vocabulary word now.
    pub fn correct(&self, reading: &str) -> Option<Corrected> {
        let tokens: Vec<&str> = reading.split_whitespace().collect();
        if tokens.is_empty() {
            return None;
        }
        // two numbers alone, on a sheet that prints sizes NxN: the size, its x unread
        if self.sizes
            && let [a, b] = tokens.as_slice()
            && let (Ok(x), Ok(y)) = (a.parse::<u32>(), b.parse::<u32>())
            && (MIN_SIZE..=MAX_SIZE).contains(&x)
            && (MIN_SIZE..=MAX_SIZE).contains(&y)
        {
            return Some(Corrected { value: format!("{x}x{y}"), confirmed: true });
        }
        let mut out: Vec<String> = Vec::with_capacity(tokens.len());
        let mut kinds: Vec<Word> = Vec::with_capacity(tokens.len());
        for t in &tokens {
            let (w, kind) = self.word(t, false);
            out.push(w);
            kinds.push(kind);
        }
        // A line most of whose words are vocabulary words (one of four letters at least): its
        // other words may be read with a look-alike in every letter but one (`RQQP` between
        // `MECHANICAL` and `PLAN`).
        let anchored = tokens.iter().zip(&kinds).any(|(t, k)| *k != Word::Unknown && letters(t) >= 4);
        if anchored && tokens.len() >= 2 {
            for (i, t) in tokens.iter().enumerate() {
                if kinds.get(i) == Some(&Word::Unknown) {
                    let (w, kind) = self.word(t, true);
                    if kind == Word::Changed
                        && let (Some(o), Some(k)) = (out.get_mut(i), kinds.get_mut(i))
                    {
                        *o = w;
                        *k = kind;
                    }
                }
            }
        }
        if !kinds.contains(&Word::Changed) {
            return None;
        }
        let confirmed = tokens.iter().zip(&kinds).all(|(t, k)| *k != Word::Unknown || letters(t) < 2);
        Some(Corrected { value: out.join(" "), confirmed })
    }

    /// One word of a reading: as read, or the vocabulary word it reads as.
    fn word(&self, token: &str, loose: bool) -> (String, Word) {
        let keep = (token.to_string(), Word::Unknown);
        // a length in feet and inches whose foot mark read as a slash: `1/-0"` is `1'-0"`
        if let Some(fixed) = foot_mark(token) {
            return (fixed, Word::Changed);
        }
        let lead: String = token.chars().take_while(|c| matches!(c, '(' | '"' | '[')).collect();
        let rest = token.get(lead.len()..).unwrap_or_default();
        let core_end = rest.trim_end_matches([':', ';', ',', '.', ')', ']', '"']).len();
        let (core, trail) = (rest.get(..core_end).unwrap_or(rest), rest.get(core_end..).unwrap_or_default());
        let up: Vec<char> = core.to_uppercase().chars().collect();
        let n = up.len();
        let up_s: String = up.iter().collect();
        if self.known.contains(&up_s) || self.known_marks.contains(&up_s) {
            return (token.to_string(), Word::Known);
        }
        let wrap = |w: &str| format!("{lead}{w}{trail}");
        // a mark: two or three characters with a letter, read with one look-alike (`LG` for `L6`;
        // never a number read as a mark: `12` is twelve)
        if (2..=3).contains(&n) {
            if !up.iter().any(|c| c.is_alphabetic()) {
                return keep;
            }
            let mut hit: Option<&Vec<char>> = None;
            let mut count = 0;
            for m in &self.marks {
                if m.len() == n && cost(&up, m, &self.confusions) == LOOK_ALIKE {
                    hit = Some(m);
                    count += 1;
                }
            }
            if count == 1
                && let Some(m) = hit
            {
                return (wrap(&m.iter().collect::<String>()), Word::Changed);
            }
            return keep;
        }
        if !(3..=MAX_WORD).contains(&n) || letters(core) < 2 || letters(core) * 2 < n {
            return keep;
        }
        if let Some(w) = self.best(&up, loose) {
            return (wrap(&w.iter().collect::<String>()), Word::Changed);
        }
        // two words run together (`3HEETNAME`): each half a vocabulary word, read or matched
        if !loose && n >= 6 {
            let mut found: Option<(u32, String)> = None;
            let mut tie = false;
            for cut in 3..=n.saturating_sub(3) {
                let (a, b) = up.split_at(cut);
                let (Some((ca, wa)), Some((cb, wb))) = (self.exact_or_best(a), self.exact_or_best(b)) else { continue };
                let c = ca + cb;
                // (two words the set prints, run together as printed, stay as printed)
                if c == 0 {
                    continue;
                }
                match &found {
                    Some((best, _)) if *best == c => tie = true,
                    Some((best, _)) if *best < c => {}
                    _ => {
                        found = Some((c, format!("{wa} {wb}")));
                        tie = false;
                    }
                }
            }
            if let (Some((_, w)), false) = (found, tie) {
                return (wrap(&w), Word::Changed);
            }
        }
        keep
    }

    /// A token read between two marks of one family in a column of marks (a schedule's mark
    /// column: `L7`, `LB`, `L9`), read as that family's mark: its letters after the family's
    /// prefix taken for the digits they look like (`LB` is `L8`). This comes ahead of the set's
    /// words, which may print the token as a word of its own (`LB` for pounds). With two marks
    /// it could be, the one numbered between its neighbours; otherwise `None`. A token that is a
    /// mark of the family already, or of another, stays.
    pub fn family_mark(&self, token: &str, above: &str, below: &str) -> Option<String> {
        let (Some(a), Some(b)) = (MarkParts::of(above), MarkParts::of(below)) else { return None };
        if a.prefix != b.prefix {
            return None;
        }
        let up = token.trim().to_uppercase();
        if MarkParts::of(&up).is_some() {
            return None;
        }
        let rest: Vec<char> = up.strip_prefix(a.prefix.as_str())?.chars().collect();
        if rest.is_empty() || rest.len() > MAX_MARK_DIGITS {
            return None;
        }
        // each character a digit, or a letter the OCR reads for one or more digits
        let mut options: Vec<Vec<char>> = Vec::with_capacity(rest.len());
        for c in &rest {
            let digits: Vec<char> =
                if c.is_ascii_digit() { vec![*c] } else { ('0'..='9').filter(|d| self.confusions.pairs.contains(&(*c, *d))).collect() };
            if digits.is_empty() {
                return None;
            }
            options.push(digits);
        }
        let mut numbers: Vec<String> = vec![String::new()];
        for digits in &options {
            numbers = numbers.iter().flat_map(|n| digits.iter().map(move |d| format!("{n}{d}"))).collect();
        }
        let (lo, hi) = (a.number.min(b.number), a.number.max(b.number));
        let pick = match numbers.as_slice() {
            [one] => Some(one.clone()),
            many => {
                let between: Vec<&String> = many.iter().filter(|n| n.parse::<u32>().is_ok_and(|v| lo < v && v < hi)).collect();
                match between.as_slice() {
                    [one] => Some((*one).clone()),
                    _ => None,
                }
            }
        }?;
        Some(format!("{}{pick}", a.prefix))
    }

    fn exact_or_best(&self, up: &[char]) -> Option<(u32, String)> {
        let s: String = up.iter().collect();
        if self.known.contains(&s) {
            return Some((0, s));
        }
        let w = self.best(up, false)?;
        Some((cost(up, w, &self.confusions), w.iter().collect()))
    }

    /// The one vocabulary word `up` reads as within the OCR's confusions, if just one fits best.
    fn best(&self, up: &[char], loose: bool) -> Option<&Vec<char>> {
        let mut best: Option<(u32, &Vec<char>)> = None;
        let mut second = u32::MAX;
        for w in &self.words {
            // (a letter read as several glyphs makes a reading longer than its word)
            if up.len() > w.len() + 4 || w.len() > up.len() + 2 {
                continue;
            }
            let c = cost(up, w, &self.confusions);
            match best {
                Some((b, _)) if c >= b => second = second.min(c),
                _ => {
                    if let Some((b, _)) = best {
                        second = second.min(b);
                    }
                    best = Some((c, w));
                }
            }
        }
        let (c, w) = best?;
        (c > 0 && second > c && accepts(w.len(), c / CHANGE, c % CHANGE, loose)).then_some(w)
    }
}

/// A reading the lexicon changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Corrected {
    pub value: String,
    /// Every word of it (two letters or more) is a vocabulary word now.
    pub confirmed: bool,
}

/// Most digits a family mark's number has (`L12`): a longer run is no mark.
const MAX_MARK_DIGITS: usize = 2;

/// A mark of a family: its letters, its number and a letter after it (`L2E`: `L`, 2, `E`).
struct MarkParts {
    prefix: String,
    number: u32,
}

impl MarkParts {
    /// One or two letters, one or two digits, at most one letter after.
    fn of(s: &str) -> Option<MarkParts> {
        let up = s.trim().to_uppercase();
        let prefix: String = up.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        let rest = up.get(prefix.len()..)?;
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let tail = rest.get(digits.len()..)?;
        let ok = (1..=2).contains(&prefix.len())
            && (1..=MAX_MARK_DIGITS).contains(&digits.len())
            && tail.len() <= 1
            && tail.chars().all(|c| c.is_ascii_alphabetic());
        Some(MarkParts { prefix, number: digits.parse().ok()? }).filter(|_| ok)
    }
}

/// Look-alikes a word must be read with for a real change in it to be taken.
const MIN_ALIKES_WITH_CHANGE: u32 = 3;

/// Sizes (inches) two numbers read alone may be: a duct's or a box's, not a count or a date.
const MIN_SIZE: u32 = 3;
const MAX_SIZE: u32 = 120;

fn letters(s: &str) -> usize {
    s.chars().filter(|c| c.is_alphabetic()).count()
}

fn is_size(w: &str) -> bool {
    let Some((a, b)) = w.split_once(['X', 'x']) else { return false };
    !a.is_empty() && !b.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit())
}

/// `1/-0"` → `1'-0"`: digits, a slash, a dash, digits (a fraction never has a dash after its slash).
fn foot_mark(token: &str) -> Option<String> {
    let (feet, rest) = token.split_once("/-")?;
    let inches = rest.trim_end_matches(['"', '\'']);
    let ok =
        !feet.is_empty() && feet.chars().all(|c| c.is_ascii_digit()) && !inches.is_empty() && inches.chars().all(|c| c.is_ascii_digit() || c == '/');
    ok.then(|| format!("{feet}'-{inches}\""))
}

/// Whether a match of a word `n` letters long with `changes` real changes and `alikes`
/// look-alikes is the word: something changed, up to three letters in five read as look-alikes,
/// and with a real change (one in seven letters at most) fewer changes in all for a short word. `loose`: a word on a line of
/// vocabulary words, read with look-alikes alone in all its letters but one.
fn accepts(n: usize, changes: u32, alikes: u32, loose: bool) -> bool {
    let (n32, all) = (n as u32, changes + alikes);
    if all == 0 {
        return false;
    }
    if loose {
        return n >= 3 && changes == 0 && alikes < n32;
    }
    // A real change only beside look-alikes: a word read cleanly in the templates' own letters
    // (`SYSTEM`, `HEATING`) is a word as read, whatever word of the set it is one letter from.
    // With one, the word shows the other font's look-alikes three times at least (`MG#RANQ#AL`;
    // not `ROUTINO`, an R and an O away from a set word that isn't it).
    if changes > 0 && alikes < MIN_ALIKES_WITH_CHANGE {
        return false;
    }
    // look-alikes alone: up to three letters in five; with a real change, fewer
    if changes == 0 {
        return alikes <= 3 * n32 / 5;
    }
    let limit = match n {
        0..=4 => 1,
        5..=6 => 2,
        _ => 3 * n32 / 5,
    };
    changes <= n32 / 7 && all <= limit
}

/// The cost of reading `word` as `read`: each look-alike [`LOOK_ALIKE`] (a letter for its
/// look-alike, a letter read as several glyphs, a speck read beside a letter), each other change
/// [`CHANGE`].
fn cost(read: &[char], word: &[char], conf: &Confusions) -> u32 {
    let (n, m) = (read.len(), word.len());
    let far = u32::MAX / 4;
    let mut dp = vec![vec![far; m + 1]; n + 1];
    let at = |dp: &Vec<Vec<u32>>, i: usize, j: usize| dp.get(i).and_then(|r| r.get(j)).copied().unwrap_or(far);
    for i in 0..=n {
        for j in 0..=m {
            if i == 0 && j == 0 {
                if let Some(c) = dp.get_mut(0).and_then(|r| r.get_mut(0)) {
                    *c = 0;
                }
                continue;
            }
            let mut best = far;
            if i > 0 {
                let a = read.get(i - 1).copied().unwrap_or(' ');
                let del = if conf.specks.contains(&a) { LOOK_ALIKE } else { CHANGE };
                best = best.min(at(&dp, i - 1, j) + del);
            }
            if j > 0 {
                best = best.min(at(&dp, i, j - 1) + CHANGE);
            }
            if i > 0 && j > 0 {
                let (a, b) = (read.get(i - 1).copied().unwrap_or(' '), word.get(j - 1).copied().unwrap_or(' '));
                let sub = if a == b {
                    0
                } else if conf.pairs.contains(&(a, b)) {
                    LOOK_ALIKE
                } else {
                    CHANGE
                };
                best = best.min(at(&dp, i - 1, j - 1) + sub);
            }
            for (r, w) in &conf.sequences {
                if r.len() <= i && w.len() <= j && read.get(i - r.len()..i) == Some(r.as_slice()) && word.get(j - w.len()..j) == Some(w.as_slice()) {
                    best = best.min(at(&dp, i - r.len(), j - w.len()) + LOOK_ALIKE);
                }
            }
            if let Some(c) = dp.get_mut(i).and_then(|r| r.get_mut(j)) {
                *c = best;
            }
        }
    }
    at(&dp, n, m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lex() -> Lexicon {
        Lexicon::new(["LIGHT FIXTURE SCHEDULE: TYPE L2, L6, L8", "SUPPLY DUCT 18x12"])
    }

    #[test]
    fn the_rule_data_reads() {
        let d: serde_json::Value = serde_json::from_str(include_str!("pdf_lexicon.json")).unwrap_or_default();
        assert!(d["words"]["words"].as_array().is_some_and(|a| a.len() > 50), "words");
        assert!(d["words"]["source"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(d["confusions"]["source"].as_str().is_some_and(|s| !s.is_empty()));
        for p in d["confusions"]["pairs"].as_array().into_iter().flatten() {
            assert_eq!(p.as_str().map(|s| s.chars().count()), Some(2), "{p}");
        }
        assert!(lex().knows("plan"));
    }

    #[test]
    fn title_block_words_read_in_another_font_are_their_words() {
        let l = lex();
        let c = |s: &str| l.correct(s).map(|c| c.value);
        assert_eq!(c("PLAW").as_deref(), Some("PLAN"));
        assert_eq!(c("L/GHT/WG").as_deref(), Some("LIGHTING"));
        assert_eq!(c("L/GHT/WG PLAW").as_deref(), Some("LIGHTING PLAN"));
        assert_eq!(c("3HEETNAME").as_deref(), Some("SHEET NAME"));
        assert_eq!(c("DE3CR/PT/ON").as_deref(), Some("DESCRIPTION"));
        assert_eq!(c("MG#RANQ#AL PLAN").as_deref(), Some("MECHANICAL PLAN"));
        assert_eq!(c("MG#RANQ#AL RQQP PLAN").as_deref(), Some("MECHANICAL ROOF PLAN"));
        assert_eq!(c("SCALE:"), None, "a word as read stays");
        assert_eq!(c("POWER PLAN"), None);
        // a bold N read as its stems and its diagonal, a K as a stem and a bracket
        assert_eq!(c("ELECTRICAL LIGHTIIWG PLAIW").as_deref(), Some("ELECTRICAL LIGHTING PLAN"));
        assert_eq!(c("IXIORTH").as_deref(), None, "NORTH is no word of a title");
        assert_eq!(c("I(EYED IXIOTES").as_deref(), Some("KEYED NOTES"));
        // a word read cleanly is as read, a letter from a set word or not; a number is no mark
        let set = Lexicon::new(["NOTES"]).with_set(["SYSTEMS SEATING FINISHES 1Z PANEL BOARD HOUSING"]);
        for s in ["SYSTEM", "HEATING", "FINISHED", "12", "PANELBOARD", "ROUTINO"] {
            assert_eq!(set.correct(s), None, "{s}");
        }
        // a G read as an O
        assert_eq!(c("CEILINO").as_deref(), Some("CEILING"));
        // a sentence's period stays
        assert_eq!(c("PLAW.").as_deref(), Some("PLAN."));
        assert_eq!(c("SHEET."), None);
    }

    #[test]
    fn real_words_and_junk_stay_as_read() {
        let l = lex();
        for s in ["LOWER", "SLOPE", "TTTTTT", "B B B", "KH KH", "70.77.2027", "E1.01", "J", "PANE", "WALK-IN", "é", "PLAé", "(é:", "", "  "] {
            assert_eq!(l.correct(s), None, "{s}");
        }
    }

    #[test]
    fn marks_sizes_and_lengths_follow_the_set() {
        let l = lex();
        assert_eq!(l.correct("LG").map(|c| c.value).as_deref(), Some("L6"));
        assert_eq!(l.correct("L2"), None);
        assert_eq!(l.correct("18 12").map(|c| c.value).as_deref(), Some("18x12"));
        assert_eq!(l.correct("1/-0\"").map(|c| c.value).as_deref(), Some("1'-0\""));
        // no sizes printed: two numbers stay two numbers
        let plain = Lexicon::new(["NOTES"]);
        assert_eq!(plain.correct("18 12"), None);
        // a mark the set doesn't print: no change
        assert_eq!(plain.correct("LG"), None);
        // the set's other sheets give marks and words, but their sizes don't make a size here
        let set = Lexicon::new(["NOTES"]).with_set(["TYPE L6", "DUCT 18x12"]);
        assert_eq!(set.correct("LG").map(|c| c.value).as_deref(), Some("L6"));
        assert_eq!(set.correct("18 12"), None);
        // a mark the set prints as read stays
        assert_eq!(Lexicon::new(["NOTES"]).with_set(["L6 LG"]).correct("LG"), None);
        // the page's own readings printing sizes do
        let mut page = Lexicon::new(["NOTES"]);
        page.note_sizes(["2x4", "S1"]);
        assert_eq!(page.correct("18 12"), None, "a troffer's 2x4 is no duct size");
        page.note_sizes(["24x12", "S1"]);
        assert_eq!(page.correct("18 12").map(|c| c.value).as_deref(), Some("18x12"));
        // two marks one look-alike away: neither
        let two = Lexicon::new(["S3 S5 TYPES"]);
        assert_eq!(two.correct("SS"), None);
    }

    #[test]
    fn a_token_between_marks_of_one_family_is_that_familys_mark() {
        // the set prints the token as a word: its word list alone keeps it
        let l = Lexicon::new(["NOTES"]).with_set(["WEIGHT 12 KB", "TYPE K2 K4"]);
        assert_eq!(l.correct("KB"), None);
        assert_eq!(l.family_mark("KB", "K7", "K9").as_deref(), Some("K8"));
        assert_eq!(l.family_mark("KB", "K7E", "K9").as_deref(), Some("K8"), "a variant's mark is the family's");
        assert_eq!(l.family_mark("KZ", "K1", "K3").as_deref(), Some("K2"));
        assert_eq!(l.family_mark("KIB", "K17", "K19").as_deref(), Some("K18"));
        assert_eq!(l.family_mark("K1B", "K17", "K19"), None, "a variant mark (K1 B) is a mark already");
        // a letter read for two digits: the one numbered between its neighbours
        assert_eq!(l.family_mark("KS", "K4", "K6").as_deref(), Some("K5"));
        assert_eq!(l.family_mark("KS", "K2", "K4").as_deref(), Some("K3"));
        assert_eq!(l.family_mark("KS", "K1", "K9"), None, "both fit");
        // neighbours of two families, a token of another family or a mark already, a letter
        // no digit looks like, junk: as read
        assert_eq!(l.family_mark("KB", "K7", "M9"), None);
        assert_eq!(l.family_mark("MB", "K7", "K9"), None);
        assert_eq!(l.family_mark("K8", "K7", "K9"), None);
        assert_eq!(l.family_mark("KX", "K7", "K9"), None);
        assert_eq!(l.family_mark("KBBB", "K7", "K9"), None);
        assert_eq!(l.family_mark("KB", "NOTES", "K9"), None);
        assert_eq!(l.family_mark("", "K7", "K9"), None);
        assert_eq!(l.family_mark("é", "K7", "K9"), None);
        assert_eq!(l.family_mark("KB", "Ké", "K9"), None);
    }
}
