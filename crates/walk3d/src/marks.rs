//! A printed mark in one spelling (Q6745): the plans and the schedules print a type mark wrapped
//! in punctuation that is no part of it, and every reader that matches a plan's tag to a
//! schedule's row compares and stores the mark without it.
//!
//! - quotes round it (`"L2"`, `“L2”`, `'L2'`): a lighting plan's tags lettered as quoted text;
//! - brackets round it (`(DX-1)`, `[P-1]`, `{A}`): a schedule's marks and the plan's tags both
//!   printed in parentheses;
//! - a keynote's or a switch leg's sub-tag after it (`DX-2(a)`, `"L2" (b)`): one or two lower-case
//!   letters or digits in parentheses.

/// Most layers of punctuation taken off one mark (hostile input).
const MAX_LAYERS: usize = 4;
/// A sub-tag after a mark has at most this many characters inside its parentheses.
const MAX_SUBTAG: usize = 2;

/// Quote characters: straight and typographic, single and double, and the primes a font may set
/// for them.
fn is_quote(c: char) -> bool {
    matches!(
        c,
        '"' | '\''
            | '\u{2018}'
            | '\u{2019}'
            | '\u{201A}'
            | '\u{201B}'
            | '\u{201C}'
            | '\u{201D}'
            | '\u{201E}'
            | '\u{201F}'
            | '\u{2032}'
            | '\u{2033}'
            | '`'
    )
}

/// Whether `open` and `close` quote what is between them as a pair: the same quote at both ends
/// (`"L2"`, `'L2'`, `”L2”`), or a typographic opening quote and its closing one (`“L2”`,
/// `‘L2’`, `„L2“`). A mixed pair (`'D"`) is a misread glyph's, never a quotation.
fn quote_pair(open: char, close: char) -> bool {
    (is_quote(open) && open == close)
        || matches!(
            (open, close),
            ('\u{201C}', '\u{201D}') | ('\u{2018}', '\u{2019}') | ('\u{201E}', '\u{201C}' | '\u{201D}') | ('\u{201A}', '\u{2018}' | '\u{2019}')
        )
}

/// The bracket that closes `open`.
fn closing(open: char) -> Option<char> {
    match open {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}

/// `s` without one enclosing pair: a pair of quotes ([`quote_pair`]) at its ends with none inside,
/// or a bracket at the start whose own closing bracket is the last character (`(DX-1)`, not
/// `(A)(B)`).
fn unwrapped(s: &str) -> Option<&str> {
    let first = s.chars().next()?;
    let last = s.chars().next_back()?;
    let inner = s.get(first.len_utf8()..s.len().checked_sub(last.len_utf8())?)?;
    if s.chars().count() < 3 || inner.trim().is_empty() {
        return None;
    }
    if is_quote(first) || is_quote(last) {
        return (quote_pair(first, last) && !inner.chars().any(is_quote)).then_some(inner.trim());
    }
    let close = closing(first)?;
    if last != close {
        return None;
    }
    // The opening bracket closes only at the end.
    let mut depth = 0usize;
    for c in inner.chars() {
        if c == first {
            depth += 1;
        } else if c == close {
            depth = depth.checked_sub(1)?;
        }
    }
    (depth == 0).then_some(inner.trim())
}

/// `s` without a sub-tag after the mark: `(a)`, `(2)` (one or two lower-case letters or digits in
/// parentheses) after something that is no space.
fn without_subtag(s: &str) -> Option<&str> {
    let body = s.strip_suffix(')')?;
    let open = body.rfind('(')?;
    let tag = body.get(open + 1..)?;
    let head = body.get(..open)?.trim_end();
    let short = (1..=MAX_SUBTAG).contains(&tag.chars().count()) && tag.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    (short && !head.is_empty()).then_some(head)
}

/// `s` without the quotes round it (`"L2"` → `L2`, `“RF14”` → `RF14`), brackets and sub-tags kept:
/// quotes are never part of what lettering says, while a bracket may be (a circuit or keynote's
/// `(a)`, an existing device's `(E)`), so a reader that takes lettering for a symbol's tag before
/// any schedule is read unquotes it alone and leaves the brackets to the readers that compare
/// marks with [`bare_mark`].
pub fn unquoted(s: &str) -> &str {
    let mut t = s.trim();
    for _ in 0..MAX_LAYERS {
        match unwrapped(t) {
            Some(next) if t.starts_with(is_quote) => t = next,
            _ => break,
        }
    }
    t
}

/// The mark `s` prints, without the punctuation round it (quotes, brackets, braces) and without a
/// sub-tag after it: `"L2"` → `L2`, `(DX-1)` → `DX-1`, `(DX-2)(a)` → `DX-2`. Anything else is kept
/// as it is (trimmed): an inch mark (`6"`), a lone bracket, a bracketed note of words.
pub fn bare_mark(s: &str) -> &str {
    let mut t = s.trim();
    for _ in 0..MAX_LAYERS {
        match without_subtag(t).or_else(|| unwrapped(t)) {
            Some(next) if next != t => t = next.trim(),
            _ => break,
        }
    }
    t
}

#[cfg(test)]
mod tests {
    use super::{bare_mark, unquoted};

    #[test]
    fn quotes_and_brackets_round_a_mark_are_no_part_of_it() {
        for (printed, mark) in [
            ("\"L2\"", "L2"),
            (" \"L1E\" ", "L1E"),
            ("\u{201C}RF14\u{201D}", "RF14"),
            ("\u{201D}RF14\u{201D}", "RF14"),
            ("\u{201E}X\u{201C}", "X"),
            ("'X2'", "X2"),
            ("(DX-1)", "DX-1"),
            ("( GS-2A )", "GS-2A"),
            ("[P-1]", "P-1"),
            ("{A}", "A"),
            ("(\"L2\")", "L2"),
            ("DX-2(a)", "DX-2"),
            ("(DX-2)(a)", "DX-2"),
            ("\"L2\" (b)", "L2"),
            ("L2", "L2"),
        ] {
            assert_eq!(bare_mark(printed), mark, "{printed}");
        }
    }

    #[test]
    fn unquoting_keeps_brackets() {
        assert_eq!(unquoted(" \"L2\" "), "L2");
        assert_eq!(unquoted("\u{201C}RF14\u{201D}"), "RF14");
        for (printed, kept) in [("(DX-1)", "(DX-1)"), ("\"(DX-1)\"", "(DX-1)"), ("6\"", "6\""), ("L2(a)", "L2(a)"), ("\"A\" \"B\"", "\"A\" \"B\"")] {
            assert_eq!(unquoted(printed), kept, "{printed}");
        }
    }

    #[test]
    fn other_punctuation_is_kept() {
        // An inch mark, a lone bracket, unbalanced or two groups, a capital in parentheses (an
        // existing device's `(E)`), a sub-tag with nothing before it (a switch leg alone).
        // A mixed pair of quotes is a misread glyph's (`'D"`), never a quotation.
        for printed in ["6\"", "12'", "(", "()", "\"\"", "(A)(B)", "A(E)", "L2)", "\"A\" \"B\"", "(a", "'D\"", "\"D'", "\u{201D}D\u{201C}"] {
            assert_eq!(bare_mark(printed), printed, "{printed}");
        }
        assert_eq!(bare_mark("(a)"), "a");
    }
}
