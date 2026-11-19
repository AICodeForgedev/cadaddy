//! Lettering written one glyph per text (Q6797): never a mark.
//!
//! A print's circular seal or stamp sets its words round a ring one letter at a time, and
//! spaced-out titles do the same along a line: each letter is a text object of its own. A lone
//! capital there (`S`, `T`, `J`) reads exactly like a device mark, and the import may make a
//! symbol of it with the ring's arcs. Single glyphs that spell a word, letter after letter at
//! a letter's pitch, are joined into that word here, and the places they stand are lettering:
//! no mark, no device, no level, no room.
//!
//! The import may also write one glyph several times at one point (the PDF's hidden text, its
//! recovered text and a device-layer copy): [`same_text`] tells such a copy, which is one text.
//!
//! The rule is the drafting convention (marks stand apart, by their symbols; a word's letters
//! stand a letter's pitch apart), not one set's: no sheet, mark or job value is in it.

use cadaddy_geom::Vec2;

/// Two glyphs of a word stand at most this many letter heights apart (centre to centre: a
/// letter's width and the space after it, or a word space round a ring).
const LETTER_PITCH_H: f64 = 1.6;
/// Glyphs of one word are lettered alike: heights within this ratio.
const SAME_SIZE: f64 = 1.5;
/// A word spelled one glyph per text has at least this many letters standing apart, and at
/// least this many different letters (a gang of switches lettered `S S S` spells nothing).
const MIN_LETTERS: usize = 4;
const MIN_DISTINCT: usize = 3;
/// Copies of one glyph stand within this share of its height (one text written twice).
const SAME_POINT_H: f64 = 0.25;
/// Most glyphs looked at on one sheet.
const MAX_GLYPHS: usize = 50_000;

/// One glyph of a sheet: what it says, where, and how tall.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub value: String,
    pub at: Vec2,
    pub height: f64,
}

/// A word found spelled one glyph per text: its letters in reading order along the run, and
/// where each glyph (every copy) stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SpelledWord {
    pub word: String,
    pub spots: Vec<(char, Vec2, f64)>,
}

/// The sheet's words spelled one glyph per text.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spelled {
    pub words: Vec<SpelledWord>,
}

/// Whether `value` is one capital letter (the glyph a seal's ring or spaced title is set in).
fn one_letter(value: &str) -> Option<char> {
    let mut it = value.trim().chars();
    let c = it.next()?;
    (it.next().is_none() && c.is_ascii_uppercase()).then_some(c)
}

/// Whether two texts are one text written twice: the same lettering at the same point.
pub(crate) fn same_text(a_value: &str, a_at: Vec2, a_h: f64, b_value: &str, b_at: Vec2, b_h: f64) -> bool {
    let h = a_h.max(b_h);
    h.is_finite() && h > 0.0 && a_value.trim() == b_value.trim() && a_at.dist(b_at) <= SAME_POINT_H * h
}

/// Which of `items` (value, point, height) are a later copy of one before it: the same
/// lettering at the same point (one text the import wrote several times).
pub(crate) fn later_copies(items: &[(&str, Vec2, f64)]) -> Vec<bool> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    let key = |i: usize| items.get(i).map_or(("", f64::NAN), |(v, at, _)| (v.trim(), at.x));
    order.sort_by(|&a, &b| {
        let (va, xa) = key(a);
        let (vb, xb) = key(b);
        va.cmp(vb).then(xa.total_cmp(&xb)).then(a.cmp(&b))
    });
    let mut copy = vec![false; items.len()];
    for (k, &i) in order.iter().enumerate() {
        if copy.get(i).copied().unwrap_or(true) {
            continue;
        }
        let Some(&(v, at, h)) = items.get(i) else { continue };
        for &j in order.iter().skip(k + 1) {
            let Some(&(w, bt, bh)) = items.get(j) else { break };
            if w.trim() != v.trim() || bt.x - at.x > SAME_POINT_H * h.max(bh) {
                break;
            }
            if same_text(v, at, h, w, bt, bh) {
                // The first written stays; the copy written after it goes.
                if let Some(c) = copy.get_mut(i.max(j)) {
                    *c = true;
                }
            }
        }
    }
    copy
}

impl Spelled {
    /// Find the words spelled one glyph per text among a sheet's glyphs.
    pub(crate) fn of(glyphs: &[Glyph]) -> Self {
        // One glyph per point: the copies of one letter are one letter.
        let mut letters: Vec<(char, Vec2, f64)> = Vec::new();
        let mut copies: Vec<Vec<(char, Vec2, f64)>> = Vec::new();
        let mut order: Vec<(char, Vec2, f64)> = glyphs
            .iter()
            .filter(|g| g.height.is_finite() && g.height > 0.0 && g.at.x.is_finite() && g.at.y.is_finite())
            .filter_map(|g| one_letter(&g.value).map(|c| (c, g.at, g.height)))
            .take(MAX_GLYPHS)
            .collect();
        order.sort_by(|a, b| a.1.x.total_cmp(&b.1.x).then(a.1.y.total_cmp(&b.1.y)));
        for (c, at, h) in order {
            // Copies stand within a fraction of a height: look back while x is that close.
            let mut hit = None;
            for (k, (oc, oat, oh)) in letters.iter().enumerate().rev() {
                if at.x - oat.x > SAME_POINT_H * h.max(*oh) {
                    break;
                }
                if *oc == c && at.dist(*oat) <= SAME_POINT_H * h.max(*oh) {
                    hit = Some(k);
                    break;
                }
            }
            match hit.and_then(|k| copies.get_mut(k)) {
                Some(v) => v.push((c, at, h)),
                None => {
                    letters.push((c, at, h));
                    copies.push(vec![(c, at, h)]);
                }
            }
        }
        // Letters a letter's pitch apart, lettered alike, are of one run (letters is sorted by x).
        let n = letters.len();
        let max_h = letters.iter().map(|l| l.2).fold(0.0_f64, f64::max);
        let mut parent: Vec<usize> = (0..n).collect();
        fn root(p: &mut [usize], mut i: usize) -> usize {
            // Up to the run's first letter, halving the path on the way (bounded by the letters).
            for _ in 0..p.len() {
                let Some(&up) = p.get(i) else { break };
                if up == i {
                    break;
                }
                let upup = p.get(up).copied().unwrap_or(up);
                if let Some(slot) = p.get_mut(i) {
                    *slot = upup;
                }
                i = up;
            }
            i
        }
        let near = |a: &(char, Vec2, f64), b: &(char, Vec2, f64)| {
            let (ha, hb) = (a.2, b.2);
            ha <= SAME_SIZE * hb && hb <= SAME_SIZE * ha && a.1.dist(b.1) <= LETTER_PITCH_H * ha.max(hb)
        };
        let mut links: Vec<Vec<usize>> = vec![Vec::new(); n];
        for i in 0..n {
            let Some(a) = letters.get(i) else { continue };
            for j in (i + 1)..n {
                let Some(b) = letters.get(j) else { break };
                if b.1.x - a.1.x > LETTER_PITCH_H * max_h {
                    break;
                }
                if near(a, b) {
                    if let Some(v) = links.get_mut(i) {
                        v.push(j);
                    }
                    if let Some(v) = links.get_mut(j) {
                        v.push(i);
                    }
                    let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                    if ri != rj
                        && let Some(slot) = parent.get_mut(ri.max(rj))
                    {
                        *slot = ri.min(rj);
                    }
                }
            }
        }
        let mut runs: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
        for i in 0..n {
            let r = root(&mut parent, i);
            runs.entry(r).or_default().push(i);
        }
        let mut words = Vec::new();
        for members in runs.values() {
            let distinct: std::collections::BTreeSet<char> = members.iter().filter_map(|&i| letters.get(i).map(|l| l.0)).collect();
            if members.len() < MIN_LETTERS || distinct.len() < MIN_DISTINCT {
                continue;
            }
            let word: String = reading_order(members, &links, &letters).iter().filter_map(|&i| letters.get(i).map(|l| l.0)).collect();
            let spots = members.iter().filter_map(|&i| copies.get(i)).flatten().copied().collect();
            words.push(SpelledWord { word, spots });
        }
        Self { words }
    }

    /// The word a glyph `value` at `at` is a letter of, if it is one.
    pub(crate) fn word_at(&self, value: &str, at: Vec2, height: f64) -> Option<&str> {
        let c = one_letter(value)?;
        self.words.iter().find(|w| w.spots.iter().any(|(wc, p, h)| *wc == c && p.dist(at) <= SAME_POINT_H * h.max(height))).map(|w| w.word.as_str())
    }

    /// Why a glyph standing in a spelled word is no mark (for the print inventory).
    pub(crate) fn why(word: &str) -> String {
        format!("a letter of the lettering {word} written one glyph per text (a seal's ring or spaced-out title): no mark")
    }
}

/// A run's letters in the order they are read: from an end of the run (the letter with the
/// fewest neighbours, the leftmost of those), each next the nearest letter not read yet.
fn reading_order(members: &[usize], links: &[Vec<usize>], letters: &[(char, Vec2, f64)]) -> Vec<usize> {
    let degree = |i: usize| links.get(i).map_or(0, Vec::len);
    let at = |i: usize| letters.get(i).map_or(Vec2::new(0.0, 0.0), |l| l.1);
    let Some(&start) = members.iter().min_by(|&&a, &&b| degree(a).cmp(&degree(b)).then(at(a).x.total_cmp(&at(b).x))) else {
        return Vec::new();
    };
    let mut seen: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    let mut out = Vec::with_capacity(members.len());
    let mut cur = start;
    seen.insert(cur);
    out.push(cur);
    while out.len() < members.len() {
        let here = at(cur);
        let next = links
            .get(cur)
            .into_iter()
            .flatten()
            .copied()
            .filter(|j| !seen.contains(j))
            .min_by(|&a, &b| at(a).dist(here).total_cmp(&at(b).dist(here)))
            .or_else(|| members.iter().copied().filter(|j| !seen.contains(j)).min_by(|&a, &b| at(a).dist(here).total_cmp(&at(b).dist(here))));
        let Some(j) = next else { break };
        seen.insert(j);
        out.push(j);
        cur = j;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(v: &str, x: f64, y: f64, h: f64) -> Glyph {
        Glyph { value: v.into(), at: Vec2::new(x, y), height: h }
    }

    /// A ring of letters, each written three times at its point (the import's copies), spells
    /// its words; a gang of switches lettered `S` by each other, and marks standing apart, spell
    /// nothing.
    #[test]
    fn a_ring_of_single_glyphs_is_lettering_and_marks_apart_are_not() {
        let word = "REGISTERED DESIGNER";
        let (cx, cy, r, h) = (500.0, 500.0, 14.8, 4.0);
        let mut glyphs = Vec::new();
        let n = word.chars().count();
        for (i, ch) in word.chars().enumerate() {
            if ch == ' ' {
                continue;
            }
            // A letter's pitch round the ring: the circumference over the letters.
            let a = std::f64::consts::PI * 0.9 - (i as f64) * (std::f64::consts::PI * 1.8 / n as f64);
            let (x, y) = (cx + r * a.cos(), cy + r * a.sin());
            for _ in 0..3 {
                glyphs.push(g(&ch.to_string(), x, y, h));
            }
        }
        // Switches of a gang, side by side; and marks of a plan, standing apart.
        for i in 0..3 {
            glyphs.push(g("S", 100.0 + 5.0 * f64::from(i), 100.0, h));
        }
        for (i, m) in ["A", "B", "C", "D"].iter().enumerate() {
            glyphs.push(g(m, 100.0 + 60.0 * i as f64, 300.0, h));
        }
        let s = Spelled::of(&glyphs);
        // The word space breaks the ring into its two words, each read end to end.
        let mut words: Vec<String> = s.words.iter().map(|w| w.word.clone()).collect();
        words.sort();
        let read = |w: &str, want: &str| w == want || w.chars().rev().collect::<String>() == want;
        assert_eq!(words.len(), 2, "{words:?}");
        assert!(
            read(&words[0], "DESIGNER") && read(&words[1], "REGISTERED") || read(&words[1], "DESIGNER") && read(&words[0], "REGISTERED"),
            "{words:?}"
        );
        let first_s = word.find('S').map_or(0, |i| i);
        let a = std::f64::consts::PI * 0.9 - (first_s as f64) * (std::f64::consts::PI * 1.8 / n as f64);
        assert!(s.word_at("S", Vec2::new(cx + r * a.cos(), cy + r * a.sin()), h).is_some());
        assert!(s.word_at("S", Vec2::new(100.0, 100.0), h).is_none());
        assert!(s.word_at("A", Vec2::new(100.0, 300.0), h).is_none());
        assert!(same_text("S", Vec2::new(1.0, 1.0), 4.0, " S", Vec2::new(1.5, 1.0), 4.0));
        assert!(!same_text("S", Vec2::new(1.0, 1.0), 4.0, "T", Vec2::new(1.0, 1.0), 4.0));
        let items =
            [("S", Vec2::new(1.0, 1.0), 4.0), ("T", Vec2::new(1.0, 1.0), 4.0), ("S", Vec2::new(1.2, 1.0), 4.0), ("S", Vec2::new(9.0, 1.0), 4.0)];
        assert_eq!(later_copies(&items), vec![false, false, true, false]);
    }
}
