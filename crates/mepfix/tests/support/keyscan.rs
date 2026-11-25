//! Finds bare copies of the property names in `cadaddy_mepfix::key` in Rust sources (Q6211), and
//! rewrites them to the constants. Shared by the check (`crates/mepfix/tests/keys.rs`) and its
//! fixer (`PROPKEYS_FIX=1`), so both see exactly the same literals.
//!
//! A literal is a bare copy when it is a whole normal string literal whose text is a key, in
//! code that isn't a test (`#[cfg(test)]` items, files of tests) or a comment, and where a
//! constant can stand: not in an attribute, not a format string, not inside a macro that needs
//! literals (`concat!`, …) or one this file doesn't know. A text that is a kind's too (`room`,
//! `panel`, `circuit`) is a key only where it names a property ([`names_a_property`]).

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// One bare key literal: its byte range in the source, its line and the key's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub text: String,
    /// Inside an inline module (`mod x { … }`): the constant needs its full path there.
    pub nested: bool,
}

/// Macros a constant may stand in anywhere.
const OPEN_MACROS: &[&str] = &["json", "vec", "matches"];
/// Macros whose first argument (after the writer, for `write!`) is a format string.
const FORMAT_MACROS: &[&str] = &["format", "print", "println", "eprint", "eprintln", "format_args", "panic"];
const WRITE_MACROS: &[&str] = &["write", "writeln"];
/// Methods taking a text to look for in another (`item.contains("panel")`): a word, not a property.
const TEXT_METHODS: &[&str] = &[
    "contains",
    "starts_with",
    "ends_with",
    "find",
    "rfind",
    "split",
    "rsplit",
    "split_once",
    "rsplit_once",
    "replace",
    "strip_prefix",
    "strip_suffix",
    "trim_start_matches",
    "trim_end_matches",
    "matches",
];
/// Words before a `!` that are no macro's name (`if !(…)`).
const KEYWORDS: &[&str] = &[
    "if", "while", "match", "return", "in", "else", "let", "for", "loop", "mut", "ref", "move", "as", "where", "break", "continue", "await", "true",
    "false", "self", "Self", "super", "crate", "dyn", "impl",
];

#[derive(Clone, Debug)]
struct Frame {
    /// Where it opens in the source.
    open: usize,
    close: u8,
    /// The macro this delimiter opens the arguments of.
    mac: Option<String>,
    /// The function or method whose call's arguments these parentheses hold.
    callee: Option<String>,
    /// Top-level commas seen in it, and whether a token came since the last one.
    commas: usize,
    since_comma: bool,
    /// An attribute's brackets.
    attr: bool,
    /// An inline module's braces.
    module: bool,
    /// A `#[cfg(test)]` item's body.
    test: bool,
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// The bare key literals of one source file's text.
pub fn scan(src: &str, keys: &[&str], kinds: &[&str]) -> Vec<Hit> {
    let s = src.as_bytes();
    let mut hits = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = 0usize;
    let mut line = 1usize;
    // The last identifier and whether a `!` followed it (a macro call's name).
    let mut last_ident = String::new();
    let mut bang = false;
    // A `#[cfg(test)]` attribute was seen: the next item is a test's.
    let mut test_next = false;
    let mut attr_text = String::new();
    // After `mod <name>`: the next `{` opens an inline module.
    let mut mod_next = false;
    let mut prev_sig: u8 = 0;
    while i < s.len() {
        let b = s[i];
        if b == b'\n' {
            line += 1;
            i += 1;
            continue;
        }
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let in_attr = stack.iter().any(|f| f.attr);
        let in_test = stack.iter().any(|f| f.test);
        // Comments.
        if b == b'/' && s.get(i + 1) == Some(&b'/') {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && s.get(i + 1) == Some(&b'*') {
            let mut depth = 0usize;
            while i < s.len() {
                if s[i] == b'/' && s.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if s[i] == b'*' && s.get(i + 1) == Some(&b'/') {
                    depth = depth.saturating_sub(1);
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if s[i] == b'\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            continue;
        }
        // Raw, byte and C strings: skipped whole.
        let prefixed = (b == b'r' || b == b'b' || b == b'c') && !(i > 0 && is_ident(s[i - 1]));
        if prefixed {
            let mut j = i + 1;
            if b != b'r' && s.get(j) == Some(&b'r') {
                j += 1;
            }
            let raw = s.get(j - 1) == Some(&b'r');
            let mut hashes = 0usize;
            while raw && s.get(j) == Some(&b'#') {
                hashes += 1;
                j += 1;
            }
            if s.get(j) == Some(&b'"') {
                j += 1;
                loop {
                    let Some(&c) = s.get(j) else { break };
                    if c == b'\n' {
                        line += 1;
                    }
                    if !raw && c == b'\\' {
                        j += 2;
                        continue;
                    }
                    if c == b'"' && (0..hashes).all(|h| s.get(j + 1 + h) == Some(&b'#')) {
                        j += 1 + hashes;
                        break;
                    }
                    j += 1;
                }
                i = j;
                mark_token(&mut stack, &mut prev_sig, b'"');
                continue;
            }
            if b == b'b' && s.get(i + 1) == Some(&b'\'') {
                i += 1;
                // falls to the char literal below on the next turn
                continue;
            }
        }
        if b == b'"' {
            let start = i;
            let mut j = i + 1;
            let mut lines = 0usize;
            loop {
                let Some(&c) = s.get(j) else { break };
                if c == b'\\' {
                    j += 2;
                    continue;
                }
                if c == b'\n' {
                    lines += 1;
                }
                if c == b'"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            let end = j.min(s.len());
            let text = src.get(start + 1..end.saturating_sub(1)).unwrap_or("");
            if keys.contains(&text)
                && !in_attr
                && !in_test
                && allowed_in_macros(&stack)
                && (!kinds.contains(&text) || names_a_property(s, start, end, &stack))
            {
                hits.push(Hit { start, end, line, text: text.to_string(), nested: stack.iter().any(|f| f.module) });
            }
            line += lines;
            i = end;
            mark_token(&mut stack, &mut prev_sig, b'"');
            continue;
        }
        if b == b'\'' {
            // A char literal or a lifetime.
            if s.get(i + 1) == Some(&b'\\') {
                // Past the backslash and the character it escapes (`'\''`).
                let mut j = i + 3;
                while j < s.len() && s[j] != b'\'' {
                    j += 1;
                }
                i = j + 1;
            } else {
                let ch_len = src.get(i + 1..).and_then(|t| t.chars().next()).map_or(1, char::len_utf8);
                if s.get(i + 1 + ch_len) == Some(&b'\'') {
                    i += 2 + ch_len;
                } else {
                    i += 1;
                    while i < s.len() && is_ident(s[i]) {
                        i += 1;
                    }
                }
            }
            mark_token(&mut stack, &mut prev_sig, b'\'');
            continue;
        }
        if is_ident(b) {
            let start = i;
            while i < s.len() && is_ident(s[i]) {
                i += 1;
            }
            let word = src.get(start..i).unwrap_or("");
            if in_attr {
                attr_text.push_str(word);
            }
            if word == "mod" {
                mod_next = true;
            }
            last_ident = word.to_string();
            bang = false;
            mark_token(&mut stack, &mut prev_sig, b'a');
            continue;
        }
        match b {
            b'!' => {
                bang = !last_ident.is_empty() && prev_sig == b'a' && !KEYWORDS.contains(&last_ident.as_str());
                if in_attr {
                    attr_text.push('!');
                }
                prev_sig = b'!';
                i += 1;
                continue;
            }
            b'#' => {
                // An attribute: `#[…]` or `#![…]`.
                let mut j = i + 1;
                if s.get(j) == Some(&b'!') {
                    j += 1;
                }
                if s.get(j) == Some(&b'[') {
                    stack.push(Frame {
                        open: i,
                        close: b']',
                        mac: None,
                        callee: None,
                        commas: 0,
                        since_comma: false,
                        attr: true,
                        module: false,
                        test: false,
                    });
                    attr_text.clear();
                    i = j + 1;
                    continue;
                }
                i += 1;
                continue;
            }
            b'(' | b'[' | b'{' => {
                let close = match b {
                    b'(' => b')',
                    b'[' => b']',
                    _ => b'}',
                };
                if in_attr {
                    attr_text.push(b as char);
                }
                let after_ident = prev_sig == b'a' && !KEYWORDS.contains(&last_ident.as_str());
                mark_token(&mut stack, &mut prev_sig, b);
                let mac = (bang && prev_is_bang(s, i)).then(|| last_ident.clone());
                let callee = (b == b'(' && mac.is_none() && after_ident).then(|| last_ident.clone());
                let test = b == b'{' && test_next && !in_attr;
                if test {
                    test_next = false;
                }
                let module = b == b'{' && mod_next && !in_attr;
                if b == b'{' {
                    mod_next = false;
                }
                stack.push(Frame { open: i, close, mac, callee, commas: 0, since_comma: false, attr: false, module, test });
                bang = false;
                prev_sig = b;
                i += 1;
                continue;
            }
            b')' | b']' | b'}' => {
                if let Some(pos) = stack.iter().rposition(|f| f.close == b) {
                    let f = stack.remove(pos);
                    stack.truncate(pos);
                    if f.attr {
                        let a: String = attr_text.chars().filter(|c| !c.is_whitespace()).collect();
                        if a.starts_with("cfg(") && (a.contains("(test") || a.contains(",test")) && !a.contains("not(test") {
                            test_next = true;
                        }
                    }
                } else if in_attr {
                    attr_text.push(b as char);
                }
                if stack.iter().any(|f| f.attr) {
                    attr_text.push(b as char);
                }
                mark_token(&mut stack, &mut prev_sig, b);
                i += 1;
                continue;
            }
            b';' => {
                if !stack.iter().any(|f| f.attr || f.close != b'}') {
                    // `#[cfg(test)] use …;` / `mod x;` ends the item.
                    test_next = false;
                    mod_next = false;
                }
                mark_token(&mut stack, &mut prev_sig, b);
                i += 1;
                continue;
            }
            b',' => {
                if let Some(f) = stack.last_mut() {
                    f.commas += 1;
                    f.since_comma = false;
                }
                if in_attr {
                    attr_text.push(',');
                }
                prev_sig = b',';
                i += 1;
                continue;
            }
            _ => {
                if in_attr {
                    attr_text.push(b as char);
                }
                mark_token(&mut stack, &mut prev_sig, b);
                i += 1;
            }
        }
    }
    hits
}

fn prev_is_bang(s: &[u8], i: usize) -> bool {
    let mut j = i;
    while j > 0 {
        j -= 1;
        if !s[j].is_ascii_whitespace() {
            return s[j] == b'!';
        }
    }
    false
}

fn mark_token(stack: &mut [Frame], prev: &mut u8, b: u8) {
    if let Some(f) = stack.last_mut() {
        // The literal itself is marked after the check, so `since_comma` says whether a token
        // came before it.
        f.since_comma = true;
    }
    *prev = b;
}

/// Whether a constant may stand where this literal is, as far as the macros round it go.
fn allowed_in_macros(stack: &[Frame]) -> bool {
    for (n, f) in stack.iter().enumerate() {
        let Some(m) = f.mac.as_deref() else { continue };
        let innermost = n + 1 == stack.len();
        if OPEN_MACROS.contains(&m) {
            continue;
        }
        if FORMAT_MACROS.contains(&m) {
            if innermost && f.commas == 0 && !f.since_comma {
                return false;
            }
            continue;
        }
        if WRITE_MACROS.contains(&m) {
            if innermost && f.commas == 1 && !f.since_comma {
                return false;
            }
            continue;
        }
        return false;
    }
    true
}

/// Whether a literal whose text is a kind's as well as a key's (`room`, `panel`) names a property
/// there: an object's key in `json!` (`"room": …`), or a call's argument (`p.get("room")`) other
/// than a kind's value (`set("kind", "room")`). Elsewhere (`kind == "room"`, a match on a kind,
/// a list of kinds) it is a kind.
fn names_a_property(s: &[u8], start: usize, end: usize, stack: &[Frame]) -> bool {
    let next = s.get(end..).and_then(|t| t.iter().position(|b| !b.is_ascii_whitespace()).map(|p| end + p));
    if let Some(n) = next {
        if s.get(n) == Some(&b':') && s.get(n + 1) != Some(&b':') {
            return true;
        }
    }
    let Some(f) = stack.last() else { return false };
    let Some(callee) = f.callee.as_deref() else { return false };
    if f.close != b')' || matches!(callee, "Some" | "Ok" | "Err") || TEXT_METHODS.contains(&callee) {
        return false;
    }
    // A comparison inside an argument (`filter(|t| t.kind == "circuit")`).
    let before = s.get(..start).map(|t| String::from_utf8_lossy(t).trim_end().to_string()).unwrap_or_default();
    if before.ends_with("==") || before.ends_with("!=") {
        return false;
    }
    let args = s.get(f.open..end).map(String::from_utf8_lossy).unwrap_or_default();
    !(args.contains("\"kind\"") || args.contains("KIND"))
}

/// The Rust files of a source tree that aren't tests (no `tests` folder, no `test` in the name).
pub fn sources(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if name != "tests" && name != "target" {
                    todo.push(p);
                }
            } else if name.ends_with(".rs") && !name.contains("test") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// The constant's name for a key text.
pub fn const_name<'a>(all: &'a [(&'a str, &'a str)], text: &str) -> Option<&'a str> {
    all.iter().find(|(_, t)| *t == text).map(|(n, _)| *n)
}

/// The source rewritten with the constants: `path` (`key`) at top level, `full` inside inline
/// modules, and `use_line` added when a top-level one is written.
pub fn rewrite(src: &str, hits: &[Hit], all: &[(&str, &str)], full: &str, use_line: &str) -> String {
    if hits.is_empty() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len() + hits.len() * 8);
    let mut at = 0usize;
    let mut top = false;
    for h in hits {
        let Some(name) = const_name(all, &h.text) else { continue };
        out.push_str(src.get(at..h.start).unwrap_or(""));
        if h.nested {
            out.push_str(full);
            out.push_str("::");
        } else {
            out.push_str("key::");
            top = true;
        }
        out.push_str(name);
        at = h.end;
    }
    out.push_str(src.get(at..).unwrap_or(""));
    if top && !out.lines().any(|l| l.trim() == use_line) {
        out = add_use(&out, use_line);
    }
    out
}

/// The source with a `use` line added at top level: before the first top-level `use` (and the
/// attributes on it), else after the file's inner docs and attributes.
fn add_use(src: &str, use_line: &str) -> String {
    let lines: Vec<&str> = src.split_inclusive('\n').collect();
    let first_use = lines.iter().position(|l| l.starts_with("use ") || l.starts_with("pub use ") || l.starts_with("pub(crate) use "));
    let at = match first_use {
        Some(mut p) => {
            while p > 0 && lines.get(p - 1).is_some_and(|l| l.starts_with("#[")) {
                p -= 1;
            }
            p
        }
        None => lines.iter().position(|l| !(l.starts_with("//!") || l.starts_with("#![") || l.trim().is_empty())).unwrap_or(lines.len()),
    };
    let mut out = String::with_capacity(src.len() + use_line.len() + 2);
    for (n, l) in lines.iter().enumerate() {
        if n == at {
            out.push_str(use_line);
            out.push('\n');
            if first_use.is_none() {
                out.push('\n');
            }
        }
        out.push_str(l);
    }
    if at >= lines.len() {
        out.push_str(use_line);
        out.push('\n');
    }
    out
}
