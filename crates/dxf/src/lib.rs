//! A standalone DXF tag reader and writer.
//!
//! DXF is a sequence of (group code, value) pairs. This crate parses ASCII and binary DXF into a
//! flat list of [`Tag`]s, splits them into sections and entities, and writes tags back. Mapping
//! tags to a drawing model is left to the caller. Written from Autodesk's published DXF
//! Reference; depends on nothing else in the workspace.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::io::Write as _;

mod version;
pub use version::Version;

#[derive(Debug, thiserror::Error)]
pub enum DxfError {
    #[error("not a DXF file")]
    NotDxf,
    #[error("line {line}: bad group code `{text}`")]
    BadCode { line: usize, text: String },
    #[error("unexpected end of file")]
    Eof,
    /// More group codes than [`MAX_TAGS`]: `tags` is the count found (or the count read when the
    /// limit was reached), `limit` the maximum.
    #[error("drawing too large: {tags} DXF group codes, more than the {limit} CADaddy reads (set CADADDY_MAX_DXF_TAGS to read more)")]
    TooLarge { tags: usize, limit: usize },
    /// The memory for `tags` group codes couldn't be had: an error, not the process ending.
    #[error("not enough memory to read this drawing's {tags} DXF group codes")]
    OutOfMemory { tags: usize },
}

pub type Result<T> = std::result::Result<T, DxfError>;

pub use smol_str::SmolStr;

/// A typed group value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Text: kept in place up to 23 bytes (names, handles, short text), so a large file's
    /// millions of groups aren't millions of small allocations.
    Str(SmolStr),
    Real(f64),
    Int(i64),
    Bool(bool),
    /// Binary chunk (310–319, 1004) as hex text.
    Hex(String),
}

impl Value {
    pub fn as_str(&self) -> String {
        match self {
            Value::Str(s) => s.to_string(),
            Value::Hex(s) => s.clone(),
            Value::Real(r) => format_real(*r),
            Value::Int(i) => i.to_string(),
            Value::Bool(b) => i64::from(*b).to_string(),
        }
    }
    pub fn as_f64(&self) -> f64 {
        match self {
            Value::Real(r) if r.is_finite() => *r,
            Value::Int(i) => *i as f64,
            Value::Str(s) => s.trim().parse::<f64>().ok().filter(|v| v.is_finite()).unwrap_or(0.0),
            Value::Bool(b) => f64::from(u8::from(*b)),
            _ => 0.0,
        }
    }
    pub fn as_i64(&self) -> i64 {
        match self {
            Value::Int(i) => *i,
            Value::Real(r) if r.is_finite() => *r as i64,
            Value::Str(s) => s.trim().parse::<i64>().unwrap_or_else(|_| s.trim().parse::<f64>().map(|f| f as i64).unwrap_or(0)),
            Value::Bool(b) => i64::from(*b),
            _ => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tag {
    pub code: i32,
    pub value: Value,
}

impl Tag {
    pub fn new(code: i32, value: Value) -> Self {
        Tag { code, value }
    }
    pub fn s(code: i32, v: impl Into<SmolStr>) -> Self {
        Tag { code, value: Value::Str(v.into()) }
    }
    pub fn f(code: i32, v: f64) -> Self {
        Tag { code, value: Value::Real(if v.is_finite() { v } else { 0.0 }) }
    }
    pub fn i(code: i32, v: i64) -> Self {
        Tag { code, value: Value::Int(v) }
    }
    pub fn str(&self) -> String {
        self.value.as_str()
    }
    pub fn f64(&self) -> f64 {
        self.value.as_f64()
    }
    pub fn i64(&self) -> i64 {
        self.value.as_i64()
    }
}

/// The value type for a group code (DXF Reference, "Group Code Value Types").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Str,
    Real,
    Int16,
    Int32,
    Int64,
    Bool,
    Hex,
}

pub fn kind_of(code: i32) -> Kind {
    match code {
        0..=9 => Kind::Str,
        10..=59 => Kind::Real,
        60..=79 => Kind::Int16,
        90..=99 => Kind::Int32,
        100..=109 => Kind::Str,
        110..=149 => Kind::Real,
        160..=169 => Kind::Int64,
        170..=179 => Kind::Int16,
        210..=239 => Kind::Real,
        270..=289 => Kind::Int16,
        290..=299 => Kind::Bool,
        300..=309 => Kind::Str,
        310..=319 => Kind::Hex,
        320..=369 => Kind::Str,
        370..=389 => Kind::Int16,
        390..=399 => Kind::Str,
        400..=409 => Kind::Int16,
        410..=419 => Kind::Str,
        420..=429 => Kind::Int32,
        430..=439 => Kind::Str,
        440..=449 => Kind::Int32,
        450..=459 => Kind::Int32,
        460..=469 => Kind::Real,
        470..=479 => Kind::Str,
        480..=481 => Kind::Str,
        999 => Kind::Str,
        1000..=1003 => Kind::Str,
        1004 => Kind::Hex,
        1005..=1009 => Kind::Str,
        1010..=1059 => Kind::Real,
        1060..=1070 => Kind::Int16,
        1071 => Kind::Int32,
        _ => Kind::Str,
    }
}

fn typed(code: i32, text: &str) -> Value {
    let t = text.trim();
    match kind_of(code) {
        // NaN and infinite values are kept as NaN (they read as 0 through `as_f64`): the DXF reader
        // finds them and says so instead of reading them as 0 unseen.
        Kind::Real => t.parse::<f64>().ok().map(|v| Value::Real(if v.is_finite() { v } else { f64::NAN })).unwrap_or(Value::Real(0.0)),
        Kind::Int16 | Kind::Int32 | Kind::Int64 => {
            t.parse::<i64>().map(Value::Int).unwrap_or_else(|_| Value::Int(t.parse::<f64>().map(|f| f as i64).unwrap_or(0)))
        }
        Kind::Bool => Value::Bool(t.parse::<i64>().unwrap_or(0) != 0),
        Kind::Hex => Value::Hex(t.to_string()),
        Kind::Str => Value::Str(text.trim_end_matches(['\r', '\n']).into()),
    }
}

const BINARY_SENTINEL: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";
/// Most group codes read from one file by default. A `Tag` takes 40 bytes plus its text, so this
/// bounds the tag list to about 4 GB plus text. 50 million rejected large DWGs that converted fine
/// (a 172 MB drawing has 56 million, issue #1948). The file-size limits bound memory too: 512 MB
/// for a DXF opened directly, 1 GB for a DWG's DXF rendition. Set `CADADDY_MAX_DXF_TAGS` to
/// raise or lower it.
pub const MAX_TAGS: usize = 100_000_000;

/// Environment variable overriding [`MAX_TAGS`] (a positive integer).
pub const MAX_TAGS_ENV: &str = "CADADDY_MAX_DXF_TAGS";

/// The group-code limit in effect: the one [`with_max_tags`] set on this thread, else
/// [`MAX_TAGS_ENV`] when set to a positive integer, else [`MAX_TAGS`].
pub fn max_tags() -> usize {
    MAX_TAGS_HERE.get().unwrap_or_else(|| max_tags_from(std::env::var(MAX_TAGS_ENV).ok().as_deref()))
}

thread_local! {
    static MAX_TAGS_HERE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// The limit [`with_max_tags`] set on this thread, if any.
pub fn max_tags_here() -> Option<usize> {
    MAX_TAGS_HERE.get()
}

/// Run `f` with the group-code limit at `limit` on this thread, whatever [`MAX_TAGS_ENV`] says
/// (also for the DXF a DWG converts to): for a host with less memory to spare, or a test that
/// tries a big file small.
pub fn with_max_tags<T>(limit: usize, f: impl FnOnce() -> T) -> T {
    let before = MAX_TAGS_HERE.replace(Some(limit.max(1)));
    let r = f();
    MAX_TAGS_HERE.set(before);
    r
}

fn max_tags_from(v: Option<&str>) -> usize {
    v.and_then(|s| s.trim().replace('_', "").parse::<usize>().ok()).filter(|&n| n > 0).unwrap_or(MAX_TAGS)
}

thread_local! {
    /// `force` on the save or export being run: write a DXF/DWG that CADaddy can't reopen.
    static OVERSIZE_OK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run `f` with writing a file too big for CADaddy to reopen allowed (`allow`) or refused.
pub fn with_oversize_allowed<T>(allow: bool, f: impl FnOnce() -> T) -> T {
    let before = OVERSIZE_OK.replace(allow);
    let r = f();
    OVERSIZE_OK.set(before);
    r
}

/// Whether a write now running may produce a file CADaddy can't reopen ([`with_oversize_allowed`]).
pub fn oversize_allowed() -> bool {
    OVERSIZE_OK.get()
}

mod codepage;
pub use codepage::decode_code_page;

/// A string as a file older than 2007 stores it (DWG or DXF): `bytes` in the code page
/// `code_page` names (Windows-1252 when it is `None` or unknown), with its `\U+XXXX` and
/// `\M+nXXXX` escapes for characters outside that code page resolved.
pub fn decode_text(bytes: &[u8], code_page: Option<&str>) -> String {
    let text = code_page
        .and_then(|p| decode_code_page(bytes, p))
        .unwrap_or_else(|| encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned());
    unescape_unicode(&text).into()
}

/// Parse a DXF file (ASCII or binary).
pub fn parse(bytes: &[u8]) -> Result<Vec<Tag>> {
    parse_with_limit(bytes, max_tags())
}

/// [`parse`] with an explicit group-code limit. For ASCII DXF the limit is checked up front from
/// the line count, before the text is decoded or any tag allocated, so an oversized file fails in
/// milliseconds instead of after it has filled memory.
pub fn parse_with_limit(bytes: &[u8], max_tags: usize) -> Result<Vec<Tag>> {
    if let Some(body) = bytes.strip_prefix(BINARY_SENTINEL) {
        return parse_binary_with_limit(body, max_tags);
    }
    let tags = count_ascii_tags(bytes);
    if tags > max_tags {
        return Err(DxfError::TooLarge { tags, limit: max_tags });
    }
    // Room for them at once, but never more than six bytes a group could fill (a file of blank
    // lines reserves nothing it doesn't hold).
    parse_ascii_with_limit(&codepage::decode_ascii_file(bytes), max_tags, tags.min(bytes.len() / 6))
}

/// How many group codes [`parse`] reads from an ASCII DXF (the count its limit is checked
/// against), without decoding the text or allocating any; `None` for binary DXF, whose groups
/// can't be counted without reading them.
pub fn count_tags(bytes: &[u8]) -> Option<usize> {
    (!bytes.starts_with(BINARY_SENTINEL)).then(|| count_ascii_tags(bytes))
}

/// Nonblank group-code/value pairs of an ASCII DXF, stopping at EOF just as the parser does.
fn count_ascii_tags(bytes: &[u8]) -> usize {
    let mut lines = bytes.split(|&b| b == b'\n');
    let mut tags = 0;
    while let Some(code) = lines.next() {
        let code = code.trim_ascii();
        if code.is_empty() {
            continue;
        }
        let Some(value) = lines.next() else { break };
        tags += 1;
        if code == b"0" && value.trim_ascii() == b"EOF" {
            break;
        }
    }
    tags
}

/// The four hex digits of a `\U+XXXX` escape starting at `chars[i]`, if there is one.
fn escape_at(chars: &[char], i: usize) -> Option<u32> {
    if chars.get(i) != Some(&'\\') || chars.get(i + 1) != Some(&'U') || chars.get(i + 2) != Some(&'+') {
        return None;
    }
    let hex = chars.get(i + 3..i + 7)?;
    if !hex.iter().all(char::is_ascii_hexdigit) {
        return None;
    }
    hex.iter().try_fold(0u32, |acc, c| Some(acc * 16 + c.to_digit(16)?))
}

/// The character of a `\M+nXXXX` escape starting at `chars[i]`, if there is one: `n` names a
/// double-byte code page and `XXXX` is the character's two bytes in hex.
pub fn mif_escape_at(chars: &[char], i: usize) -> Option<char> {
    if chars.get(i) != Some(&'\\') || chars.get(i + 1) != Some(&'M') || chars.get(i + 2) != Some(&'+') {
        return None;
    }
    let enc = codepage::mif_encoding(*chars.get(i + 3)?)?;
    let hex = chars.get(i + 4..i + 8)?;
    if !hex.iter().all(char::is_ascii_hexdigit) {
        return None;
    }
    let code = hex.iter().try_fold(0u16, |acc, c| Some(acc * 16 + u16::try_from(c.to_digit(16)?).ok()?))?;
    let bytes = code.to_be_bytes();
    let text = enc.decode_without_bom_handling_and_without_replacement(&bytes)?;
    let mut it = text.chars();
    it.next().filter(|_| it.next().is_none())
}

/// Unescape the `\U+XXXX` sequences pre-R2007 DXF uses for characters outside the file's code
/// page (four hex digits, one UTF-16 code unit; characters above U+FFFF are a surrogate pair of
/// escapes), and the `\M+nXXXX` sequences for double-byte East Asian characters. Malformed
/// escapes, unpaired surrogates and unknown `\M+` code pages are kept as literal text.
fn unescape_unicode(s: &str) -> SmolStr {
    if !s.contains("\\U+") && !s.contains("\\M+") {
        return SmolStr::new(s);
    }
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        if let Some(ch) = mif_escape_at(&chars, i) {
            out.push(ch);
            i += 8;
            continue;
        }
        if let Some(unit) = escape_at(&chars, i) {
            if let Some(ch) = char::from_u32(unit) {
                out.push(ch);
                i += 7;
                continue;
            }
            if (0xD800..0xDC00).contains(&unit)
                && let Some(low) = escape_at(&chars, i + 7).filter(|u| (0xDC00..0xE000).contains(u))
                && let Some(ch) = char::from_u32(0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00))
            {
                out.push(ch);
                i += 14;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out.into()
}

pub fn parse_ascii(text: &str) -> Result<Vec<Tag>> {
    parse_ascii_with_limit(text, max_tags(), 0)
}

/// [`parse_ascii`] of a file known to hold `expected` group codes. Their list is reserved first,
/// with an allocation that can fail: where the system refuses that much memory, opening the file
/// is an error instead of the end of the app. Growing the list instead could also briefly take
/// half as much again.
#[allow(clippy::while_let_loop)]
fn parse_ascii_with_limit(text: &str, max_tags: usize, expected: usize) -> Result<Vec<Tag>> {
    let mut tags = Vec::new();
    tags.try_reserve_exact(expected.min(max_tags)).map_err(|_| DxfError::OutOfMemory { tags: expected })?;
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines().enumerate();
    loop {
        let Some((ln, code_line)) = lines.next() else { break };
        let ct = code_line.trim();
        if ct.is_empty() {
            continue;
        }
        let code: i32 = ct.parse().map_err(|_| DxfError::BadCode { line: ln + 1, text: ct.chars().take(40).collect() })?;
        let Some((_, val)) = lines.next() else { return Err(DxfError::Eof) };
        let v = typed(code, val);
        let v = match v {
            Value::Str(s) => Value::Str(unescape_unicode(&s)),
            o => o,
        };
        tags.push(Tag { code, value: v });
        if tags.len() > max_tags {
            return Err(DxfError::TooLarge { tags: tags.len(), limit: max_tags });
        }
        if code == 0 && tags.last().is_some_and(|t| t.str() == "EOF") {
            break;
        }
    }
    if tags.is_empty() {
        return Err(DxfError::NotDxf);
    }
    Ok(tags)
}

struct Cur<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.p.checked_add(n).ok_or(DxfError::Eof)?;
        let s = self.b.get(self.p..end).ok_or(DxfError::Eof)?;
        self.p = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(*self.take(1)?.first().ok_or(DxfError::Eof)?)
    }
    fn i16(&mut self) -> Result<i16> {
        let s = self.take(2)?;
        Ok(i16::from_le_bytes([s[0], s[1]]))
    }
    fn i32(&mut self) -> Result<i32> {
        let s = self.take(4)?;
        Ok(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn i64(&mut self) -> Result<i64> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Ok(i64::from_le_bytes(a))
    }
    fn f64(&mut self) -> Result<f64> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Ok(f64::from_le_bytes(a))
    }
    /// The bytes of a zero-terminated string (without the zero), decoded by the caller.
    fn cstr(&mut self) -> Result<&'a [u8]> {
        let start = self.p;
        while self.p < self.b.len() && self.b.get(self.p) != Some(&0) {
            self.p += 1;
        }
        let s = self.b.get(start..self.p).unwrap_or(&[]);
        if self.p >= self.b.len() {
            return Err(DxfError::Eof);
        }
        self.p += 1;
        Ok(s)
    }
}

/// Binary DXF (R13+: 2-byte group codes).
pub fn parse_binary(b: &[u8]) -> Result<Vec<Tag>> {
    parse_binary_with_limit(b, max_tags())
}

fn parse_binary_with_limit(b: &[u8], max_tags: usize) -> Result<Vec<Tag>> {
    let mut c = Cur { b, p: 0 };
    let mut text = codepage::BinaryText::default();
    let mut tags = Vec::new();
    while c.p < b.len() {
        let mut code = i32::from(c.i16()?);
        if code == 255 {
            code = i32::from(c.i16()?);
        }
        let v = match kind_of(code) {
            Kind::Str => Value::Str(unescape_unicode(&text.string(code, c.cstr()?))),
            Kind::Real => Value::Real(c.f64()?),
            Kind::Int16 => Value::Int(i64::from(c.i16()?)),
            Kind::Int32 => Value::Int(i64::from(c.i32()?)),
            Kind::Int64 => Value::Int(c.i64()?),
            Kind::Bool => Value::Bool(c.u8()? != 0),
            Kind::Hex => {
                let n = usize::from(c.u8()?);
                let bytes = c.take(n)?;
                let mut s = String::with_capacity(n * 2);
                for x in bytes {
                    let _ = write!(s, "{x:02X}");
                }
                Value::Hex(s)
            }
        };
        let eof = code == 0 && matches!(&v, Value::Str(s) if s == "EOF");
        tags.push(Tag { code, value: v });
        if tags.len() > max_tags {
            return Err(DxfError::TooLarge { tags: tags.len(), limit: max_tags });
        }
        if eof {
            break;
        }
    }
    if tags.is_empty() {
        return Err(DxfError::NotDxf);
    }
    Ok(tags)
}

/// Format a real the way DXF writers usually do (shortest round-trip, with a decimal point).
pub fn format_real(v: f64) -> String {
    if !v.is_finite() {
        return "0.0".into();
    }
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") { s } else { format!("{s}.0") }
}

/// Write tags as ASCII DXF (CRLF line ends, codes right-aligned to 3 as is conventional).
///
/// The output is pure ASCII: non-ASCII characters in strings are written as `\U+XXXX` escapes,
/// the pre-R2007 convention, so it is correct whatever `$DWGCODEPAGE` the header declares.
pub fn write_ascii(tags: &[Tag]) -> String {
    write_ascii_as(tags, false)
}

/// Write tags as ASCII DXF with text in UTF-8 (`utf8`, the R2007+ convention: non-ASCII
/// characters as they are) or escaped as `\U+XXXX` (older versions, see [`write_ascii`]). Line
/// breaks inside strings become spaces either way.
pub fn write_ascii_as(tags: &[Tag], utf8: bool) -> String {
    let bytes = ascii(tags, if utf8 { Strings::Utf8 } else { Strings::Escaped(None) });
    // Both forms are UTF-8 (the escaped one is ASCII).
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Write tags as pre-R2007 ASCII DXF with text in the code page `code_page` names (a
/// `$DWGCODEPAGE` value such as `ANSI_1252`), as the DXF Reference describes for those versions:
/// a character the code page has is written as its bytes, any other as a `\U+XXXX` escape. A
/// code page CADaddy doesn't know, `ASCII`, and `UTF8`/`UNICODE` (not a pre-2007 code page)
/// give [`write_ascii`]'s pure ASCII output. A string whose code page bytes happen to be valid
/// UTF-8 (`СІ` in ANSI_1251 is D1 B2, U+0472) is written escaped, since readers, ours included,
/// take an ASCII DXF that is valid UTF-8 as UTF-8: every string sits between line breaks, so one
/// string that isn't valid UTF-8 is enough to keep the file from being taken for UTF-8, and the
/// choice can be made string by string while the file is written ([`Encoder::ascii_in`]).
pub fn write_ascii_in(tags: &[Tag], code_page: &str) -> Vec<u8> {
    ascii(tags, Strings::Escaped(codepage::encoder(code_page)))
}

/// How a writer stores string values.
#[derive(Clone, Copy, Debug)]
enum Strings {
    /// As they are (R2007+).
    Utf8,
    /// ASCII as it is, other characters in this code page when it has them, otherwise as
    /// `\U+XXXX` escapes (before R2007).
    Escaped(Option<codepage::Decoder>),
}

impl Strings {
    fn of(utf8: bool) -> Self {
        if utf8 { Strings::Utf8 } else { Strings::Escaped(None) }
    }
}

fn ascii(tags: &[Tag], strings: Strings) -> Vec<u8> {
    let mut out = Vec::with_capacity(tags.len() * 16);
    let mut enc = Encoder::new(false, strings, false);
    for t in tags {
        enc.put(t, &mut out);
    }
    out
}

/// Write tags as binary DXF (DXF Reference, "Binary DXF Files", R13+ layout): the sentinel,
/// then per tag a 2-byte little-endian group code and the value in the binary form of the code's
/// [`Kind`]: a zero-terminated string, an 8-byte real, a 2-, 4- or 8-byte integer, a 1-byte
/// boolean, or a binary chunk (one length byte, then up to 255 bytes; longer data is split into
/// several groups of the same code). Strings are UTF-8 when `utf8` (R2007+), otherwise escaped as
/// in [`write_ascii`]. A tag's value is converted to its code's kind, so a number written as text
/// is stored as a number; a code outside the 16-bit range is skipped.
pub fn write_binary(tags: &[Tag], utf8: bool) -> Vec<u8> {
    binary(tags, Strings::of(utf8), false)
}

/// [`write_binary`] with the line breaks of text kept as they are (strings end at their zero
/// byte, so a break cannot split a record), for a reader that wants the text as it was.
pub fn write_binary_keeping_breaks(tags: &[Tag], utf8: bool) -> Vec<u8> {
    binary(tags, Strings::of(utf8), true)
}

/// Write tags as pre-R2007 binary DXF with text in the code page `code_page` names, as
/// [`write_ascii_in`] does.
pub fn write_binary_in(tags: &[Tag], code_page: &str) -> Vec<u8> {
    binary(tags, Strings::Escaped(codepage::encoder(code_page)), false)
}

fn binary(tags: &[Tag], strings: Strings, keep_breaks: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(BINARY_SENTINEL.len() + tags.len() * 12);
    let mut enc = Encoder::new(true, strings, keep_breaks);
    enc.start(&mut out);
    for t in tags {
        enc.put(t, &mut out);
    }
    out
}

/// Writes groups one at a time, as [`write_ascii_as`], [`write_ascii_in`], [`write_binary`],
/// [`write_binary_keeping_breaks`] and [`write_binary_in`] write a whole list (the same bytes):
/// for a file written while it is made, never held whole.
#[derive(Clone, Debug)]
pub struct Encoder {
    binary: bool,
    strings: Strings,
    keep_breaks: bool,
    started: bool,
    /// Scratch for a value's text.
    text: Vec<u8>,
}

impl Encoder {
    fn new(binary: bool, strings: Strings, keep_breaks: bool) -> Self {
        Encoder { binary, strings, keep_breaks, started: false, text: Vec::new() }
    }

    /// ASCII DXF, text in UTF-8 when `utf8`, else escaped ([`write_ascii_as`]).
    pub fn ascii(utf8: bool) -> Self {
        Self::new(false, Strings::of(utf8), false)
    }

    /// Pre-R2007 ASCII DXF with text in the code page `code_page` names ([`write_ascii_in`]).
    pub fn ascii_in(code_page: &str) -> Self {
        Self::new(false, Strings::Escaped(codepage::encoder(code_page)), false)
    }

    /// Binary DXF ([`write_binary`]; line breaks in text kept when `keep_breaks`).
    pub fn binary(utf8: bool, keep_breaks: bool) -> Self {
        Self::new(true, Strings::of(utf8), keep_breaks)
    }

    /// Pre-R2007 binary DXF with text in the code page `code_page` names ([`write_binary_in`]).
    pub fn binary_in(code_page: &str) -> Self {
        Self::new(true, Strings::Escaped(codepage::encoder(code_page)), false)
    }

    /// The file's start (binary DXF's sentinel) into `out`, once; [`Self::put`] writes it before
    /// the first group if this wasn't called.
    pub fn start(&mut self, out: &mut Vec<u8>) {
        if !self.started {
            self.started = true;
            if self.binary {
                out.extend_from_slice(BINARY_SENTINEL);
            }
        }
    }

    /// The bytes of one group, appended to `out`.
    pub fn put(&mut self, t: &Tag, out: &mut Vec<u8>) {
        self.start(out);
        if self.binary {
            self.put_binary(t, out);
            return;
        }
        let code = t.code.to_string();
        out.extend(std::iter::repeat_n(b' ', 3usize.saturating_sub(code.len())));
        out.extend_from_slice(code.as_bytes());
        out.extend_from_slice(b"\r\n");
        match &t.value {
            Value::Str(s) => {
                self.text.clear();
                push_string(s, self.strings, &mut self.text, false);
                // In an ASCII file, code page bytes that would read as UTF-8 are escaped instead
                // (see `write_ascii_in`); binary DXF reads strings by the header's code page.
                if matches!(self.strings, Strings::Escaped(Some(_))) && !self.text.is_ascii() && std::str::from_utf8(&self.text).is_ok() {
                    self.text.clear();
                    push_string(s, Strings::Escaped(None), &mut self.text, false);
                }
                out.extend_from_slice(&self.text);
            }
            Value::Real(r) => out.extend_from_slice(format_real(*r).as_bytes()),
            Value::Int(i) => out.extend_from_slice(i.to_string().as_bytes()),
            Value::Bool(b) => out.extend_from_slice(if *b { b"1" } else { b"0" }),
            Value::Hex(h) => out.extend_from_slice(h.as_bytes()),
        }
        out.extend_from_slice(b"\r\n");
    }

    fn put_binary(&mut self, t: &Tag, out: &mut Vec<u8>) {
        let Ok(code) = i16::try_from(t.code) else { return };
        let code_bytes = code.to_le_bytes();
        match kind_of(t.code) {
            Kind::Str => {
                out.extend_from_slice(&code_bytes);
                self.text.clear();
                match &t.value {
                    Value::Str(s) => push_string(s, self.strings, &mut self.text, self.keep_breaks),
                    v => push_string(&v.as_str(), self.strings, &mut self.text, self.keep_breaks),
                }
                out.extend(self.text.iter().copied().filter(|&b| b != 0));
                out.push(0);
            }
            Kind::Real => {
                out.extend_from_slice(&code_bytes);
                out.extend_from_slice(&t.value.as_f64().to_le_bytes());
            }
            Kind::Int16 => {
                out.extend_from_slice(&code_bytes);
                let v = t.value.as_i64().clamp(i64::from(i16::MIN), i64::from(i16::MAX));
                out.extend_from_slice(&i16::try_from(v).unwrap_or_default().to_le_bytes());
            }
            Kind::Int32 => {
                out.extend_from_slice(&code_bytes);
                // An unsigned 32-bit value (a true colour, 0xC2RRGGBB) keeps its bits, as AutoCAD
                // stores it; anything else out of range is clamped.
                let v = t.value.as_i64();
                let v = match u32::try_from(v) {
                    Ok(u) => i32::from_le_bytes(u.to_le_bytes()),
                    Err(_) => i32::try_from(v.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or_default(),
                };
                out.extend_from_slice(&v.to_le_bytes());
            }
            Kind::Int64 => {
                out.extend_from_slice(&code_bytes);
                out.extend_from_slice(&t.value.as_i64().to_le_bytes());
            }
            Kind::Bool => {
                out.extend_from_slice(&code_bytes);
                out.push(u8::from(t.value.as_i64() != 0));
            }
            Kind::Hex => {
                let bytes = hex_bytes(&t.value.as_str());
                // An empty chunk is still one group, as in ASCII.
                let mut chunks: Vec<&[u8]> = bytes.chunks(255).collect();
                if chunks.is_empty() {
                    chunks.push(&[]);
                }
                for chunk in chunks {
                    out.extend_from_slice(&code_bytes);
                    out.push(u8::try_from(chunk.len()).unwrap_or(u8::MAX));
                    out.extend_from_slice(chunk);
                }
            }
        }
    }
}

/// The bytes of hex text, two digits each; anything that isn't a pair of hex digits is skipped.
fn hex_bytes(s: &str) -> Vec<u8> {
    let digits: Vec<u8> = s.bytes().filter_map(|b| char::from(b).to_digit(16).and_then(|d| u8::try_from(d).ok())).collect();
    digits.as_chunks::<2>().0.iter().map(|[hi, lo]| (hi << 4) | lo).collect()
}

/// Whether `bytes` are a binary DXF file (they start with the binary sentinel).
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes.starts_with(BINARY_SENTINEL)
}

/// A string value as `strings` stores it. Line breaks become spaces (unless `keep_breaks`).
/// Before R2007 the text is in the `$DWGCODEPAGE` code page: ASCII stays as it is, a character
/// the code page has becomes its bytes, and every other one `\U+XXXX` (a surrogate pair of
/// escapes above U+FFFF). Without a code page the result is ASCII, so it is valid in any code
/// page. In every form a backslash that would start a `\U+` or `\M+` sequence is written as
/// `\U+005C`, so the reader gives back the literal text (#2050). So is a double-byte character
/// whose trail byte is 0x5C (`\`) in that place, such as Shift-JIS `表` or Big5 `許`: CADaddy
/// decodes the code page before it looks for escapes, but a reader that looks first would take
/// that byte and the `U+` after it for one.
fn push_string(s: &str, strings: Strings, out: &mut Vec<u8>, keep_breaks: bool) {
    let chars: Vec<char> = s.chars().collect();
    let escape_at = |j: usize| matches!(chars.get(j), Some('U' | 'M')) && chars.get(j + 1) == Some(&'+');
    for (i, &c) in chars.iter().enumerate() {
        match (c, strings) {
            ('\r' | '\n', _) if !keep_breaks => out.push(b' '),
            ('\\', _) if escape_at(i + 1) => {
                out.extend_from_slice(b"\\U+005C");
            }
            (c, Strings::Utf8) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            (c, _) if c.is_ascii() => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            (c, Strings::Escaped(Some(d))) if code_page_bytes(c, d, escape_at(i + 1), out) => {}
            (c, Strings::Escaped(_)) => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\U+{u:04X}");
                }
            }
        }
    }
}

/// `c` in the code page `d`, if it has it, unless it is a double-byte character whose trail byte
/// is 0x5C and an escape's `U+` or `M+` follows (`before_escape`): see [`push_string`].
fn code_page_bytes(c: char, d: codepage::Decoder, before_escape: bool, out: &mut Vec<u8>) -> bool {
    let start = out.len();
    if !codepage::encode_char(c, d, out) {
        return false;
    }
    if before_escape && out.len() - start > 1 && out.last() == Some(&b'\\') {
        out.truncate(start);
        return false;
    }
    true
}

/// A section: `0 SECTION / 2 NAME ... 0 ENDSEC`.
#[derive(Clone, Debug, Default)]
pub struct Section {
    pub name: String,
    pub tags: Vec<Tag>,
}

/// Split a tag stream into sections.
pub fn sections(tags: &[Tag]) -> Vec<Section> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < tags.len() {
        let is_sec = tags.get(i).is_some_and(|t| t.code == 0 && t.str() == "SECTION");
        if is_sec {
            let name = tags.get(i + 1).filter(|t| t.code == 2).map(Tag::str).unwrap_or_default();
            let start = i + 2;
            let mut j = start;
            while j < tags.len() && !(tags.get(j).is_some_and(|t| t.code == 0 && t.str() == "ENDSEC")) {
                j += 1;
            }
            out.push(Section { name, tags: tags.get(start..j).unwrap_or(&[]).to_vec() });
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// [`sections`], taking the tags instead of copying them: a large file's text is then held once,
/// not twice (reading a 40 MB DXF peaked at four times its loaded size).
///
/// The largest section (a large file's ENTITIES) keeps the list's own memory, the others' groups
/// are moved out of it: the groups are never held twice.
pub fn sections_owned(mut tags: Vec<Tag>) -> Vec<Section> {
    let marker = |t: &Tag, m: &str| t.code == 0 && matches!(&t.value, Value::Str(s) if s == m);
    // Each section: its name, and where its groups start and end.
    let mut spans: Vec<(String, usize, usize)> = Vec::new();
    let mut k = 0;
    while let Some(t) = tags.get(k) {
        if !marker(t, "SECTION") {
            k += 1;
            continue;
        }
        // The tag after SECTION is its name (code 2); like `sections`, it is never a tag of the
        // section even when it isn't one.
        let name = tags.get(k + 1).filter(|n| n.code == 2).map(Tag::str).unwrap_or_default();
        let start = k.saturating_add(2).min(tags.len());
        // A file cut off inside a section keeps what it has, as `sections` does.
        let end = tags.get(start..).and_then(|rest| rest.iter().position(|t| marker(t, "ENDSEC"))).map_or(tags.len(), |p| start + p);
        spans.push((name, start, end));
        k = end.saturating_add(1);
    }
    let largest = spans.iter().enumerate().max_by_key(|(_, s)| s.2 - s.1).map(|(i, _)| i);
    let mut out: Vec<Section> = spans
        .iter()
        .enumerate()
        .map(|(i, (name, a, b))| {
            let tags = match tags.get_mut(*a..*b) {
                Some(part) if Some(i) != largest => part.iter_mut().map(|t| std::mem::replace(t, Tag::i(0, 0))).collect(),
                _ => Vec::new(),
            };
            Section { name: name.clone(), tags }
        })
        .collect();
    if let Some(i) = largest
        && let Some(&(_, a, b)) = spans.get(i)
        && let Some(sec) = out.get_mut(i)
    {
        tags.truncate(b);
        tags.drain(..a);
        sec.tags = tags;
    }
    out
}

/// [`records`], borrowing each record's tags instead of copying them.
pub fn record_slices(tags: &[Tag]) -> Vec<(String, &[Tag])> {
    let mut out: Vec<(String, &[Tag])> = Vec::new();
    let mut start: Option<(String, usize)> = None;
    for (i, t) in tags.iter().enumerate() {
        if t.code == 0 {
            if let Some((k, s)) = start.take() {
                out.push((k, tags.get(s..i).unwrap_or(&[])));
            }
            start = Some((t.str(), i + 1));
        }
    }
    if let Some((k, s)) = start {
        out.push((k, tags.get(s..).unwrap_or(&[])));
    }
    out
}

/// Split a run of tags into records starting at each code-0 tag: (type, tags after the 0).
pub fn records(tags: &[Tag]) -> Vec<(String, Vec<Tag>)> {
    let mut out: Vec<(String, Vec<Tag>)> = Vec::new();
    for t in tags {
        if t.code == 0 {
            out.push((t.str(), Vec::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(t.clone());
        }
    }
    out
}

/// The entity types of the DXF Reference (its ENTITIES section). An entity of another type is
/// another program's custom entity, declared in the file's CLASSES section.
pub const ENTITY_TYPES: &[&str] = &[
    "3DFACE",
    "3DSOLID",
    "ACAD_PROXY_ENTITY",
    "ACAD_TABLE",
    "ARC",
    "ARC_DIMENSION",
    "ATTDEF",
    "ATTRIB",
    "BODY",
    "CAMERA",
    "CIRCLE",
    "DGNUNDERLAY",
    "DIMENSION",
    "DWFUNDERLAY",
    "ELLIPSE",
    "EXTRUDEDSURFACE",
    "GEOPOSITIONMARKER",
    "HATCH",
    "HELIX",
    "IMAGE",
    "INSERT",
    "LARGE_RADIAL_DIMENSION",
    "LEADER",
    "LIGHT",
    "LINE",
    "LOFTEDSURFACE",
    "LWPOLYLINE",
    "MESH",
    "MLINE",
    "MPOLYGON",
    "MTEXT",
    "MULTILEADER",
    "NAVISWORKSMODEL",
    "NURBSURFACE",
    "OLE2FRAME",
    "OLEFRAME",
    "PDFUNDERLAY",
    "PLANESURFACE",
    "POINT",
    "POINTCLOUD",
    "POINTCLOUDEX",
    "POLYLINE",
    "RAY",
    "REGION",
    "REVOLVEDSURFACE",
    "SECTION",
    "SEQEND",
    "SHAPE",
    "SOLID",
    "SPLINE",
    "SUN",
    "SURFACE",
    "SWEPTSURFACE",
    "TABLE",
    "TEXT",
    "TOLERANCE",
    "TRACE",
    "UNDERLAY",
    "VERTEX",
    "VIEWPORT",
    "WIPEOUT",
    "XLINE",
];

/// Whether `name` is one of the DXF Reference's entity types ([`ENTITY_TYPES`]), in any case.
pub fn is_entity_type(name: &str) -> bool {
    ENTITY_TYPES.iter().any(|t| t.eq_ignore_ascii_case(name.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_escape_text_roundtrips() {
        for utf8 in [false, true] {
            for text in ["\\U+00E9", "\\M+183A4F", "a\\nb \\P", "\\\\U+00E9", "\\U+005C"] {
                let tags = vec![Tag::s(8, text)];
                let back = parse_ascii(&write_ascii_as(&tags, utf8)).unwrap();
                assert_eq!(back, tags, "utf8={utf8} {text}");
                let back = parse_binary(&write_binary(&tags, utf8)).unwrap();
                assert_eq!(back[1..], tags[..], "binary utf8={utf8} {text}");
            }
        }
    }

    #[test]
    fn binary_keeps_the_bits_of_an_unsigned_32_bit_value() {
        // A true colour (0xC2RRGGBB) is above i32::MAX: it is stored with the same 32 bits, not clamped.
        let colour = 0xC2AA_4422_i64;
        let back = parse_binary(&write_binary(&[Tag::i(91, colour)], false)).unwrap();
        assert_eq!(back[1].value.as_i64() & 0xFFFF_FFFF, colour);
        // Out of range either way is still clamped.
        let back = parse_binary(&write_binary(&[Tag::i(91, i64::MAX), Tag::i(91, i64::MIN)], false)).unwrap();
        assert_eq!((back[1].value.as_i64(), back[2].value.as_i64()), (i64::from(i32::MAX), i64::from(i32::MIN)));
    }

    #[test]
    fn owned_sections_and_record_slices_match_the_copying_ones() {
        let tags = vec![
            Tag::s(0, "SECTION"),
            Tag::s(2, "HEADER"),
            Tag::s(9, "$ACADVER"),
            Tag::s(1, "AC1032"),
            Tag::s(0, "ENDSEC"),
            Tag::s(0, "SECTION"),
            Tag::s(2, "ENTITIES"),
            Tag::s(0, "LINE"),
            Tag::s(8, "0"),
            Tag::s(0, "CIRCLE"),
            Tag::s(8, "A"),
            Tag::s(0, "ENDSEC"),
            Tag::s(0, "SECTION"),
            Tag::s(2, "OBJECTS"),
            Tag::s(0, "DICTIONARY"),
        ];
        let copied = sections(&tags);
        let owned = sections_owned(tags.clone());
        assert_eq!(owned.len(), copied.len());
        for (a, b) in owned.iter().zip(&copied) {
            assert_eq!((&a.name, &a.tags), (&b.name, &b.tags));
        }
        let ents = &owned[1].tags;
        let slices = record_slices(ents);
        let recs = records(ents);
        assert_eq!(slices.len(), recs.len());
        for ((ka, ta), (kb, tb)) in slices.iter().zip(&recs) {
            assert_eq!((ka, *ta), (kb, tb.as_slice()));
        }
    }

    #[test]
    fn owned_sections_match_copied_ones_on_odd_files() {
        // Groups outside sections, a section without a name (its name slot still skipped), an
        // empty one, ENDSEC in the name slot, and the largest section not the first.
        let tags = vec![
            Tag::s(999, "comment"),
            Tag::s(0, "SECTION"),
            Tag::s(0, "LINE"),
            Tag::s(8, "0"),
            Tag::s(0, "ENDSEC"),
            Tag::s(0, "SECTION"),
            Tag::s(2, "EMPTY"),
            Tag::s(0, "ENDSEC"),
            Tag::s(5, "stray"),
            Tag::s(0, "SECTION"),
            Tag::s(0, "ENDSEC"),
            Tag::s(0, "POINT"),
            Tag::s(0, "ENDSEC"),
            Tag::s(0, "SECTION"),
            Tag::s(2, "ENTITIES"),
            Tag::s(0, "LINE"),
            Tag::s(8, "A"),
            Tag::f(10, 1.0),
            Tag::s(0, "CIRCLE"),
            Tag::s(8, "B"),
            Tag::s(0, "ENDSEC"),
            Tag::s(0, "EOF"),
        ];
        let copied = sections(&tags);
        let owned = sections_owned(tags.clone());
        assert_eq!(owned.len(), copied.len());
        for (a, b) in owned.iter().zip(&copied) {
            assert_eq!((&a.name, &a.tags), (&b.name, &b.tags));
        }
        assert!(sections_owned(Vec::new()).is_empty());
    }

    #[test]
    fn blank_lines_do_not_consume_group_code_limit() {
        let tags = parse_with_limit(b"0\nEOF\n\n\n", 1).expect("one group code should fit a limit of one");
        assert_eq!(tags, vec![Tag::s(0, "EOF")]);
    }

    #[test]
    fn ascii_roundtrip() {
        let tags = vec![
            Tag::s(0, "SECTION"),
            Tag::s(2, "ENTITIES"),
            Tag::s(0, "LINE"),
            Tag::s(8, "0"),
            Tag::f(10, 1.5),
            Tag::f(20, 2.0),
            Tag::i(62, 1),
            Tag::s(0, "ENDSEC"),
            Tag::s(0, "EOF"),
        ];
        let text = write_ascii(&tags);
        let back = parse(text.as_bytes()).unwrap();
        assert_eq!(back, tags);
        let secs = sections(&back);
        assert_eq!(secs.len(), 1);
        assert_eq!(secs[0].name, "ENTITIES");
        let recs = records(&secs[0].tags);
        assert_eq!(recs[0].0, "LINE");
        assert_eq!(recs[0].1.len(), 4);
    }

    #[test]
    fn binary_parse() {
        let mut b = BINARY_SENTINEL.to_vec();
        let push_str = |b: &mut Vec<u8>, code: i16, s: &str| {
            b.extend_from_slice(&code.to_le_bytes());
            b.extend_from_slice(s.as_bytes());
            b.push(0);
        };
        push_str(&mut b, 0, "LINE");
        b.extend_from_slice(&10i16.to_le_bytes());
        b.extend_from_slice(&3.25f64.to_le_bytes());
        b.extend_from_slice(&62i16.to_le_bytes());
        b.extend_from_slice(&5i16.to_le_bytes());
        push_str(&mut b, 0, "EOF");
        let tags = parse(&b).unwrap();
        assert_eq!(tags[1], Tag::f(10, 3.25));
        assert_eq!(tags[2], Tag::i(62, 5));
    }

    #[test]
    fn malformed_inputs() {
        assert!(parse(b"").is_err());
        assert!(parse(b"abc\nxyz\n").is_err());
        assert!(parse(b"0\n").is_err());
        let mut b = BINARY_SENTINEL.to_vec();
        b.extend_from_slice(&10i16.to_le_bytes());
        b.extend_from_slice(&[1, 2, 3]);
        assert!(parse(&b).is_err());
        // Bad numbers become 0 rather than failing.
        let t = parse(b"10\nnotanumber\n0\nEOF\n").unwrap();
        assert_eq!(t[0].f64(), 0.0);
    }

    #[test]
    fn unicode_escapes_and_latin1() {
        let t = parse(b"1\nCaf\\U+00E9\n0\nEOF\n").unwrap();
        assert_eq!(t[0].str(), "Café");
        let t = parse(b"1\nCaf\xe9\n0\nEOF\n").unwrap();
        assert_eq!(t[0].str(), "Café");
    }

    #[test]
    fn surrogate_pair_escapes() {
        let t = parse(b"1\n\\U+D83D\\U+DE00 \\u+56fe\\U+53f7\n0\nEOF\n").unwrap();
        assert_eq!(t[0].str(), "😀 \\u+56fe号");
    }

    #[test]
    fn hostile_escapes_stay_literal() {
        for s in [
            "\\U+",
            "\\U",
            "\\",
            "a\\U+ZZZZ",
            "\\U+12",
            "\\U+D800",
            "\\U+DC00",
            "\\U+D800\\U+0041",
            "\\U+D83D\\U+DE",
            "\\U++123",
            "\\U+-123",
            "x\\U+12\u{e9}4",
        ] {
            let t = parse(format!("1\n{s}\n0\nEOF\n").as_bytes()).unwrap();
            let expect = if s == "\\U+D800\\U+0041" { "\\U+D800A" } else { s };
            assert_eq!(t[0].str(), expect, "{s:?}");
        }
    }

    #[test]
    fn writes_non_ascii_as_escapes() {
        let tags = vec![Tag::s(1, "图号 Ä°ø 😀\r\nend"), Tag::s(1000, "Ø"), Tag::s(0, "EOF")];
        let text = write_ascii(&tags);
        assert!(text.is_ascii());
        assert!(text.contains("\\U+56FE\\U+53F7 \\U+00C4\\U+00B0\\U+00F8 \\U+D83D\\U+DE00  end\r\n"));
        let back = parse(text.as_bytes()).unwrap();
        assert_eq!(back[0].str(), "图号 Ä°ø 😀  end");
        assert_eq!(back[1].str(), "Ø");
    }

    #[test]
    fn binary_strings_unescape() {
        let mut b = BINARY_SENTINEL.to_vec();
        b.extend_from_slice(&1i16.to_le_bytes());
        b.extend_from_slice(b"\\U+56FE\\U+53F7\0");
        b.extend_from_slice(&0i16.to_le_bytes());
        b.extend_from_slice(b"EOF\0");
        assert_eq!(parse(&b).unwrap()[0].str(), "图号");
    }
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    #[test]
    fn tag_limit_defaults_and_env_override() {
        assert_eq!(max_tags_from(None), MAX_TAGS);
        assert_eq!(max_tags_from(Some("")), MAX_TAGS);
        assert_eq!(max_tags_from(Some("0")), MAX_TAGS);
        assert_eq!(max_tags_from(Some("abc")), MAX_TAGS);
        assert_eq!(max_tags_from(Some(" 400_000_000 ")), 400_000_000);
        // Issue #1948: the default must admit a DXF rendition well above 50 million group codes.
        const { assert!(MAX_TAGS >= 100_000_000) };
    }

    #[test]
    fn the_tag_list_is_reserved_once_and_a_refusal_is_an_error() {
        let tags = parse_ascii_with_limit("0\nSECTION\n0\nENDSEC\n0\nEOF\n", MAX_TAGS, 3).unwrap();
        assert_eq!((tags.len(), tags.capacity()), (3, 3));
        let e = parse_ascii_with_limit("0\nEOF\n", usize::MAX, usize::MAX).unwrap_err();
        assert!(matches!(e, DxfError::OutOfMemory { .. }), "{e}");
    }
}
