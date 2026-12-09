//! DWG support through a DXF bridge.
//!
//! DWG files are read with the `acadrust` crate (MPL-2.0, used unmodified as a dependency) and
//! converted to DXF bytes, which CADaddy's own DXF reader maps to its document model; saving
//! goes the other way. Keeping the dependency behind this byte-level API isolates it: nothing
//! else in CADaddy depends on its types. The web build (wasm32) runs the same reader and writer
//! in the page: one thread (the dependency reads sections one at a time there), no child process
//! ([`decode`] and [`encode_named`] convert in place), and the browser's limits ([`Limits::WEB`]).
//!
//! # Guardrails around the third-party decoder
//!
//! The decoder allocates tables and section buffers from sizes a (possibly damaged or hostile)
//! file declares, and once it starts it cannot be interrupted (an allocation failure aborts the
//! process, which `catch_unwind` cannot recover). Because the dependency is used unmodified, this
//! crate guards it from the outside:
//!
//! - Both directions reject oversized input *before* the decoder runs ([`Limits::max_dwg_bytes`]
//!   for DWG→DXF, [`Limits::max_dxf_bytes`] for DXF→DWG from outside), and the DWG→DXF output is
//!   capped while it is written (`CappedWriter`). The DXF CADaddy itself writes from a drawing it
//!   holds, to save that drawing as DWG ([`own_dxf_to_dwg`], [`encode_named`]), is not untrusted
//!   input: no input cap applies to it, so any drawing CADaddy holds can be saved (Q6280: a
//!   1.35 M-object model's 1.6 GB bridge DXF failed every DWG save on the 1 GB cap).
//! - The reader and writer run inside `catch_unwind`, so a decode failure is reported instead of
//!   crashing.
//!
//! These bound the input- and output-size variants. A small file that declares a huge internal
//! table or section can still make the dependency allocate before any size is known, so the app
//! and the CLI run both directions in a child process ([`worker`]): what that kills is the child.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

/// DWG version codes we can write.
pub const VERSIONS: &[(&str, &str)] =
    &[("AC1015", "2000"), ("AC1018", "2004"), ("AC1021", "2007"), ("AC1024", "2010"), ("AC1027", "2013"), ("AC1032", "2018")];

/// True when the bytes look like a DWG file (`AC10xx` magic).
pub fn is_dwg(bytes: &[u8]) -> bool {
    bytes.len() > 6 && bytes.starts_with(b"AC10") && bytes.get(4..6).is_some_and(|v| v.iter().all(u8::is_ascii_digit))
}

/// The DWG version code of a file (e.g. "AC1032").
pub fn version(bytes: &[u8]) -> Option<String> {
    is_dwg(bytes).then(|| String::from_utf8_lossy(bytes.get(0..6).unwrap_or_default()).to_string())
}

/// Size limits for reading a DWG file. DWG is compressed and the DXF text it converts to is
/// several times larger (about 6x in our tests: a 10 MB DWG becomes about 60 MB of DXF), so
/// the limits are generous for real drawings. They exist because a damaged file, or one the reader
/// misreads, can make the DWG reader produce a drawing thousands of times larger than the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Largest DWG file read at all (checked before reading starts).
    pub max_dwg_bytes: usize,
    /// Largest DXF rendition of a DWG (checked while it is written), and the largest DXF from
    /// outside converted to DWG ([`dxf_to_dwg`]). Never applied to CADaddy's own bridge DXF
    /// ([`own_dxf_to_dwg`]).
    pub max_dxf_bytes: usize,
}

impl Limits {
    /// 512 MB of DWG, 1 GB of DXF (more than the DXF reader's group-code limit fills).
    pub const DEFAULT: Limits = Limits { max_dwg_bytes: 512 << 20, max_dxf_bytes: 1 << 30 };

    /// The web build's: no larger a DWG than the browser opens at all (256 MB, the web app's
    /// open limit), and a DXF rendition no larger than the biggest DXF it opens. A wasm32 page has
    /// 4 GB of memory at most, and the file, its rendition, the rendition's group codes and the
    /// drawing are all held at once.
    pub const WEB: Limits = Limits { max_dwg_bytes: 256 << 20, max_dxf_bytes: 256 << 20 };

    /// The limits of this build: [`Self::WEB`] in the browser, else [`Self::DEFAULT`].
    pub const HERE: Limits = if cfg!(target_arch = "wasm32") { Self::WEB } else { Self::DEFAULT };
}

/// What every error for a DWG whose DXF rendition runs past [`Limits::max_dxf_bytes`] says.
const OVER_LIMIT: &str = "of drawing data (the limit)";

/// Whether `error`, from reading a DWG ([`decode`], [`dwg_to_dxf_noted`]), is its DXF rendition
/// running past [`Limits::max_dxf_bytes`] (rather than the file being unreadable).
pub fn is_over_limit(error: &str) -> bool {
    error.contains(OVER_LIMIT)
}

/// What every error for a DWG whose DXF rendition runs past the group limit says
/// ([`decode_capped`]).
const OVER_GROUPS: &str = "DXF group codes (the group limit)";

/// Whether `error`, from reading a DWG with a group limit ([`decode_capped`]), is its DXF
/// rendition holding more group codes than the limit: the conversion stopped there.
pub fn is_over_group_limit(error: &str) -> bool {
    error.contains(OVER_GROUPS)
}

/// Records whose groups the group limit doesn't count ([`decode_capped`]): the reader's later
/// steps may shorten them (CADaddy's kept records come back from XRECORDs of a dictionary; an
/// MTEXT's text is split again), and every other record only gains groups after the conversion,
/// so a rendition over the limit on the rest is over it whatever comes after.
const UNCOUNTED_RECORDS: [&[u8]; 3] = [b"XRECORD", b"DICTIONARY", b"MTEXT"];

/// Counts the groups of DXF text as it is written (codes and values on lines of their own),
/// leaving out those of [`UNCOUNTED_RECORDS`], and notes when they pass `max`.
struct GroupCount {
    max: usize,
    counted: usize,
    /// The next line ends a code (else a value).
    code_line: bool,
    /// The value being read is a record's type (it follows a code 0).
    after_zero: bool,
    /// The current record's groups aren't counted.
    skip: bool,
    /// The current code line, or record type, so far (a few bytes: longer is neither).
    pending: Vec<u8>,
    exceeded: bool,
}

impl GroupCount {
    /// Longest code line or record type kept to compare (longer can't be "0" or a type above).
    const KEEP: usize = 32;

    fn new(max: usize) -> Self {
        GroupCount { max, counted: 0, code_line: true, after_zero: false, skip: false, pending: Vec::new(), exceeded: false }
    }

    /// Count the groups `text` completes; `false` once the count is over `max`.
    fn feed(&mut self, text: &[u8]) -> bool {
        let mut rest = text;
        while !self.exceeded {
            match rest.iter().position(|&c| c == b'\n') {
                Some(i) => {
                    self.part(rest.get(..i).unwrap_or_default());
                    self.line_end();
                    rest = rest.get(i + 1..).unwrap_or_default();
                }
                None => {
                    self.part(rest);
                    break;
                }
            }
        }
        !self.exceeded
    }

    fn part(&mut self, bytes: &[u8]) {
        if (self.code_line || self.after_zero) && self.pending.len() < Self::KEEP {
            let room = Self::KEEP - self.pending.len();
            self.pending.extend_from_slice(bytes.get(..room.min(bytes.len())).unwrap_or_default());
        }
    }

    fn line_end(&mut self) {
        if self.code_line {
            self.after_zero = self.pending.trim_ascii() == b"0";
        } else {
            if self.after_zero {
                let kind = self.pending.trim_ascii();
                self.skip = UNCOUNTED_RECORDS.contains(&kind);
            }
            if !self.skip {
                self.counted = self.counted.saturating_add(1);
                self.exceeded = self.counted > self.max;
            }
            self.after_zero = false;
        }
        self.code_line = !self.code_line;
        self.pending.clear();
    }
}

/// A byte count in megabytes for messages ("9.9 MB", "1024 MB").
fn mb(n: u64) -> String {
    let m = n as f64 / f64::from(1u32 << 20);
    if m >= 100.0 { format!("{m:.0} MB") } else { format!("{m:.1} MB") }
}

/// The reader library's error text in plain words: a file cut short and a missing required part
/// say so, and the library's "returning partial document" wording never reaches the user (nothing
/// opened when this is shown).
fn plain_error(e: &str) -> String {
    let lower = e.to_ascii_lowercase();
    if lower.contains("failed to fill whole buffer") || lower.contains("unexpected end") || lower.contains("header read failed") {
        "the DWG file is cut short (its header is incomplete); nothing could be read".to_string()
    } else if let Some(part) = lower.find("section '").map(|i| &e[i + 9..]).and_then(|r| r.split('\'').next()).filter(|_| lower.contains("not found"))
    {
        let part = part.strip_prefix("AcDb:").unwrap_or(part).to_ascii_lowercase();
        format!("the DWG file is damaged: a required part ({part}) is missing")
    } else {
        e.replace(", returning partial document", "")
    }
}

pub mod salvage;

/// Other applications' entities and their classes through the bridge (proxies).
mod proxy_transport;

mod native {
    use std::io::{Cursor, Write};
    use std::panic::AssertUnwindSafe;

    use super::{Limits, mb};

    /// Read DWG bytes and return an ASCII DXF rendition, within [`Limits::DEFAULT`].
    pub fn dwg_to_dxf(bytes: &[u8]) -> Result<Vec<u8>, String> {
        dwg_to_dxf_with(bytes, Limits::DEFAULT)
    }

    /// [`dwg_to_dxf`] with explicit limits. Both are checked before the expensive step they
    /// guard: the input size before the DWG reader runs, the DXF size while it is written, so a
    /// runaway conversion stops at the limit instead of filling memory first.
    pub fn dwg_to_dxf_with(bytes: &[u8], limits: Limits) -> Result<Vec<u8>, String> {
        dwg_to_dxf_noted(bytes, limits).map(|(dxf, _)| dxf)
    }

    /// [`dwg_to_dxf_with`], also returning notes on what the read left out. The reader runs in
    /// failsafe mode: an object record it can't decode is skipped instead of failing the whole
    /// file, and the notes say how many were skipped and of which types, so a partial read never
    /// passes for a complete one.
    pub fn dwg_to_dxf_noted(bytes: &[u8], limits: Limits) -> Result<(Vec<u8>, Vec<String>), String> {
        dwg_to_dxf_capped(bytes, limits, usize::MAX)
    }

    /// [`dwg_to_dxf_noted`] for a reader that reads at most `max_groups` group codes: the DXF is
    /// counted as it is written, and the conversion stops as soon as it is over (the error says
    /// so, [`super::is_over_group_limit`]), instead of a refusal after the whole file is written
    /// (Q6364). The groups of [`super::UNCOUNTED_RECORDS`] aren't counted, so what stops here is
    /// over the limit whatever the reader does after.
    pub fn dwg_to_dxf_capped(bytes: &[u8], limits: Limits, max_groups: usize) -> Result<(Vec<u8>, Vec<String>), String> {
        if bytes.len() > limits.max_dwg_bytes {
            return Err(format!("DWG: the file is {}, larger than the {} CADaddy opens", mb(bytes.len() as u64), mb(limits.max_dwg_bytes as u64)));
        }
        let read = |bytes: &[u8]| {
            std::panic::catch_unwind(|| {
                acadrust::DwgReader::from_stream_with_options(Cursor::new(bytes), acadrust::DwgReadOptions::failsafe()).read_with_stats()
            })
            .map_err(|_| "the DWG reader failed on this file".to_string())?
            .map_err(|e| format!("DWG: {}", super::plain_error(&e.to_string())))
        };
        // Records read: none when the objects stream itself couldn't be read.
        let records = |o: &acadrust::ReadOutcome| {
            if o.stats.record_stream_read { o.stats.source_records.saturating_sub(o.stats.skipped_source_records) + 1 } else { 0 }
        };
        let mut outcome = read(bytes);
        let mut salvaged = Vec::new();
        // A damaged file (unreadable, or records left out): read what the salvage recovers
        // instead, when that is more ([`crate::salvage`]).
        // Damaged objects in a sound-looking stream (a page whose checksum fails) are read as if
        // sound; the salvage leaves out what its record checksums reject, so it is preferred
        // unless it reads much less.
        let pages_damaged = std::panic::catch_unwind(|| crate::salvage::damaged(bytes)).unwrap_or(false);
        let damaged = pages_damaged || outcome.as_ref().map_or(true, |o| records(o) == 0 || o.stats.skipped_source_records > 0);
        let before = outcome.as_ref().map_or(0, records);
        if damaged
            && let Some(s) = std::panic::catch_unwind(|| crate::salvage::salvage(bytes)).ok().flatten()
            && let Ok(again) = read(&s.bytes)
            && (records(&again) > before || (pages_damaged && records(&again) * 10 >= before * 9))
        {
            outcome = Ok(again);
            salvaged = s.notes;
        }
        let outcome = outcome?;
        // Failsafe skips records, not whole files: when the objects stream itself couldn't be
        // read (a damaged header or section map, or not a DWG at all), nothing was read.
        if !outcome.stats.record_stream_read {
            let why = outcome.stats.diagnostics.first().map(|d| d.message.trim_start_matches("Failsafe: ").to_string());
            return Err(format!("DWG: {}", why.map_or_else(|| "the file's objects couldn't be read".to_string(), |w| super::plain_error(&w))));
        }
        let mut notes = read_notes(&outcome.stats);
        let mut doc = outcome.document;
        // Other applications' registered entities as proxy entities of their class, so the DXF
        // (and a DWG saved from it) keeps them for other programs too. Their DWG-only objects are
        // kept as their stored records below (`keep_dwg_only`), in every version.
        notes.extend(
            guarded(AssertUnwindSafe(|| super::proxy_transport::prepare(&mut doc))).map_err(|_| "the DWG proxy conversion failed".to_string())?,
        );
        notes.extend(keep_dwg_only(&mut doc));
        if !salvaged.is_empty() {
            notes.insert(
                0,
                format!(
                    "DWG: the file is damaged; CADaddy opened what could be read ({}). Objects past the damage are lost: \
                     save under another name to keep the original",
                    salvaged.join("; ")
                ),
            );
        }
        notes.extend(unkept_note(&doc));
        let orphans = guarded(AssertUnwindSafe(|| post_process(&mut doc))).map_err(|_| "the DWG post-processing failed on this file".to_string())?;
        if orphans > 0 {
            let (s, were) = if orphans == 1 { ("", "was") } else { ("s", "were") };
            notes.push(format!("DWG: {orphans} DGN line style component{s} that no line style definition uses {were} left out"));
        }
        let groups = (max_groups < usize::MAX).then(|| super::GroupCount::new(max_groups));
        let mut out = CappedWriter { buf: Vec::new(), limit: limits.max_dxf_bytes, exceeded: false, groups };
        let written = std::panic::catch_unwind(AssertUnwindSafe(|| {
            acadrust::DxfWriter::new(&doc).write_to_writer(&mut out)?;
            // Counted: the MTEXT pass rewrites the text, which isn't counted again.
            out.groups = None;
            mtext_contents(&doc, &mut out)
        }))
        .map_err(|_| "the DWG→DXF conversion failed on this file".to_string())?;
        #[cfg(test)]
        LAST_DXF_BYTES.set(out.buf.len());
        if out.groups.as_ref().is_some_and(|g| g.exceeded) {
            return Err(format!(
                "DWG: converting this {} file produced more than {max_groups} {}; CADaddy stopped there",
                mb(bytes.len() as u64),
                super::OVER_GROUPS
            ));
        }
        if out.exceeded {
            return Err(format!(
                "DWG: converting this {} file produced more than {} {}; \
                 the file is probably damaged, or uses objects the DWG reader misreads",
                mb(bytes.len() as u64),
                mb(limits.max_dxf_bytes as u64),
                super::OVER_LIMIT
            ));
        }
        written.map_err(|e| format!("DWG→DXF: {e}"))?;
        Ok((add_materials(add_header_vars(out.buf, &doc.header), &doc), notes))
    }

    /// acadrust 0.6.6's ASCII writer treats a caret followed by a literal space as already
    /// escaped, and turns line feeds into paragraph codes. Serialize affected MTEXT contents
    /// from the native values instead, using its lossless string writer. All other groups,
    /// including embedded-object data, remain byte-for-byte as the DXF writer emitted them.
    fn mtext_contents(doc: &acadrust::CadDocument, out: &mut CappedWriter) -> acadrust::Result<()> {
        use acadrust::io::dxf::{DxfStreamWriter, DxfTextWriter};
        let contents: std::collections::HashMap<_, _> = doc
            .entities()
            .filter_map(|e| match e {
                acadrust::EntityType::MText(t) if t.value.contains(['^', '\t', '\n']) => Some((t.common.handle.value(), t.value.as_str())),
                _ => None,
            })
            .collect();
        if contents.is_empty() {
            return Ok(());
        }
        let dxf = std::mem::take(&mut out.buf);
        let mut lines = dxf.split_inclusive(|b| *b == b'\n');
        let (mut mtext, mut text, mut written) = (false, None, false);
        while let Some(code) = lines.next() {
            let value = lines.next().ok_or_else(|| std::io::Error::other("incomplete DWG bridge DXF pair"))?;
            match code.trim_ascii() {
                b"0" => {
                    mtext = value.trim_ascii() == b"MTEXT";
                    text = None;
                    written = false;
                }
                b"5" if mtext => {
                    text = std::str::from_utf8(value.trim_ascii()).ok().and_then(|s| u64::from_str_radix(s, 16).ok()).and_then(|h| contents.get(&h));
                }
                b"101" => mtext = false,
                b"1" | b"3" if mtext && text.is_some() => {
                    if let Some(&text) = text
                        && !written
                    {
                        let mut writer = DxfTextWriter::new(&mut *out);
                        if doc.version < acadrust::DxfVersion::AC1021
                            && let Some(encoding) = acadrust::io::dxf::code_page::encoding_from_code_page(&doc.header.code_page)
                        {
                            writer.set_encoding(encoding);
                        }
                        // Each character can expand to two caret-escape characters. Keep
                        // those pairs together and each group within 250 characters.
                        let mut rest = text;
                        while let Some((end, _)) = rest.char_indices().nth(125) {
                            let (chunk, tail) = rest.split_at(end);
                            writer.write_xrecord_string(3, chunk)?;
                            rest = tail;
                        }
                        writer.write_xrecord_string(1, rest)?;
                        written = true;
                    }
                    continue;
                }
                _ => {}
            }
            out.write_all(code)?;
            out.write_all(value)?;
        }
        Ok(())
    }

    #[cfg(test)]
    #[test]
    fn mtext_contents_keeps_other_groups_and_the_output_limit() -> acadrust::Result<()> {
        for version in [acadrust::DxfVersion::AC1015, acadrust::DxfVersion::AC1032] {
            let mut doc = acadrust::CadDocument::new();
            doc.version = version;
            doc.header.code_page = "ANSI_1252".into();
            let mut t = acadrust::MText::with_value("é ^ C", acadrust::Vector3::ZERO);
            t.common.handle = acadrust::Handle::new(0x10);
            doc.add_entity(acadrust::EntityType::MText(Box::new(t)))?;
            // Only the MTEXT's own 1/3 groups change. The embedded object's groups and the
            // following TEXT record must survive byte-for-byte, including their spaces.
            let prefix = b"  0\r\nMTEXT\r\n  5\r\n10\r\n  8\r\n0\r\n";
            let suffix = b"101\r\nEmbedded Object\r\n  1\r\n^ embedded\r\n  3\r\n^ tail\r\n  0\r\nTEXT\r\n  1\r\n^ plain\r\n";
            let raw = [prefix.as_slice(), b"  3\r\nold\r\n  1\r\ntext\r\n", suffix.as_slice()].concat();
            let mut out = CappedWriter { buf: raw.clone(), limit: 4096, exceeded: false, groups: None };
            mtext_contents(&doc, &mut out)?;
            let value: &[u8] = if version == acadrust::DxfVersion::AC1015 { b"\xe9 ^  C" } else { "é ^  C".as_bytes() };
            assert_eq!(out.buf, [prefix.as_slice(), b"  1\r\n", value, b"\r\n", suffix.as_slice()].concat());
            let mut limited = CappedWriter { buf: raw, limit: 1, exceeded: false, groups: None };
            assert!(mtext_contents(&doc, &mut limited).is_err());
            assert!(limited.exceeded);
        }
        Ok(())
    }

    /// Most record types named in the skipped-records note.
    const NOTE_TYPES: usize = 6;

    /// The note on object records a failsafe read skipped: how many, and how many of each type
    /// (most first), or nothing when the read was complete.
    pub(crate) fn read_notes(stats: &acadrust::ReadStats) -> Vec<String> {
        let skipped = stats.skipped_source_records;
        if skipped == 0 {
            return Vec::new();
        }
        let label = |t: Option<&str>| match t.map(str::parse::<i16>) {
            Some(Ok(code)) => type_name(code).map_or_else(|| format!("type {code}"), str::to_string),
            Some(Err(_)) => t.unwrap_or_default().to_string(),
            None => "unknown".to_string(),
        };
        let mut by_type: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for d in stats.diagnostics.iter().filter(|d| d.record_handle.is_some()) {
            *by_type.entry(label(d.record_type.as_deref())).or_default() += 1;
        }
        let mut types: Vec<(String, usize)> = by_type.into_iter().collect();
        types.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut list: Vec<String> = types.iter().take(NOTE_TYPES).map(|(t, n)| format!("{t} × {n}")).collect();
        if types.len() > NOTE_TYPES {
            list.push(format!("{} more types", types.len() - NOTE_TYPES));
        }
        let of = if stats.source_records > 0 { format!(" of {}", stats.source_records) } else { String::new() };
        let records = if skipped == 1 && of.is_empty() { "object record" } else { "object records" };
        let (were, them) = if skipped == 1 { ("was", "it") } else { ("were", "them") };
        let which = if list.is_empty() { String::new() } else { format!(" ({})", list.join(", ")) };
        vec![format!(
            "DWG: {skipped}{of} {records} couldn't be read and {were} left out{which}; \
             saving over the original file would lose {them}"
        )]
    }

    /// The DXF name of a DWG object type code with a fixed number (classes, 500 and up, are
    /// numbered per file).
    fn type_name(code: i16) -> Option<&'static str> {
        Some(match code {
            1 => "TEXT",
            2 => "ATTRIB",
            3 => "ATTDEF",
            4 => "BLOCK",
            5 => "ENDBLK",
            6 => "SEQEND",
            7 => "INSERT",
            8 => "MINSERT",
            10..=14 => "VERTEX",
            15 | 16 | 29 | 30 => "POLYLINE",
            17 => "ARC",
            18 => "CIRCLE",
            19 => "LINE",
            20..=26 => "DIMENSION",
            27 => "POINT",
            28 => "3DFACE",
            31 => "SOLID",
            32 => "TRACE",
            33 => "SHAPE",
            34 => "VIEWPORT",
            35 => "ELLIPSE",
            36 => "SPLINE",
            37 => "REGION",
            38 => "3DSOLID",
            39 => "BODY",
            40 => "RAY",
            41 => "XLINE",
            42 => "DICTIONARY",
            43 => "OLEFRAME",
            44 => "MTEXT",
            45 => "LEADER",
            46 => "TOLERANCE",
            47 => "MLINE",
            48 => "BLOCK_CONTROL",
            49 => "BLOCK_RECORD",
            50 => "LAYER_CONTROL",
            51 => "LAYER",
            52 => "STYLE_CONTROL",
            53 => "STYLE",
            56 => "LTYPE_CONTROL",
            57 => "LTYPE",
            60 => "VIEW_CONTROL",
            61 => "VIEW",
            62 => "UCS_CONTROL",
            63 => "UCS",
            64 => "VPORT_CONTROL",
            65 => "VPORT",
            66 => "APPID_CONTROL",
            67 => "APPID",
            68 => "DIMSTYLE_CONTROL",
            69 => "DIMSTYLE",
            70 => "VX_CONTROL",
            71 => "VX_TABLE_RECORD",
            72 => "GROUP",
            73 => "MLINESTYLE",
            74 => "OLE2FRAME",
            77 => "LWPOLYLINE",
            78 => "HATCH",
            79 => "XRECORD",
            80 => "ACDBPLACEHOLDER",
            82 => "LAYOUT",
            _ => return None,
        })
    }

    /// Merged table cells onto the cells. acadrust 0.6.3 reads a 2010+ (AC1024+) DWG table's
    /// merged cells into the table's `merged_ranges` only, while its DXF writer writes each cell's
    /// own merge groups (173, 175, 176), so without this the merges would be lost. Tables whose
    /// cells already carry merges are left alone. Each range's first cell gets the span; the
    /// cells it covers are marked merged with no span of their own, as CADaddy's DXF writer does.
    fn table_merges(doc: &mut acadrust::CadDocument) {
        table_merges_within(doc, MAX_MERGE_CELLS);
    }

    /// The most table cells [`table_merges`] visits in one document: each range is capped, but
    /// can cover rows × cols cells, so the total is bounded too.
    const MAX_MERGE_CELLS: usize = 1 << 24;

    /// A table cell's own text height only when the file says it overrides the table style's.
    /// acadrust's DXF writer writes a cell style's height (group 140) whenever the cell has a
    /// style record, even a default 0.18 with no override flag, and CADaddy reads a 140 as an
    /// override (#2501). The override is the cell style's TEXT_HEIGHT property flag or the
    /// content's format override bit 128; without either the height is cleared (0 is no
    /// override), so the table style's height applies.
    fn table_cell_heights(doc: &mut acadrust::CadDocument) {
        use acadrust::entities::table::CellStylePropertyFlags;
        const CONTENT_TEXT_HEIGHT: i32 = 128;
        for e in doc.entities_mut() {
            let acadrust::entities::EntityType::Table(t) = e else { continue };
            for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                // The first content's own height (group 144) when its format override sets bit 128.
                // CADaddy keeps one height for the cell's text, so a later content's override
                // must not stand in for the first content's.
                let content_height = cell
                    .contents
                    .first()
                    .filter(|c| c.format_override_flags & CONTENT_TEXT_HEIGHT != 0)
                    .map(|c| c.text_height)
                    .filter(|h| h.is_finite() && *h > 0.0);
                if let Some(h) = content_height {
                    // CADaddy reads only the style's height (group 140), so carry it there.
                    cell.style.get_or_insert_with(acadrust::entities::table::CellStyle::new).text_height = h;
                    continue;
                }
                // A style overrides through its property flags or, in newer files, its override
                // flags; anything else is the writer's default and is cleared.
                if let Some(style) = cell.style.as_mut()
                    && !style.property_flags.contains(CellStylePropertyFlags::TEXT_HEIGHT)
                    && style.override_flags & CellStylePropertyFlags::TEXT_HEIGHT.bits() as i32 == 0
                {
                    style.text_height = 0.0;
                }
            }
        }
    }

    /// The fix-ups made to a document after the DWG read, returning how many orphaned DGN
    /// components were dropped. The document comes from a third-party reader and is hostile.
    fn post_process(doc: &mut acadrust::CadDocument) -> usize {
        super::fail_in_test("post_process");
        names_by_current(doc);
        table_merges(doc);
        table_cell_heights(doc);
        table_style_rows(doc, false);
        keep_sort_handles(doc);
        let orphans = drop_orphaned_dgn_components(doc);
        answer_record_dictionaries(doc);
        orphans
    }

    /// acadrust's DXF writer asks every table record (and block clip) for its extension
    /// dictionary, and for one without any (most block records: every dimension and anonymous
    /// block has one) that question scans every object in the drawing. That is records × objects:
    /// a 500k-object drawing's DWG opened in 62 s, 12 times the 100k time (Q6858). The answers are
    /// worked out here in one pass instead, and each record without a dictionary is given one the
    /// writer finds at once: a handle that is not in the file, which it leaves out as it does any
    /// such handle, so the DXF is the same byte for byte. Records a dictionary names are left to
    /// the writer (it finds theirs). Returns the records answered. The handle allocator is put
    /// back as it was; when it can't be, nothing is done (the writer is slow, not wrong).
    pub(crate) fn answer_record_dictionaries(doc: &mut acadrust::CadDocument) -> usize {
        use acadrust::objects::ObjectType;
        use acadrust::tables::TableEntry;
        use acadrust::types::Handle;
        // The records only: a table's own dictionary is written without the check that leaves
        // out a handle not in the file (and there are ten tables).
        fn entries<T: TableEntry>(t: &acadrust::tables::Table<T>) -> impl Iterator<Item = Handle> + '_ {
            t.iter().map(TableEntry::handle)
        }
        let owned: std::collections::HashSet<Handle> = doc
            .objects
            .iter()
            .filter_map(|(h, o)| match o {
                ObjectType::Dictionary(d) if !h.is_null() => Some(d.owner),
                _ => None,
            })
            .collect();
        let clips = doc.objects.iter().filter(|(_, o)| matches!(o, ObjectType::SpatialFilter(_))).map(|(h, _)| *h);
        let records: Vec<Handle> = entries(&doc.block_records)
            .chain(entries(&doc.layers))
            .chain(entries(&doc.line_types))
            .chain(entries(&doc.text_styles))
            .chain(entries(&doc.dim_styles))
            .chain(entries(&doc.app_ids))
            .chain(entries(&doc.views))
            .chain(entries(&doc.vports))
            .chain(entries(&doc.ucss))
            .chain(entries(&doc.vx_table))
            .filter(|h| !doc.objects.contains_key(h))
            .chain(clips)
            .filter(|h| !h.is_null() && !owned.contains(h) && doc.get_entity(*h).is_none())
            .collect();
        if records.is_empty() {
            return 0;
        }
        // The allocator as it is, set up on a scratch document to be copied back after.
        let (next, seed) = (doc.next_handle(), doc.header.handle_seed);
        let mut was = acadrust::CadDocument::new();
        was.header.handle_seed = next.saturating_sub(1);
        was.allocate_handle();
        // The answers' handles lie far past every handle in the drawing and every one the writer
        // adds (it numbers what it adds from the drawing's highest), so none is ever written.
        let Some(first) = top_handle(doc).max(next).max(seed).checked_add(STAND_IN_GAP) else { return 0 };
        if was.next_handle() != next || first.checked_add(records.len() as u64 + 1).is_none() {
            return 0;
        }
        // With no objects to scan, each answer is a look-up; the dictionary made for it is
        // dropped at once, so only the handle (not in the file) is left behind.
        doc.header.handle_seed = first;
        let objects = std::mem::take(&mut doc.objects);
        let answered = std::panic::catch_unwind(AssertUnwindSafe(|| {
            for &h in &records {
                let made = doc.ensure_extension_dictionary(h);
                doc.objects.remove(&made);
            }
        }));
        doc.objects = objects;
        acadrust::CadDocument::align_added_entity_structure(doc, &was, &[Handle::new(u64::MAX)]);
        doc.header.handle_seed = seed;
        if answered.is_ok() { records.len() } else { 0 }
    }

    /// How far past the drawing's handles [`answer_record_dictionaries`] numbers its answers: more
    /// than the DXF writer ever adds.
    const STAND_IN_GAP: u64 = 1 << 32;

    /// The highest handle in `doc`: its objects, entities (and their attributes), block records'
    /// entities and table entries.
    fn top_handle(doc: &acadrust::CadDocument) -> u64 {
        use acadrust::tables::TableEntry;
        fn top<T: TableEntry>(t: &acadrust::tables::Table<T>) -> u64 {
            t.iter().map(|e| e.handle().value()).fold(t.handle().value(), u64::max)
        }
        let objects = doc.objects.keys().map(|h| h.value());
        let entities = doc.entities().flat_map(|e| {
            let attributes = match e {
                acadrust::EntityType::Insert(i) => i.attributes.iter().map(|a| a.common.handle.value()).collect(),
                _ => Vec::new(),
            };
            std::iter::once(e.common().handle.value()).chain(attributes)
        });
        let owned = doc.block_records.iter().flat_map(|r| r.entity_handles.iter().map(|h| h.value()));
        let tables = [
            top(&doc.block_records),
            top(&doc.layers),
            top(&doc.line_types),
            top(&doc.text_styles),
            top(&doc.dim_styles),
            top(&doc.app_ids),
            top(&doc.views),
            top(&doc.vports),
            top(&doc.ucss),
            top(&doc.vx_table),
        ];
        objects.chain(entities).chain(owned).chain(tables).max().unwrap_or(0)
    }

    /// Runs `f`, turning a panic into an error (the reader and writer are guarded the same way).
    fn guarded<R>(f: impl FnOnce() -> R + std::panic::UnwindSafe) -> Result<R, ()> {
        std::panic::catch_unwind(f).map_err(|_| ())
    }

    /// [`table_merges`] visiting at most `budget` cells in all; a range that would pass it is
    /// left unmerged. Returns the cells visited.
    fn table_merges_within(doc: &mut acadrust::CadDocument, budget: usize) -> usize {
        let mut left = budget;
        for e in doc.entities_mut() {
            let acadrust::entities::EntityType::Table(t) = e else { continue };
            if t.merged_ranges.is_empty() || t.rows.iter().flat_map(|r| &r.cells).any(|c| c.merge_width > 1 || c.merge_height > 1) {
                continue;
            }
            let (rows, cols) = (t.rows.len(), t.columns.len());
            // A real table has at most one merge per cell; more ranges than that come from a
            // damaged file and would only make this rows × cols × ranges.
            let max_ranges = rows.saturating_mul(cols).min(1 << 16);
            for r in t.merged_ranges.iter().take(max_ranges).cloned().collect::<Vec<_>>() {
                // Clamp to the table: the ranges come from the file.
                let (bottom, right) = (r.bottom_row.min(rows.saturating_sub(1)), r.right_col.min(cols.saturating_sub(1)));
                if r.top_row > bottom || r.left_col > right || rows == 0 || cols == 0 || (r.top_row, r.left_col) == (bottom, right) {
                    continue;
                }
                let area = (bottom - r.top_row + 1).saturating_mul(right - r.left_col + 1);
                if area > left {
                    continue;
                }
                left -= area;
                let span = |n: usize| i32::try_from(n + 1).unwrap_or(i32::MAX);
                for (ri, row) in t.rows.iter_mut().enumerate().take(bottom + 1).skip(r.top_row) {
                    for (ci, cell) in row.cells.iter_mut().enumerate().take(right + 1).skip(r.left_col) {
                        cell.merged = 1;
                        let first = (ri, ci) == (r.top_row, r.left_col);
                        cell.merge_width = if first { span(right - r.left_col) } else { 0 };
                        cell.merge_height = if first { span(bottom - r.top_row) } else { 0 };
                    }
                }
            }
        }
        budget - left
    }

    /// Draw-order tables (SORTENTSTABLE) keep the sort handles the file gave them. acadrust's DXF
    /// writer renumbers them past every entity handle, but an entity left out of a table sorts by
    /// its own handle, so after renumbering it would draw below every listed entity (#2410). Giving
    /// the table its codes verbatim makes the writer emit them unchanged.
    fn keep_sort_handles(doc: &mut acadrust::CadDocument) {
        use acadrust::objects::ObjectType;
        let version = doc.version;
        for o in doc.objects.values_mut() {
            let ObjectType::SortEntitiesTable(t) = o else { continue };
            let hex = |h: acadrust::types::Handle| format!("{:X}", h.value());
            let mut codes =
                vec![(5, hex(t.handle)), (330, hex(t.owner_handle)), (100, "AcDbSortentsTable".to_string()), (330, hex(t.block_owner_handle))];
            for e in t.entries() {
                codes.push((331, hex(e.entity_handle)));
                codes.push((5, hex(e.sort_handle)));
            }
            t.raw_dxf_codes = Some(codes);
            t.raw_dxf_version = Some(version);
        }
    }

    /// Table styles' title and header suppression between the two places acadrust 0.6.3 keeps
    /// it. 2010+ (AC1024+) DWG stores it only in the style's flags (title 1, header 2), while
    /// acadrust's DXF reader and writer use the `title_suppressed`/`header_suppressed` fields
    /// (groups 280, 281). `to_flags` copies the fields into the flags before a DWG is written;
    /// otherwise the flags are copied into the fields after one is read. Older versions store
    /// both and are left alone.
    fn table_style_rows(doc: &mut acadrust::CadDocument, to_flags: bool) {
        use acadrust::objects::{ObjectType, TableStyleFlags};
        if doc.version < acadrust::DxfVersion::AC1024 {
            return;
        }
        for o in doc.objects.values_mut() {
            let ObjectType::TableStyle(s) = o else { continue };
            for (bit, suppressed) in
                [(TableStyleFlags::TITLE_SUPPRESSED, &mut s.title_suppressed), (TableStyleFlags::HEADER_SUPPRESSED, &mut s.header_suppressed)]
            {
                if to_flags {
                    s.flags.set(bit, *suppressed);
                } else {
                    *suppressed = s.flags.contains(bit);
                }
            }
        }
    }

    /// The version a proxy record of a DWG of `version` names its format by (Open Design
    /// Specification for .dwg, proxy objects): 19 for R13, 21 for R14, 23 for 2000, 25 for 2004,
    /// 27 for 2007, 29 for 2010, 31 for 2013 and 33 for 2018; `None` for any other version.
    pub(super) fn proxy_dwg_version(version: acadrust::DxfVersion) -> Option<i32> {
        Some(match version.version_code() {
            1012 => 19,
            1014 => 21,
            1015 => 23,
            1018 => 25,
            1021 => 27,
            1024 => 29,
            1027 => 31,
            1032 => 33,
            _ => return None,
        })
    }

    /// The byte offset and the trimmed value of header variable `name` in an ASCII DXF: the value
    /// of the group that follows the `9` group naming it. The file is read as (group code,
    /// value) line pairs, in one pass with no buffering, up to the first `0`/`ENDSEC`, the end
    /// of the HEADER section: a large input without one costs time, not memory (a line index of
    /// a 32 MiB file used 0.8 GB). Lines may end in `\r\n`.
    pub(super) fn header_value<'a>(dxf: &'a [u8], name: &[u8]) -> Option<(usize, &'a [u8])> {
        let mut offset = 0usize;
        let mut lines = dxf.split(|b| *b == b'\n').map(|line| {
            let at = offset.saturating_add(line.len() - line.trim_ascii_start().len());
            offset = offset.saturating_add(line.len()).saturating_add(1);
            (at, line.trim_ascii())
        });
        while let (Some((_, code)), Some((_, value))) = (lines.next(), lines.next()) {
            if code == b"0" && value == b"ENDSEC" {
                return None;
            }
            if code == b"9" && value == name {
                let (_, code) = lines.next()?;
                let (at, value) = lines.next()?;
                return (code != b"0" && code != b"9").then_some((at, value));
            }
        }
        None
    }

    /// The DXF names of an ASCII DXF's CLASS records, in CLASSES order: a proxy's class number
    /// (group 91) is 500 plus its class's place here (DXF Reference, ACAD_PROXY_OBJECT). Empty for
    /// one without a CLASSES section. `None` for a binary DXF, whose classes this doesn't read:
    /// CADaddy writes its bridge DXF as text when the drawing has proxies, and only a binary DXF given to the public
    /// conversion functions comes here.
    pub(super) fn dxf_class_names(dxf: &[u8]) -> Option<Vec<String>> {
        let pairs = super::proxy_transport::text_pairs(dxf)?;
        let mut names = Vec::new();
        let (mut section, mut in_classes, mut in_class) = (false, false, false);
        for pair in pairs {
            let (code, value) = pair?;
            match (code, value.as_str()) {
                (0, "ENDSEC") if in_classes => break,
                (0, "SECTION") => section = true,
                (2, name) if section => {
                    in_classes = name == "CLASSES";
                    section = false;
                }
                (0, kind) if in_classes => {
                    in_class = kind == "CLASS";
                    // Even an unnamed record keeps its place in the source class table.
                    if in_class {
                        names.push(String::new());
                    }
                }
                (1, value) if in_class => {
                    if let Some(last) = names.last_mut() {
                        *last = value.to_string();
                    }
                    in_class = false;
                }
                _ => section = false,
            }
        }
        Some(names)
    }

    /// Proxy objects' and entities' class numbers as the DWG numbers its classes. A DXF proxy
    /// names its class by its place in the DXF's CLASSES (`classes`, from 500), but acadrust's
    /// reader puts its own default classes first and numbers the DXF's after them, so the DXF
    /// number named another class in the DWG: a 2018 drawing's piping proxies became
    /// LARGE_RADIAL_DIMENSION and SECTIONOBJECT, and the ODA File Converter refused the file. A
    /// proxy whose number names no class of the DXF is left out: kept as it is, its number would
    /// name some other class of the DWG, for the same reason.
    ///
    /// Before 2013 (AC1027) acadrust writes only the classes it knows a pre-2013 DWG needs, and a
    /// proxy's class is not one of them: the proxy would name a missing class (the ODA refuses
    /// the file: "No ClassId") or, by its old number, some other class. Such a DWG leaves the
    /// proxies out instead, as it does other programs' data it can't write (`not_saved` reports
    /// the entities). So does a DXF whose classes are unknown (`classes` is `None`, a binary
    /// DXF): its proxies' numbers can't be mapped, and kept as they are they would name the
    /// wrong classes and the ODA would refuse the file. Returns the proxies left out, by DXF type, for
    /// what the DWG writer left out ([`super::Unwritten`]).
    fn proxy_classes(doc: &mut acadrust::CadDocument, classes: Option<&[String]>) -> super::Unwritten {
        let classes = match classes {
            Some(c) if doc.version >= acadrust::DxfVersion::AC1027 => c,
            _ => {
                let entities: Vec<acadrust::Handle> = doc
                    .entities()
                    .filter_map(|e| match e {
                        acadrust::entities::EntityType::Extended(x) if matches!(x.data, acadrust::entities::ExtendedEntityData::Proxy(_)) => {
                            Some(x.common.handle)
                        }
                        _ => None,
                    })
                    .collect();
                let objects: Vec<acadrust::Handle> =
                    doc.objects.iter().filter_map(|(h, o)| matches!(o, acadrust::objects::ObjectType::ProxyObject(_)).then_some(*h)).collect();
                for h in &entities {
                    doc.remove_entity(*h);
                }
                for h in &objects {
                    doc.objects.remove(h);
                }
                return left_out(objects.len(), entities.len());
            }
        };
        // Name matching cannot choose between different source classes with the same name.
        // Count those proxies as unwritten rather than silently changing their class identity.
        let mut unique = std::collections::HashMap::new();
        for name in classes {
            unique.entry(name.to_uppercase()).and_modify(|value| *value = false).or_insert(true);
        }
        let number = |id: i32| -> Option<i32> {
            let name = classes.get(usize::try_from(id.checked_sub(500)?).ok()?)?;
            if unique.get(&name.to_uppercase()) != Some(&true) {
                return None;
            }
            doc.classes.get_by_name(name).map(|c| i32::from(c.class_number))
        };
        let objects: Vec<(acadrust::Handle, Option<i32>)> = doc
            .objects
            .iter()
            .filter_map(|(h, o)| match o {
                acadrust::objects::ObjectType::ProxyObject(p) => Some((*h, number(p.class_id))),
                _ => None,
            })
            .collect();
        let entities: Vec<(acadrust::Handle, Option<i32>)> = doc
            .entities()
            .filter_map(|e| match e {
                acadrust::entities::EntityType::Extended(x) => match &x.data {
                    acadrust::entities::ExtendedEntityData::Proxy(p) => Some((x.common.handle, number(p.class_id))),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let unmapped = |list: &[(acadrust::Handle, Option<i32>)]| list.iter().filter(|(_, n)| n.is_none()).map(|(h, _)| *h).collect::<Vec<_>>();
        let (gone_objects, gone_entities) = (unmapped(&objects), unmapped(&entities));
        for h in &gone_objects {
            doc.objects.remove(h);
        }
        for h in &gone_entities {
            doc.remove_entity(*h);
        }
        let objects = objects.into_iter().filter_map(|(h, n)| Some((h, n?)));
        let entities = entities.into_iter().filter_map(|(h, n)| Some((h, n?)));
        for (h, n) in objects {
            if let Some(acadrust::objects::ObjectType::ProxyObject(p)) = doc.objects.get_mut(&h) {
                p.class_id = n;
            }
        }
        let entities: std::collections::HashMap<acadrust::Handle, i32> = entities.into_iter().collect();
        for e in doc.entities_mut() {
            if let acadrust::entities::EntityType::Extended(x) = e {
                let Some(n) = entities.get(&x.common.handle).copied() else { continue };
                if let acadrust::entities::ExtendedEntityData::Proxy(p) = &mut x.data {
                    p.class_id = n;
                }
            }
        }
        left_out(gone_objects.len(), gone_entities.len())
    }

    /// Proxy objects and entities left out of the DWG, by their DXF types.
    fn left_out(objects: usize, entities: usize) -> super::Unwritten {
        [("ACAD_PROXY_OBJECT", objects), ("ACAD_PROXY_ENTITY", entities)]
            .into_iter()
            .filter(|(_, n)| *n > 0)
            .map(|(t, n)| (t.to_string(), n))
            .collect()
    }

    /// The marker subclass of a record kept as its DWG bytes (`cadaddy_dwgcodec::entities::
    /// RAW_SUBCLASS`, the form CADaddy's own DWG reader keeps undecoded records in; cadaddy-io
    /// tests that the two agree).
    pub const RAW_SUBCLASS: &str = "AcDbCadaddyRawDwg";

    /// Most bytes of one kept record (as CADaddy's own reader caps them).
    const MAX_RAW: usize = 64 << 20;

    /// Other programs' custom entities and objects that came from a DWG and have only their
    /// own DWG encoding (no DXF groups): given the groups of a kept record (`RAW_SUBCLASS`, the
    /// object type when known, the source version, the length and the bytes in 310 groups) so
    /// the DXF written next carries them with their handle, owner and class name. The returned
    /// note lists them by class; they are not editable, and saving writes them back.
    pub(crate) fn keep_dwg_only(doc: &mut acadrust::CadDocument) -> Option<String> {
        let doc_version = doc.dwg_source_version.unwrap_or(doc.version);
        let groups = |data: &[u8], handle_bits: i64, type_code: Option<i64>, version: acadrust::DxfVersion| {
            // From R2010 a record starts with its handle stream's size in bits (a modular char,
            // ODA DWG specification §2.12), which acadrust holds apart from the bytes.
            let mut framed: Vec<u8> = Vec::with_capacity(data.len() + 4);
            if version >= acadrust::DxfVersion::AC1024 {
                let mut n = u64::try_from(handle_bits).unwrap_or(0);
                while n >= 0x80 {
                    framed.push((n & 0x7F) as u8 | 0x80);
                    n >>= 7;
                }
                framed.push(n as u8);
            }
            framed.extend_from_slice(data);
            let data = framed.as_slice();
            let mut g: Vec<(i32, String)> = vec![(100, RAW_SUBCLASS.to_string())];
            if let Some(t) = type_code {
                g.push((70, t.to_string()));
            }
            g.push((1, version.as_str().to_string()));
            g.push((90, data.len().to_string()));
            for chunk in data.chunks(127) {
                g.push((310, chunk.iter().map(|b| format!("{b:02X}")).collect()));
            }
            g
        };
        let mut by_type: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for e in doc.entities_mut() {
            if let acadrust::entities::EntityType::Unknown(u) = e
                && u.raw_dxf_codes.is_none()
                && let Some(data) = u.raw_dwg_data.as_deref().filter(|d| d.len() <= MAX_RAW)
            {
                let t = (u.dwg_type_code > 0).then_some(i64::from(u.dwg_type_code));
                u.raw_dxf_codes = Some(groups(data, u.dwg_handle_bits, t, u.dwg_source_version.unwrap_or(doc_version)));
                *by_type.entry(u.dxf_name.clone()).or_default() += 1;
            }
        }
        for o in doc.objects.values_mut() {
            if let acadrust::objects::ObjectType::Unknown { type_name, raw_dxf_codes, raw_dwg_data, raw_dwg_handle_bits, raw_dwg_version, .. } = o
                && raw_dxf_codes.is_none()
                && let Some(data) = raw_dwg_data.as_deref().filter(|d| d.len() <= MAX_RAW)
            {
                let t = type_name.strip_prefix("DWG_OBJ_").and_then(|n| n.parse::<i64>().ok());
                *raw_dxf_codes = Some(groups(data, *raw_dwg_handle_bits, t, raw_dwg_version.unwrap_or(doc_version)));
                *by_type.entry(type_name.clone()).or_default() += 1;
            }
        }
        let total: usize = by_type.values().sum();
        if total == 0 {
            return None;
        }
        let mut types: Vec<(String, usize)> = by_type.into_iter().collect();
        types.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut list: Vec<String> = types.iter().take(NOTE_TYPES).map(|(t, n)| format!("{t} × {n}")).collect();
        if types.len() > NOTE_TYPES {
            list.push(format!("{} more types", types.len() - NOTE_TYPES));
        }
        Some(format!("DWG: {total} objects of other programs ({}) kept as stored, not editable; saving writes them back", list.join(", ")))
    }

    /// Other programs' custom entities and objects read from a DWG that a DXF can't hold (they
    /// have only their own DWG encoding) and that [`keep_dwg_only`] did not keep (it keeps all
    /// that have their bytes): left out of the drawing, so the note says so, by type.
    pub(crate) fn unkept_note(doc: &acadrust::CadDocument) -> Option<String> {
        let mut by_type: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for e in doc.entities() {
            if let acadrust::entities::EntityType::Unknown(u) = e
                && u.raw_dxf_codes.is_none()
            {
                *by_type.entry(u.dxf_name.clone()).or_default() += 1;
            }
        }
        for o in doc.objects.values() {
            if let acadrust::objects::ObjectType::Unknown { type_name, raw_dxf_codes: None, .. } = o {
                *by_type.entry(type_name.clone()).or_default() += 1;
            }
        }
        let total: usize = by_type.values().sum();
        if total == 0 {
            return None;
        }
        let mut types: Vec<(String, usize)> = by_type.into_iter().collect();
        types.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut list: Vec<String> = types.iter().take(NOTE_TYPES).map(|(t, n)| format!("{t} × {n}")).collect();
        if types.len() > NOTE_TYPES {
            list.push(format!("{} more types", types.len() - NOTE_TYPES));
        }
        let (were, them) = if total == 1 { ("was", "it") } else { ("were", "them") };
        Some(format!(
            "DWG: {total} objects of other programs ({}) exist only in that program's DWG encoding and {were} left out; saving over the original file would lose {them}",
            list.join(", ")
        ))
    }

    /// The handles of a DXF's custom records (other programs' entities and objects, with their
    /// DXF groups) that the DWG writer can't write: CADaddy keeps them another way (cadaddy-io's
    /// `dwg_keep`). Empty when there are none or the DXF can't be read.
    pub fn custom_records(dxf: &[u8]) -> std::collections::HashSet<u64> {
        let data = dxf.to_vec();
        match std::panic::catch_unwind(move || acadrust::DxfReader::from_reader(Cursor::new(data)).and_then(|r| r.read())) {
            Ok(Ok(mut doc)) => {
                if doc.version < MIN_DWG_VERSION {
                    doc.version = MIN_DWG_VERSION;
                }
                keepable(&doc)
            }
            _ => std::collections::HashSet::new(),
        }
    }

    /// The custom records of `doc` (read from a DXF) that acadrust can't write as its DWG version
    /// but have their DXF groups.
    fn keepable(doc: &acadrust::CadDocument) -> std::collections::HashSet<u64> {
        let version = doc.version;
        let mut out = std::collections::HashSet::new();
        for e in doc.entities() {
            if let acadrust::entities::EntityType::Unknown(u) = e
                && u.raw_dxf_codes.is_some()
                && (u.raw_dwg_data.is_none() || u.dwg_source_version.is_some_and(|v| v != version))
            {
                out.insert(u.common.handle.value());
            }
        }
        for (h, o) in &doc.objects {
            if let acadrust::objects::ObjectType::Unknown { raw_dxf_codes: Some(_), raw_dwg_data, raw_dwg_version, .. } = o
                && (raw_dwg_data.is_none() || raw_dwg_version.is_some_and(|v| v != version))
            {
                out.insert(h.value());
            }
        }
        out
    }

    /// acadrust 0.6.5's DWG writer works out each entity's mode (model space, paper space, or
    /// owned by what it names) by searching the block records for its owner, unless the entity
    /// carries the mode. An INSERT's attributes are owned by the INSERT, which no block record
    /// is, so each attribute was a search of every block record: attributes × blocks (Q6858: 166k
    /// attributes in a drawing of 47k blocks, 6 of a 500k-object save's 19 s). The DXF reader
    /// gives the drawing's own entities their mode; this gives the attributes theirs, by the
    /// writer's own rule, so the DWG is the same. Returns the attributes given one.
    pub(crate) fn attribute_entity_modes(doc: &mut acadrust::CadDocument) -> usize {
        let mut modes: std::collections::HashMap<acadrust::Handle, u8> = std::collections::HashMap::new();
        for r in doc.block_records.iter() {
            let name = r.name.to_ascii_uppercase();
            let mode = match name.as_str() {
                "*MODEL_SPACE" => 2,
                "*PAPER_SPACE" => 1,
                _ => 0,
            };
            // The first record with a handle decides, as the writer's search in table order does.
            modes.entry(r.handle).or_insert(mode);
        }
        // Only the INSERTs concerned are touched (changing an entity drops the bytes a DWG read
        // keeps of it).
        let inserts: Vec<acadrust::Handle> = doc
            .entities()
            .filter_map(|e| match e {
                acadrust::EntityType::Insert(i) if i.attributes.iter().any(|a| a.common.entity_mode.is_none()) => Some(i.common.handle),
                _ => None,
            })
            .collect();
        let mut given = 0;
        for h in inserts {
            let mode = modes.get(&h).copied().unwrap_or(0);
            let Some(acadrust::EntityType::Insert(insert)) = doc.get_entity_mut(h) else { continue };
            for a in insert.attributes.iter_mut().filter(|a| a.common.entity_mode.is_none()) {
                a.common.entity_mode = Some(mode);
                given += 1;
            }
        }
        given
    }

    /// The DWG dimension flags byte. Its bit 1 is DXF group 70's bit 32 (ODA DWG specification,
    /// common dimension data), which acadrust keeps no copy of from DXF: it is set here as
    /// CADaddy's DXF writer always sets it (#1094). Bit 0, the opposite of group 70's bit 128,
    /// acadrust 0.6.5 reads and writes itself.
    fn dimension_flags(doc: &mut acadrust::CadDocument) {
        for e in doc.entities_mut() {
            let acadrust::entities::EntityType::Dimension(d) = e else { continue };
            d.base_mut().dwg_flags_byte |= 0x02;
        }
    }

    /// Leave out DGN line style components (`LS*COMPONENT`) that no line style definition uses
    /// (#1482). A drawing that once came from MicroStation can carry hundreds of thousands of
    /// them, orphaned copies piled up by earlier DGN imports and copy-pastes (AutoCAD's PURGE
    /// removes them as orphaned data): in a real 83 MB site plan they were 888,483 of 889,053
    /// components and made its DXF rendition 1.2 GB, over [`Limits::DEFAULT`], so the file
    /// didn't open at all. No definition that was read refers to them (a definition the reader
    /// skipped can't use them either) and CADaddy doesn't draw DGN line styles, so nothing
    /// visible is lost.
    /// Every component a definition reaches (directly, or through compound and point
    /// components) is kept, as are the definitions; dictionary entries that named a dropped
    /// component go with it. Returns how many were left out.
    fn drop_orphaned_dgn_components(doc: &mut acadrust::CadDocument) -> usize {
        use acadrust::objects::{DgnLineStyleData, ObjectType};
        use std::collections::{HashMap, HashSet};
        // Each component's references, and the definitions' root components to start from.
        let mut refs: HashMap<acadrust::Handle, Vec<acadrust::Handle>> = HashMap::new();
        let mut stack: Vec<acadrust::Handle> = Vec::new();
        for (h, o) in &doc.objects {
            let ObjectType::DgnLineStyle(ls) = o else { continue };
            match &ls.data {
                DgnLineStyleData::Definition { root_component, .. } => stack.push(*root_component),
                DgnLineStyleData::Component { component, .. } => {
                    refs.insert(*h, component.references());
                }
                DgnLineStyleData::Registered { .. } => {}
            }
        }
        if refs.is_empty() {
            return 0;
        }
        // Each component is visited once, so cycles and shared subtrees end.
        let mut used: HashSet<acadrust::Handle> = HashSet::new();
        while let Some(h) = stack.pop() {
            if let Some(r) = refs.get(&h)
                && used.insert(h)
            {
                stack.extend(r.iter().copied());
            }
        }
        let orphans: HashSet<acadrust::Handle> = refs.into_keys().filter(|h| !used.contains(h)).collect();
        if orphans.is_empty() {
            return 0;
        }
        doc.objects.retain(|h, _| !orphans.contains(h));
        doc.dgn_ls_components.retain(|h, _| !orphans.contains(h));
        for o in doc.objects.values_mut() {
            let ObjectType::Dictionary(d) = o else { continue };
            if d.entries.iter().any(|(_, e)| orphans.contains(e)) {
                d.entries.retain(|(_, e)| !orphans.contains(e));
                let keys: HashSet<&str> = d.entries.iter().map(|(k, _)| k.as_str()).collect();
                d.hard_owner_entries.retain(|k| keys.contains(k.as_str()));
            }
        }
        orphans.len()
    }

    /// Leave out what acadrust can't write as this DWG version: other programs' custom entities
    /// and objects without raw DWG data of that version. acadrust 0.6.4 refuses the whole file
    /// for one of them (0.6.3 left them out); CADaddy already tells the user which entity types
    /// a DWG doesn't keep (`not_saved`), so the rest of the drawing is written. Returns how many
    /// records of each DXF type were left out, so a save can say so.
    fn drop_unwritable(doc: &mut acadrust::CadDocument) -> super::Unwritten {
        let version = doc.version;
        let mut dropped = super::Unwritten::new();
        let mut count = |name: &str| {
            let n = dropped.entry(name.trim().to_ascii_uppercase()).or_insert(0);
            *n = n.saturating_add(1);
        };
        let unwritable: Vec<acadrust::Handle> = doc
            .entities()
            .filter_map(|e| match e {
                acadrust::entities::EntityType::Unknown(u)
                    if u.raw_dwg_data.is_none() || u.dwg_source_version.is_some_and(|v| v != version) || version == acadrust::DxfVersion::AC1009 =>
                {
                    count(&u.dxf_name);
                    Some(u.common.handle)
                }
                _ => None,
            })
            .collect();
        for h in &unwritable {
            doc.remove_entity(*h);
        }
        let objects: Vec<acadrust::Handle> = doc
            .objects
            .iter()
            .filter_map(|(h, o)| match o {
                acadrust::objects::ObjectType::Unknown { type_name, raw_dwg_data, raw_dwg_version, .. }
                    if raw_dwg_data.is_none() || raw_dwg_version.is_some_and(|v| v != version) || version == acadrust::DxfVersion::AC1009 =>
                {
                    count(type_name);
                    Some(*h)
                }
                _ => None,
            })
            .collect();
        for h in &objects {
            doc.objects.remove(h);
        }
        dropped
    }

    /// Header variables the DWG reader fills in but acadrust's DXF writer (0.6.3) leaves out of
    /// the HEADER section: (name, group code, value).
    fn unwritten_header_vars(h: &acadrust::document::HeaderVariables) -> [(&'static str, i32, String); 7] {
        [
            // DWG holds radians; `$ANGBASE` is in degrees.
            ("$ANGBASE", 50, h.angle_base.to_degrees().to_string()),
            ("$ANGDIR", 70, h.angle_direction.to_string()),
            ("$FILLETRAD", 40, h.fillet_radius.to_string()),
            ("$CHAMFERA", 40, h.chamfer_distance_a.to_string()),
            ("$CHAMFERB", 40, h.chamfer_distance_b.to_string()),
            ("$ELEVATION", 40, h.elevation.to_string()),
            ("$THICKNESS", 40, h.thickness.to_string()),
        ]
    }

    /// Add the [`unwritten_header_vars`] (and HYPERLINKBASE) to the HEADER section of acadrust's DXF text, before its
    /// ENDSEC; a variable the writer already wrote is left alone. Text of another layout than
    /// acadrust's (`  0\r\nSECTION\r\n  2\r\nHEADER\r\n` … `  0\r\nENDSEC\r\n`) is returned unchanged.
    fn add_header_vars(mut dxf: Vec<u8>, h: &acadrust::document::HeaderVariables) -> Vec<u8> {
        const START: &[u8] = b"  0\r\nSECTION\r\n  2\r\nHEADER\r\n";
        const END: &[u8] = b"\r\n  0\r\nENDSEC\r\n";
        if !dxf.starts_with(START) {
            return dxf;
        }
        let Some(end) = dxf.windows(END.len()).position(|w| w == END).map(|p| p + 2) else { return dxf };
        let section = dxf.get(..end).unwrap_or_default();
        let mut add = String::new();
        let written = |name: &str| section.windows(name.len() + 2).any(|w| w.starts_with(name.as_bytes()) && w.ends_with(b"\r\n"));
        for (name, code, value) in unwritten_header_vars(h) {
            if !written(name) && value.parse::<f64>().is_ok_and(f64::is_finite) {
                add.push_str(&format!("  9\r\n{name}\r\n{code:>3}\r\n{value}\r\n"));
            }
        }
        // HYPERLINKBASE, text: when set, on one line.
        let base = h.hyperlink_base.as_str();
        if !written("$HYPERLINKBASE") && !base.is_empty() && !base.contains(['\r', '\n']) {
            add.push_str(&format!("  9\r\n$HYPERLINKBASE\r\n  1\r\n{base}\r\n"));
        }
        dxf.splice(end..end, add.into_bytes());
        dxf
    }

    /// DXF names the current layer, text style, dimension style and linetype; DWG points at them.
    /// acadrust's DXF reader keeps the names and its DWG writer only checks the pointers, so
    /// without this every DWG saved current layer 0 and the Standard styles.
    fn current_by_name(doc: &mut acadrust::CadDocument) {
        let h = &mut doc.header;
        if let Some(l) = doc.layers.get(&h.current_layer_name) {
            h.current_layer_handle = l.handle;
        }
        if let Some(s) = doc.text_styles.get(&h.current_text_style_name) {
            h.current_text_style_handle = s.handle;
        }
        if let Some(s) = doc.dim_styles.get(&h.current_dimstyle_name) {
            h.current_dimstyle_handle = s.handle;
        }
        if let Some(lt) = doc.line_types.get(&h.current_linetype_name) {
            h.current_linetype_handle = lt.handle;
        }
    }

    /// The reverse of [`current_by_name`] for reading: a DWG points at the current layer and
    /// styles, and acadrust's DXF writer writes their names, which its DWG reader leaves as they
    /// were (empty or Standard).
    fn names_by_current(doc: &mut acadrust::CadDocument) {
        let h = &mut doc.header;
        if let Some(l) = doc.layers.iter().find(|l| l.handle == h.current_layer_handle && !h.current_layer_handle.is_null()) {
            h.current_layer_name.clone_from(&l.name);
        }
        if let Some(st) = doc.text_styles.iter().find(|st| st.handle == h.current_text_style_handle && !h.current_text_style_handle.is_null()) {
            h.current_text_style_name.clone_from(&st.name);
        }
        if let Some(st) = doc.dim_styles.iter().find(|st| st.handle == h.current_dimstyle_handle && !h.current_dimstyle_handle.is_null()) {
            h.current_dimstyle_name.clone_from(&st.name);
        }
        if let Some(lt) = doc.line_types.iter().find(|lt| lt.handle == h.current_linetype_handle && !h.current_linetype_handle.is_null()) {
            h.current_linetype_name.clone_from(&lt.name);
        }
    }

    /// The names of the LTYPE records in DXF text (group 2 of each `0 LTYPE`).
    fn dxf_linetype_names(dxf: &[u8]) -> Vec<String> {
        let text = String::from_utf8_lossy(dxf);
        let mut lines = text.lines().map(str::trim);
        let mut names = Vec::new();
        let mut in_ltype = false;
        while let (Some(code), Some(value)) = (lines.next(), lines.next()) {
            match code {
                "0" => in_ltype = value == "LTYPE",
                "2" if in_ltype => {
                    names.push(value.to_string());
                    in_ltype = false;
                }
                _ => {}
            }
            // The LTYPE table is in TABLES: nothing after the entities can add to it.
            if code == "2" && matches!(value, "BLOCKS" | "ENTITIES" | "OBJECTS") {
                break;
            }
        }
        names
    }

    /// acadrust's tables match names regardless of case and start with their own "Continuous",
    /// so a drawing's "CONTINUOUS" (older files spell it so) came back renamed: keep the
    /// drawing's spelling.
    fn keep_linetype_case(doc: &mut acadrust::CadDocument, names: &[String]) {
        for lt in doc.line_types.iter_mut() {
            if let Some(n) = names.iter().find(|n| n.eq_ignore_ascii_case(&lt.name) && **n != lt.name) {
                lt.name.clone_from(n);
            }
        }
    }

    /// The materials a DXF's objects and layers point at (group 347): by entity handle, and by
    /// layer name (upper case). acadrust's DXF reader doesn't read them, its DWG writer writes them.
    fn dxf_materials(dxf: &[u8]) -> (std::collections::HashMap<u64, u64>, std::collections::HashMap<String, u64>) {
        let text = String::from_utf8_lossy(dxf);
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let (mut ents, mut layers) = (std::collections::HashMap::new(), std::collections::HashMap::new());
        let (mut kind, mut handle, mut name, mut in_entity) = ("", None::<u64>, String::new(), false);
        for pair in lines.chunks(2) {
            let [code, value] = pair else { break };
            match *code {
                "0" => {
                    (kind, handle, in_entity) = (value, None, false);
                    name.clear();
                }
                "5" if handle.is_none() => handle = u64::from_str_radix(value, 16).ok(),
                "2" if kind == "LAYER" && name.is_empty() => name = value.to_ascii_uppercase(),
                "100" => in_entity = *value == "AcDbEntity",
                "347" => {
                    let Ok(m) = u64::from_str_radix(value, 16) else { continue };
                    if kind == "LAYER" && !name.is_empty() {
                        layers.insert(name.clone(), m);
                    } else if in_entity && let Some(h) = handle {
                        ents.insert(h, m);
                    }
                }
                _ => {}
            }
        }
        (ents, layers)
    }

    /// Give acadrust's document the materials of the DXF it read ([`dxf_materials`]).
    fn put_materials(doc: &mut acadrust::CadDocument, dxf: &[u8]) {
        let (ents, layers) = dxf_materials(dxf);
        if ents.is_empty() && layers.is_empty() {
            return;
        }
        for e in doc.entities_mut() {
            let c = e.common_mut();
            if let Some(m) = ents.get(&u64::from(c.handle)) {
                c.material_flags = 0b11;
                c.material_handle = Some(acadrust::types::Handle::from(*m));
            }
        }
        for l in doc.layers.iter_mut() {
            if let Some(m) = layers.get(&l.name.to_ascii_uppercase()) {
                l.material = acadrust::types::Handle::from(*m);
            }
        }
    }

    /// The reverse of [`put_materials`] for reading: the materials acadrust read from the DWG
    /// (entities' and layers'), added to its DXF text, whose writer leaves them out.
    fn add_materials(dxf: Vec<u8>, doc: &acadrust::CadDocument) -> Vec<u8> {
        let ents: std::collections::HashMap<u64, u64> = doc
            .entities()
            .filter_map(|e| {
                let c = e.common();
                c.material_handle.filter(|_| c.material_flags == 0b11).map(|m| (u64::from(c.handle), u64::from(m)))
            })
            .collect();
        let layers: std::collections::HashMap<String, u64> =
            doc.layers.iter().filter(|l| u64::from(l.material) != 0).map(|l| (l.name.to_ascii_uppercase(), u64::from(l.material))).collect();
        if ents.is_empty() && layers.is_empty() {
            return dxf;
        }
        let Ok(text) = String::from_utf8(dxf.clone()) else { return dxf };
        let lines: Vec<&str> = text.split("\r\n").collect();
        let mut out = String::with_capacity(text.len() + 64 * (ents.len() + layers.len()));
        let (mut kind, mut handle, mut name) = (String::new(), None::<u64>, String::new());
        let mut i = 0;
        while let (Some(code), Some(value)) = (lines.get(i), lines.get(i + 1)) {
            out.push_str(code);
            out.push_str("\r\n");
            out.push_str(value);
            out.push_str("\r\n");
            match code.trim() {
                "0" => {
                    kind = value.trim().to_string();
                    handle = None;
                    name.clear();
                }
                "5" if handle.is_none() => handle = u64::from_str_radix(value.trim(), 16).ok(),
                "2" if kind == "LAYER" && name.is_empty() => name = value.trim().to_ascii_uppercase(),
                "100" if value.trim() == "AcDbEntity" => {
                    if let Some(m) = handle.and_then(|h| ents.get(&h)) {
                        out.push_str(&format!("347\r\n{m:X}\r\n"));
                    }
                }
                "70" if kind == "LAYER" => {
                    if let Some(m) = layers.get(&name) {
                        out.push_str(&format!("347\r\n{m:X}\r\n"));
                    }
                }
                _ => {}
            }
            i += 2;
        }
        // Whatever is left (an odd last line) as it was.
        for l in lines.get(i..).unwrap_or_default() {
            out.push_str(l);
        }
        out.into_bytes()
    }

    /// Declare the FIELD and FIELDLIST classes when the document has fields. acadrust's DWG
    /// writer leaves out an object whose class the drawing doesn't declare, and a DXF from CADaddy
    /// (or any R2000 DXF) declares none for them: every field was dropped from the DWG and the
    /// texts came back static (tester 0.7.7f: UPDATEFIELD found 0 after reopening the .dwg).
    fn field_classes(doc: &mut acadrust::CadDocument) {
        use acadrust::objects::ObjectType;
        let (fields, lists) = doc
            .objects
            .values()
            .fold((false, false), |(f, l), o| (f || matches!(o, ObjectType::Field(_)), l || matches!(o, ObjectType::FieldList(_))));
        for (has, name, cpp) in [(fields, "FIELD", "AcDbField"), (lists, "FIELDLIST", "AcDbFieldList")] {
            if has && !doc.classes.contains(name) {
                doc.classes.add_or_update(acadrust::classes::DxfClass::new(name, cpp));
            }
        }
    }

    // Test-only: how many bytes of DXF the last conversion on this thread wrote (where it stopped).
    #[cfg(test)]
    thread_local! {
        pub(crate) static LAST_DXF_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// Collects the DXF text and fails the write once it would grow past `limit`, or once its
    /// groups pass the group limit (`groups`, when there is one).
    struct CappedWriter {
        buf: Vec<u8>,
        limit: usize,
        exceeded: bool,
        groups: Option<super::GroupCount>,
    }

    impl Write for CappedWriter {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            // Sticky: once over, every later write fails too.
            if self.exceeded || self.buf.len().saturating_add(b.len()) > self.limit {
                self.exceeded = true;
                return Err(std::io::Error::other("DXF size limit reached"));
            }
            if let Some(g) = self.groups.as_mut()
                && (g.exceeded || !g.feed(b))
            {
                return Err(std::io::Error::other("DXF group limit reached"));
            }
            self.buf.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Oldest DWG version written; older DXF input is written as this version.
    const MIN_DWG_VERSION: acadrust::DxfVersion = acadrust::DxfVersion::AC1018;

    /// Convert DXF bytes into a DWG file of the DXF's version, and at least AutoCAD 2004
    /// (AC1018).
    pub fn dxf_to_dwg(dxf: &[u8]) -> Result<Vec<u8>, String> {
        convert(dxf, None, None, Source::OUTSIDE).map(|(dwg, _)| dwg)
    }

    /// The writer's version for a code from [`super::VERSIONS`] ("AC1032").
    fn dwg_version(version: &str) -> Result<acadrust::DxfVersion, String> {
        Ok(match version.trim().to_ascii_uppercase().as_str() {
            "AC1015" => acadrust::DxfVersion::AC1015,
            "AC1018" => acadrust::DxfVersion::AC1018,
            "AC1021" => acadrust::DxfVersion::AC1021,
            "AC1024" => acadrust::DxfVersion::AC1024,
            "AC1027" => acadrust::DxfVersion::AC1027,
            "AC1032" => acadrust::DxfVersion::AC1032,
            _ => return Err(super::unsupported(version)),
        })
    }

    /// Convert DXF bytes into a DWG file of `version`, a code from [`super::VERSIONS`] ("AC1032"),
    /// whatever version the DXF declares.
    pub fn dxf_to_dwg_as(dxf: &[u8], version: &str) -> Result<Vec<u8>, String> {
        dxf_to_dwg_noted(dxf, version).map(|(dwg, _)| dwg)
    }

    /// [`dxf_to_dwg_as`], also returning what the DWG writer left out: how many records of each
    /// DXF type it can't write (other programs' custom entities and objects that the DWG reader
    /// didn't read from a DWG of this version), empty when the DWG keeps everything.
    pub fn dxf_to_dwg_noted(dxf: &[u8], version: &str) -> Result<(Vec<u8>, super::Unwritten), String> {
        convert(dxf, Some(dwg_version(version)?), None, Source::OUTSIDE)
    }

    /// [`dxf_to_dwg_as`] for DXF of any form (ASCII or binary) whose linetype names the caller
    /// gives (`linetypes`: the LTYPE table's names, as written), so they need not be read back
    /// from the DXF.
    pub fn dxf_to_dwg_named(dxf: &[u8], version: &str, linetypes: &[String]) -> Result<Vec<u8>, String> {
        dxf_to_dwg_named_noted(dxf, version, linetypes).map(|(dwg, _)| dwg)
    }

    /// [`dxf_to_dwg_named`], also returning what the DWG writer left out (as
    /// [`dxf_to_dwg_noted`]).
    pub fn dxf_to_dwg_named_noted(dxf: &[u8], version: &str, linetypes: &[String]) -> Result<(Vec<u8>, super::Unwritten), String> {
        convert(dxf, Some(dwg_version(version)?), Some(linetypes), Source::OUTSIDE)
    }

    /// [`dxf_to_dwg_named`] for the DXF CADaddy itself just wrote from a drawing it holds, to save
    /// that drawing as DWG (the bridge). It is not untrusted input, so the size limit that guards
    /// the converter against DXF from outside ([`Limits::max_dxf_bytes`]) doesn't apply: any
    /// drawing CADaddy holds can be saved, however large its DXF form (whether CADaddy can reopen
    /// the result is the caller's check, on the drawing and the DWG). Errors speak of the DWG
    /// being written, never of the DXF in between, which the user didn't ask for.
    pub fn own_dxf_to_dwg(dxf: &[u8], version: &str, linetypes: &[String]) -> Result<Vec<u8>, String> {
        own_dxf_to_dwg_noted(dxf, version, linetypes).map(|(dwg, _)| dwg)
    }

    /// [`own_dxf_to_dwg`], also returning what the DWG writer left out (as [`dxf_to_dwg_noted`]).
    pub fn own_dxf_to_dwg_noted(dxf: &[u8], version: &str, linetypes: &[String]) -> Result<(Vec<u8>, super::Unwritten), String> {
        convert(dxf, Some(dwg_version(version)?), Some(linetypes), Source::Own)
    }

    /// Where the DXF being converted to DWG comes from.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Source {
        /// A DXF from outside (any caller's bytes), refused over `max_bytes`.
        Outside { max_bytes: usize },
        /// The DXF CADaddy wrote from a drawing it holds ([`own_dxf_to_dwg`]): no input limit.
        Own,
    }

    impl Source {
        /// A DXF from outside, held to [`Limits::DEFAULT`].
        const OUTSIDE: Source = Source::Outside { max_bytes: Limits::DEFAULT.max_dxf_bytes };
    }

    /// `linetypes`: the DXF's linetype names when the caller knows them; otherwise they are read
    /// from the (ASCII) DXF. Also returns how many records of each DXF type the writer left out.
    pub(crate) fn convert(
        dxf: &[u8],
        version: Option<acadrust::DxfVersion>,
        linetypes: Option<&[String]>,
        source: Source,
    ) -> Result<(Vec<u8>, super::Unwritten), String> {
        // Reject a pathologically large DXF from outside before handing it to the third-party
        // decoder, which allocates tables and section buffers from the input's declared sizes and
        // cannot be interrupted once it starts (CWE-789). This bounds the large-input variant; the
        // decoder runs inside `catch_unwind` so a decode failure is reported rather than crashing.
        // CADaddy's own DXF declares only what it holds, so it isn't held to this.
        if let Source::Outside { max_bytes } = source
            && dxf.len() > max_bytes
        {
            return Err(format!("DXF: the input is {}, larger than the {} CADaddy converts to DWG", mb(dxf.len() as u64), mb(max_bytes as u64)));
        }
        let read = |dxf: &[u8]| {
            let data = dxf.to_vec();
            std::panic::catch_unwind(move || acadrust::DxfReader::from_reader(Cursor::new(data)).and_then(|r| r.read()))
                .map_err(|_| "the DXF→DWG conversion failed".to_string())?
                .map_err(|e| match source {
                    Source::Outside { .. } => format!("DXF: {e}"),
                    Source::Own => format!("the DWG writer could not take this drawing ({e})"),
                })
        };
        // The DXF's classes in CLASSES order, by which its proxies name their classes (text DXF
        // only: CADaddy writes its bridge as text when the drawing has proxies).
        let (classes, source_classes) = guarded(AssertUnwindSafe(|| (dxf_class_names(dxf), super::proxy_transport::source_classes(dxf))))
            .map_err(|_| "the DXF proxy class conversion failed".to_string())?;
        let mut doc = read(dxf)?;
        match version {
            Some(v) => doc.version = v,
            // Without a version asked for, write at least AutoCAD 2004 (AC1018) DWG: R2000 DWG
            // has no true colours, transparency, table styles or gradients. The DXF stays R2000;
            // only the DWG is newer.
            None if doc.version < MIN_DWG_VERSION => doc.version = MIN_DWG_VERSION,
            None => {}
        }
        // The fix-ups run on the third-party reader's document, so a panic in one is an error, not a crash.
        let unwritten = guarded(AssertUnwindSafe(|| {
            super::fail_in_test("convert");
            // From 2013 the DWG takes the source classes as they are, duplicates and metadata
            // included; otherwise (before 2013, a binary DXF, classes that can't be written back)
            // proxies are matched to classes by name or left out.
            let restored = match source_classes {
                Some(source) if doc.version >= acadrust::DxfVersion::AC1027 => super::proxy_transport::restore_classes(&mut doc, source),
                _ => None,
            };
            let proxies = match restored {
                Some((objects, entities)) => left_out(objects, entities),
                None => proxy_classes(&mut doc, classes.as_deref()),
            };
            other_layout_owners(&mut doc);
            table_style_rows(&mut doc, true);
            dimension_flags(&mut doc);
            current_by_name(&mut doc);
            match linetypes {
                Some(names) => keep_linetype_case(&mut doc, names),
                None => keep_linetype_case(&mut doc, &dxf_linetype_names(dxf)),
            }
            put_materials(&mut doc, dxf);
            field_classes(&mut doc);
            let mut unwritten = drop_unwritable(&mut doc);
            for (kind, n) in proxies {
                let total = unwritten.entry(kind).or_insert(0);
                *total = total.saturating_add(n);
            }
            add_variable_dictionary(&mut doc);
            attribute_entity_modes(&mut doc);
            unwritten
        }))
        .map_err(|_| "the DXF to DWG conversion failed on this file".to_string())?;
        let dwg = std::panic::catch_unwind(AssertUnwindSafe(|| acadrust::DwgWriter::write_to_vec(&doc)))
            .map_err(|_| "the DWG writer failed on this drawing".to_string())?
            .map_err(|e| format!("DWG write: {e}"))?;
        Ok((dwg, unwritten))
    }

    /// AutoCAD's entry name for the drawing variables dictionary (the DXF Reference calls it the
    /// ACDBVARIABLEDICTIONARY; dictionary keys are case-insensitive).
    const VARIABLE_DICTIONARY: &str = "AcDbVariableDictionary";

    /// A style or scale name, or `default` when the drawing has none.
    fn name_or_default(name: &str, default: &str) -> String {
        let name = name.trim();
        if name.is_empty() { default.to_string() } else { name.to_string() }
    }

    /// A drawing variable's value as text, or `default` when the header holds a value the
    /// variable doesn't accept (a hostile file can put any integer in it).
    fn variable_value(value: i16, valid: &[i16], default: i16) -> String {
        if valid.contains(&value) { value.to_string() } else { default.to_string() }
    }

    /// Add the drawing variables dictionary AutoCAD always writes into the named object
    /// dictionary, with the variables it keeps there, when the drawing has none (#1813).
    /// Vectric Aspire 10.5 reads a 2004 (AC1018) DWG without it as empty ("No data was imported
    /// from the DXF / DWG file"), though it reads the same drawing as DXF — which has no such
    /// dictionary either, as CADaddy's and ezdxf's writers don't make one. AutoCAD's AC1032 DWGs
    /// read there without it, so newer output is left as it was, and a dictionary the drawing
    /// does have keeps its own entries and values.
    fn add_variable_dictionary(doc: &mut acadrust::CadDocument) {
        use acadrust::objects::{Dictionary, DictionaryVariable, ObjectType};
        if doc.version >= acadrust::DxfVersion::AC1032 {
            return;
        }
        let root_handle = doc.header.named_objects_dict_handle;
        match doc.objects.get(&root_handle) {
            Some(ObjectType::Dictionary(root)) => {
                if root.get(VARIABLE_DICTIONARY).is_some() {
                    return;
                }
            }
            _ => return,
        }
        // The variables AutoCAD writes for a drawing with default styles and a 1:1 annotation
        // scale. DIMASSOC and HIDETEXT keep the drawing's own header values; LAYEREVAL and
        // LAYERNOTIFY have no DXF header variable.
        let variables = [
            ("CMLEADERSTYLE", name_or_default(&doc.header.current_mleader_style_name, "Standard")),
            ("CTABLESTYLE", name_or_default(&doc.header.current_table_style_name, "Standard")),
            ("CANNOSCALE", name_or_default(&doc.header.current_annotation_scale, "1:1")),
            ("DIMASSOC", variable_value(doc.header.dimension_associativity, &[0, 1, 2], 2)),
            ("HIDETEXT", variable_value(doc.header.hide_text, &[0, 1], 1)),
            ("LAYEREVAL", "0".to_string()),
            ("LAYERNOTIFY", "0".to_string()),
        ];
        let dictionary_handle = doc.allocate_handle();
        let mut dictionary = Dictionary::new();
        dictionary.handle = dictionary_handle;
        dictionary.owner = root_handle;
        for (name, value) in variables {
            let handle = doc.allocate_handle();
            let mut variable = DictionaryVariable::new(name, &value);
            variable.handle = handle;
            variable.owner_handle = dictionary_handle;
            dictionary.add_entry(name, handle);
            doc.objects.insert(handle, ObjectType::DictionaryVariable(variable));
        }
        doc.objects.insert(dictionary_handle, ObjectType::Dictionary(dictionary));
        if let Some(ObjectType::Dictionary(root)) = doc.objects.get_mut(&root_handle) {
            root.add_entry(VARIABLE_DICTIONARY, dictionary_handle);
        }
    }

    /// Entities of a layout other than the one in `*Paper_Space` are written owned by their block
    /// (entity mode 0, with its handle). acadrust writes every paper-space entity with mode 1,
    /// "paper space", which AutoCAD reads as the `*Paper_Space` block's: everything drawn on a
    /// second layout landed on the first one, and the second stayed empty (#1057).
    fn other_layout_owners(doc: &mut acadrust::CadDocument) {
        let others: std::collections::HashSet<acadrust::Handle> = doc
            .block_records
            .iter()
            .filter(|br| {
                let n = br.name.to_ascii_uppercase();
                n.len() > 12 && n.starts_with("*PAPER_SPACE") && n[12..].bytes().all(|b| b.is_ascii_digit())
            })
            .map(|br| br.handle)
            .collect();
        if others.is_empty() {
            return;
        }
        for e in doc.entities_mut() {
            let c = e.common_mut();
            if others.contains(&c.owner_handle) {
                c.entity_mode = Some(0);
            }
        }
    }

    #[cfg(test)]
    mod post_tests {
        use super::*;
        use acadrust::entities::{CellRange, EntityType, Table};

        fn doc_with_table(rows: usize, cols: usize, ranges: usize) -> acadrust::CadDocument {
            let mut t = Table::new(acadrust::types::Vector3::new(0.0, 0.0, 0.0), rows, cols);
            t.merged_ranges = (0..ranges).map(|_| CellRange::new(0, 0, rows - 1, cols - 1)).collect();
            let mut doc = acadrust::CadDocument::new();
            assert!(doc.add_entity(EntityType::Table(Box::new(t))).is_ok());
            doc
        }

        /// Overlapping whole-table ranges can't make the merge pass visit more than its budget (#1934).
        #[test]
        fn merge_work_is_bounded_by_the_cell_budget() {
            let mut doc = doc_with_table(10, 10, 50);
            assert_eq!(table_merges_within(&mut doc, 250), 200, "two whole-table ranges fit, the rest are skipped");
            let mut doc = doc_with_table(10, 10, 1);
            assert_eq!(table_merges_within(&mut doc, usize::MAX), 100);
        }

        /// A height marked only in the style's override flags (as newer files store it) is kept,
        /// and the same height with no flag at all is cleared (review on #2588). Tested on the
        /// read document because acadrust's DWG writer doesn't write the override flags.
        #[test]
        fn a_style_override_flag_keeps_the_cell_height() {
            use acadrust::entities::table::{CellStyle, CellStylePropertyFlags};
            let height = |override_flags: i32| {
                let mut doc = doc_with_table(1, 1, 0);
                for e in doc.entities_mut() {
                    if let EntityType::Table(t) = e {
                        for cell in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                            let mut s = CellStyle::new();
                            s.text_height = 0.5;
                            s.override_flags = override_flags;
                            cell.style = Some(s);
                        }
                    }
                }
                table_cell_heights(&mut doc);
                doc.entities().find_map(|e| match e {
                    EntityType::Table(t) => t.rows.first()?.cells.first()?.style.as_ref().map(|s| s.text_height),
                    _ => None,
                })
            };
            assert_eq!(height(CellStylePropertyFlags::TEXT_HEIGHT.bits() as i32), Some(0.5));
            assert_eq!(height(0), Some(0.0));
        }

        /// A panic in the post-read fix-ups is an error, not a crash (#1934).
        #[test]
        fn a_panic_in_post_processing_is_an_error() {
            #[allow(clippy::panic)]
            let r = guarded(AssertUnwindSafe(|| -> usize { panic!("boom") }));
            assert!(r.is_err());
            assert_eq!(guarded(|| 3), Ok(3));
        }
    }
}

pub use native::{
    custom_records, dwg_to_dxf, dwg_to_dxf_capped, dwg_to_dxf_noted, dwg_to_dxf_with, dxf_to_dwg, dxf_to_dwg_as, dxf_to_dwg_named,
    dxf_to_dwg_named_noted, dxf_to_dwg_noted, own_dxf_to_dwg, own_dxf_to_dwg_noted,
};

/// What saving as DWG left out: how many records of each DXF type (upper case) the DWG writer
/// can't write.
pub type Unwritten = std::collections::BTreeMap<String, usize>;

/// The bridge in a child process, so a decoder that dies ends one open or save, not the app.
#[cfg(not(target_arch = "wasm32"))]
pub mod worker;
#[cfg(not(target_arch = "wasm32"))]
pub use worker::{WORKER_ARG, crash_worker_for_test, decode, decode_capped, encode_named, serve_if_asked, use_own_worker, use_worker};

/// There's no worker in the web build: a page can't start a process, so [`decode`] and
/// [`encode_named`] convert in place.
#[cfg(target_arch = "wasm32")]
pub const WORKER_ARG: &str = "--dwg-worker";
#[cfg(target_arch = "wasm32")]
pub fn serve_if_asked() -> Option<i32> {
    None
}
#[cfg(target_arch = "wasm32")]
pub fn use_own_worker() {}
#[cfg(target_arch = "wasm32")]
pub fn decode(bytes: &[u8], limits: Limits) -> Result<(Vec<u8>, Vec<String>), String> {
    dwg_to_dxf_noted(bytes, limits)
}
#[cfg(target_arch = "wasm32")]
pub fn decode_capped(bytes: &[u8], limits: Limits, max_groups: usize) -> Result<(Vec<u8>, Vec<String>), String> {
    dwg_to_dxf_capped(bytes, limits, max_groups)
}
#[cfg(target_arch = "wasm32")]
pub fn encode_named(dxf: &[u8], version: &str, linetypes: &[String]) -> Result<Vec<u8>, String> {
    own_dxf_to_dwg(dxf, version, linetypes)
}

// Test-only: the stage ("post_process" or "convert") whose guard the current test checks. The
// stage then panics on entry, so a test through the public API shows whether it is guarded.
#[cfg(test)]
thread_local! {
    static PANIC_IN: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// Panics when a test asked for `stage` to fail (see [`PANIC_IN`]); does nothing otherwise.
#[allow(clippy::panic)]
fn fail_in_test(_stage: &str) {
    #[cfg(test)]
    if PANIC_IN.with(|p| p.get()) == Some(_stage) {
        panic!("test-forced panic in {_stage}");
    }
}

/// The error for a DWG version CADaddy can't write.
fn unsupported(version: &str) -> String {
    let list: Vec<&str> = VERSIONS.iter().map(|(_, year)| *year).collect();
    format!("DWG version `{version}` can't be written (CADaddy writes {})", list.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q6364: the group count reads lines however the text is cut into writes, and leaves out the
    /// records the reader may shorten after the conversion (kept XRECORDs, their dictionary, MTEXT).
    #[test]
    fn the_group_count_reads_lines_cut_anywhere_and_leaves_out_records_shortened_later() {
        let text: &[u8] = b"  0\r\nLINE\r\n  8\r\n0\r\n  0\r\nXRECORD\r\n  1\r\nx\r\n  1\r\ny\r\n  0\r\nDICTIONARY\r\n  3\r\nk\r\n  0\r\nMTEXT\r\n  1\r\n0\r\n  0\r\nCIRCLE\r\n 40\r\n1\r\n  0\r\nEOF\r\n";
        // LINE 2, CIRCLE 2, EOF 1; XRECORD 3, DICTIONARY 2, MTEXT 2 left out.
        for cut in 0..=text.len() {
            let (a, b) = text.split_at(cut);
            let mut g = GroupCount::new(usize::MAX);
            assert!(g.feed(a) && g.feed(b));
            assert_eq!(g.counted, 5, "cut at {cut}");
        }
        let mut g = GroupCount::new(5);
        assert!(text.iter().all(|c| g.feed(&[*c])));
        let mut g = GroupCount::new(4);
        assert!(!text.iter().all(|c| g.feed(&[*c])) && g.exceeded);
        // A runaway line is never held whole.
        let mut g = GroupCount::new(usize::MAX);
        assert!(g.feed(&vec![b'7'; 1 << 16]) && g.pending.len() <= GroupCount::KEEP);
    }

    /// Q6364: a DWG whose DXF rendition is over a reader's group limit is refused as soon as the
    /// conversion passes it, not after the whole file is written; within the limit the DXF is the
    /// same as without one.
    #[test]
    fn a_conversion_over_the_group_limit_stops_there() {
        let mut dxf = String::from("0\nSECTION\n2\nENTITIES\n");
        for i in 0..3000 {
            dxf.push_str(&format!("0\nLINE\n8\n0\n10\n{i}\n20\n0\n11\n{}\n21\n5\n", i + 1));
        }
        dxf.push_str("0\nENDSEC\n0\nEOF\n");
        let dwg = dxf_to_dwg(dxf.as_bytes()).unwrap();
        let (full, _) = dwg_to_dxf_noted(&dwg, Limits::DEFAULT).unwrap();
        let written = native::LAST_DXF_BYTES.get();
        let groups = full.iter().filter(|&&c| c == b'\n').count() / 2;
        assert!(groups > 3000 * 10, "{groups}");
        assert_eq!(dwg_to_dxf_capped(&dwg, Limits::DEFAULT, groups).unwrap().0, full);
        let e = dwg_to_dxf_capped(&dwg, Limits::DEFAULT, groups / 4).unwrap_err();
        assert!(is_over_group_limit(&e) && !is_over_limit(&e) && e.contains(&format!("more than {}", groups / 4)), "{e}");
        let stopped = native::LAST_DXF_BYTES.get();
        assert!(stopped < written / 2, "stopped after {stopped} of {written} bytes");
    }

    #[test]
    fn other_programs_dwg_only_objects_are_noted() {
        let mut doc = acadrust::CadDocument::new();
        assert_eq!(native::unkept_note(&doc), None);
        for i in 0..2u64 {
            let h = acadrust::Handle::from(0x900 + i);
            doc.objects.insert(
                h,
                acadrust::objects::ObjectType::Unknown {
                    type_name: "ACME_WIDGET".into(),
                    handle: h,
                    owner: acadrust::Handle::from(0xCu64),
                    raw_dxf_codes: None,
                    raw_dwg_data: Some(vec![1, 2, 3]),
                    raw_dwg_handle_bits: 0,
                    raw_dwg_version: None,
                },
            );
        }
        let note = native::unkept_note(&doc).unwrap();
        assert!(note.starts_with("DWG: 2 objects of other programs (ACME_WIDGET × 2)") && note.contains("would lose them"), "{note}");
    }

    /// The DXF of an empty drawing, enough for the bridge to make a small DWG.
    const MINIMAL_DXF: &str = "  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1032\n  0\nENDSEC\n  0\nEOF\n";

    /// Makes `stage` panic on the current thread until dropped. Not in the web build, where a
    /// panic aborts the page (wasm32 doesn't unwind, so `catch_unwind` catches nothing there).
    #[cfg(not(target_arch = "wasm32"))]
    struct PanicIn;

    #[cfg(not(target_arch = "wasm32"))]
    impl PanicIn {
        fn at(stage: &'static str) -> Self {
            PANIC_IN.with(|p| p.set(Some(stage)));
            Self
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    impl Drop for PanicIn {
        fn drop(&mut self) {
            PANIC_IN.with(|p| p.set(None));
        }
    }

    /// The public read reports a panic in the post-read fix-ups as an error: this fails if the
    /// `guarded` call around `post_process` is taken out (#2402).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn reading_a_dwg_survives_a_panic_in_post_processing() {
        let dwg = dxf_to_dwg(MINIMAL_DXF.as_bytes()).unwrap();
        assert!(dwg_to_dxf(&dwg).is_ok(), "the DWG reads without the forced panic");
        let _panic = PanicIn::at("post_process");
        let err = dwg_to_dxf(&dwg).unwrap_err();
        assert!(err.contains("the DWG post-processing failed on this file"), "{err}");
    }

    /// The DXF to DWG conversion reports a panic in its fix-ups as an error, not a crash (#2402).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn converting_to_dwg_survives_a_panic_in_the_fix_ups() {
        let _panic = PanicIn::at("convert");
        let err = dxf_to_dwg(MINIMAL_DXF.as_bytes()).unwrap_err();
        assert!(err.contains("the DXF to DWG conversion failed on this file"), "{err}");
    }

    /// A custom object and entity with only DWG bytes get the groups of a kept record (marker,
    /// type when known, source version, length, bytes), so the DXF carries them; none is left out.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn dwg_only_records_are_given_the_groups_of_a_kept_record() {
        let mut doc = acadrust::CadDocument::new();
        let h = acadrust::Handle::from(0x900u64);
        doc.objects.insert(
            h,
            acadrust::objects::ObjectType::Unknown {
                type_name: "ACME_WIDGET".into(),
                handle: h,
                owner: acadrust::Handle::from(0xCu64),
                raw_dxf_codes: None,
                raw_dwg_data: Some((0..200u8).collect()),
                raw_dwg_handle_bits: 50,
                raw_dwg_version: Some(acadrust::DxfVersion::AC1024),
            },
        );
        let note = native::keep_dwg_only(&mut doc).unwrap();
        assert!(note.starts_with("DWG: 1 objects of other programs (ACME_WIDGET × 1) kept as stored") && !note.contains("left out"), "{note}");
        assert_eq!(native::unkept_note(&doc), None);
        let Some(acadrust::objects::ObjectType::Unknown { raw_dxf_codes: Some(g), .. }) = doc.objects.get(&h) else { panic!("not kept") };
        assert_eq!(g[0], (100, native::RAW_SUBCLASS.to_string()));
        assert_eq!(g[1], (1, "AC1024".to_string()));
        // R2010 and later: the handle stream's size in bits (a modular char) starts the data.
        assert_eq!(g[2], (90, "201".to_string()));
        assert_eq!(g[3].0, 310);
        assert!(g[3].1.starts_with("32000102"), "{:?}", g[3]);
        assert_eq!(g.iter().filter(|x| x.0 == 310).map(|x| x.1.len() / 2).sum::<usize>(), 201);
        // Nothing to keep: no note.
        assert_eq!(native::keep_dwg_only(&mut acadrust::CadDocument::new()), None);
    }

    #[test]
    fn detects_magic() {
        assert!(is_dwg(b"AC1032\0\0\0\0"));
        assert!(!is_dwg(b"  0\r\nSECTION"));
        assert_eq!(version(b"AC1018xxxx").as_deref(), Some("AC1018"));
    }

    #[test]
    fn garbage_is_an_error_not_a_crash() {
        assert!(dwg_to_dxf(b"AC1032 this is not a dwg file at all").is_err());
        assert!(dwg_to_dxf(b"").is_err());
    }

    /// A DXF with one DIMENSION per (text, group 70, subclass, points) row.
    fn dims_dxf(dims: &[(&str, i64, &str, &[(i32, [f64; 2])])]) -> String {
        let mut s = String::from("  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1032\n  0\nENDSEC\n  0\nSECTION\n  2\nENTITIES\n");
        for (text, flags, sub, pts) in dims {
            s += "  0\nDIMENSION\n  8\n0\n100\nAcDbEntity\n100\nAcDbDimension\n 10\n0\n 20\n0\n 30\n0\n";
            s += &format!(" 11\n50\n 21\n-20\n 31\n0\n 70\n{flags}\n  1\n{text}\n  3\nStandard\n100\n{sub}\n");
            for (code, [x, y]) in pts.iter() {
                s += &format!("{code:>3}\n{x}\n{:>3}\n{y}\n{:>3}\n0\n", code + 10, code + 20);
            }
        }
        s + "  0\nENDSEC\n  0\nEOF\n"
    }

    /// DWG stores DXF group 70's bit 128 inverted, in bit 0 of the dimension flags byte (set:
    /// the text is at its default position), and bit 32 in bit 1 (ODA DWG specification, common
    /// dimension data). The bytes are read back raw, so a reader that inverts bit 0 the same way
    /// as the writer can't hide a wrong byte.
    #[test]
    fn dimension_text_position_flags_reach_the_dwg_as_autocad_reads_them() {
        let linear: &[(i32, [f64; 2])] = &[(13, [0.0, 0.0]), (14, [100.0, 0.0])];
        let radius: &[(i32, [f64; 2])] = &[(15, [10.0, 0.0])];
        let angular: &[(i32, [f64; 2])] = &[(13, [0.0, 0.0]), (14, [10.0, 0.0]), (15, [0.0, 0.0]), (16, [0.0, 10.0])];
        let kinds = [
            (0, "AcDbAlignedDimension", linear),
            (1, "AcDbAlignedDimension", linear),
            (4, "AcDbRadialDimension", radius),
            (2, "AcDb2LineAngularDimension", angular),
        ];
        let mut dims = Vec::new();
        for (ty, sub, pts) in kinds {
            dims.push(("HOME", ty | 32, sub, pts));
            dims.push(("MOVED", ty | 32 | 128, sub, pts));
        }
        let dwg = dxf_to_dwg(dims_dxf(&dims).as_bytes()).unwrap();
        let doc = acadrust::DwgReader::from_stream(std::io::Cursor::new(&dwg)).read().unwrap();
        let mut seen = Vec::new();
        for e in doc.entities() {
            let acadrust::entities::EntityType::Dimension(d) = e else { continue };
            let (text, byte) = (d.base().text_override().unwrap_or_default(), d.base().dwg_flags_byte);
            seen.push((text.to_string(), byte & 0x03));
            assert_eq!(byte & 0x02, 0x02, "{text} {:?}: bit 32 of group 70 is lost (flags byte {byte:#04x})", d.base().dimension_type);
            let default_pos = text == "HOME";
            assert_eq!(byte & 0x01 != 0, default_pos, "{text} {:?}: flags byte {byte:#04x}", d.base().dimension_type);
        }
        for text in ["HOME", "MOVED"] {
            assert_eq!(seen.iter().filter(|(t, _)| t == text).count(), 4, "{seen:?}");
        }

        // And CADaddy reads its own DWG back as it wrote it: 128 only on the moved texts.
        let dxf = String::from_utf8(dwg_to_dxf(&dwg).unwrap()).unwrap();
        let lines: Vec<&str> = dxf.lines().map(str::trim).collect();
        let mut flags = Vec::new();
        for rec in lines.chunks(2).collect::<Vec<_>>().split(|p| p.first() == Some(&"0")) {
            let value = |code: &str| rec.iter().find(|p| p.first() == Some(&code)).and_then(|p| p.get(1).copied());
            if let (Some(text @ ("HOME" | "MOVED")), Some(v)) = (value("1"), value("70")) {
                flags.push((text, v.parse::<i64>().unwrap_or(-1) & 128));
            }
        }
        assert_eq!(flags.len(), 8, "{flags:?}");
        assert!(flags.iter().all(|(l, f)| (*f == 128) == (*l == "MOVED")), "{flags:?}");
    }

    /// The handles a DXF text refers to or gives its records (groups 5, 105 and 330–369).
    fn dxf_handles(dxf: &str) -> std::collections::HashSet<u64> {
        let lines: Vec<&str> = dxf.lines().collect();
        lines
            .chunks(2)
            .filter_map(|p| match p {
                [c, v] if matches!(c.trim().parse::<i32>(), Ok(5 | 105 | 330..=369)) => u64::from_str_radix(v.trim(), 16).ok(),
                _ => None,
            })
            .collect()
    }

    /// Issue #1482: a DWG that once came from MicroStation can carry hundreds of thousands of DGN
    /// line style components no definition uses (a real 83 MB site plan: 888,483 of 889,053, a
    /// 1.2 GB DXF rendition over the limit, so it didn't open). They're left out with a note, and
    /// their dictionary entries with them; the definition and every component it reaches —
    /// through compound and point components, around a cycle — are kept.
    #[test]
    fn orphaned_dgn_line_style_components_are_left_out() {
        use acadrust::objects::*;
        let mut doc = acadrust::CadDocument::new();
        let container = doc.allocate_handle();
        let nod = doc.header.named_objects_dict_handle;
        let Some(ObjectType::Dictionary(root)) = doc.objects.get_mut(&nod) else { panic!("no named object dictionary") };
        root.entries.push(("ACAD_DGNLINESTYLECOMP".into(), container));
        let pattern = || DgnLsStrokePattern {
            has_iteration_limit: false,
            is_single_segment: false,
            iteration_limit: 0,
            auto_phase: 0.0,
            phase: 0.0,
            phase_mode: DgnLsPhaseMode::Distance,
            strokes: vec![DgnLsStroke {
                is_dash: true,
                bypass_corner: false,
                can_be_scaled: true,
                invert_at_origin: false,
                invert_at_end: false,
                length: 2.5,
                start_width: 0.0,
                end_width: 0.0,
                width_mode: 0,
                cap_mode: 0,
            }],
        };
        let kind = |c: &DgnLsComponentData| match c {
            DgnLsComponentData::Symbol(_) => DgnLsComponentType::Symbol,
            DgnLsComponentData::Compound(_) => DgnLsComponentType::Compound,
            DgnLsComponentData::Stroke(_) => DgnLsComponentType::Stroke,
            DgnLsComponentData::Point(_) => DgnLsComponentType::Point,
            DgnLsComponentData::Internal(_) => DgnLsComponentType::Internal,
        };
        let compound = |of: &[acadrust::Handle]| {
            DgnLsComponentData::Compound(DgnLsCompoundComponent {
                entries: of.iter().map(|&component| DgnLsCompoundEntry { component, offset: 0.0 }).collect(),
            })
        };
        let mut entries = Vec::new();
        let mut put = |doc: &mut acadrust::CadDocument, h: acadrust::Handle, data: DgnLineStyleData| {
            entries.push((format!("{:X}", h.value()), h));
            let reactors = vec![container];
            doc.objects
                .insert(h, ObjectType::DgnLineStyle(DgnLineStyleObject { handle: h, owner: container, reactors, xdictionary_handle: None, data }));
        };
        let component = |c: DgnLsComponentData| DgnLineStyleData::Component {
            kind: kind(&c),
            description: "dash".into(),
            version: 1,
            component_uid: [7; 16],
            scale: 1.0,
            property_flags: 0,
            component: c,
            properties: vec![],
        };
        let h: Vec<acadrust::Handle> = (0..9).map(|_| doc.allocate_handle()).collect();
        let [def, root, stroke, point, back, orphan, orphan_cycle, internal, shared] = h[..] else { panic!("nine handles") };
        put(
            &mut doc,
            def,
            DgnLineStyleData::Definition {
                description: "{ dash }".into(),
                version: 1,
                style_number: 1,
                component_uid: [1; 16],
                is_continuous: false,
                unit_definition: 1.0,
                unit_scale: 1.0,
                units_type: 0,
                is_element: false,
                is_physical: false,
                is_scale_independent: false,
                is_snappable: false,
                root_component: root,
                properties: vec![],
            },
        );
        // Used: def → root → {stroke, point → shared, back → root (a cycle)}.
        put(&mut doc, root, component(compound(&[stroke, point, back])));
        put(&mut doc, stroke, component(DgnLsComponentData::Stroke(pattern())));
        put(&mut doc, point, component(DgnLsComponentData::Point(DgnLsPointComponent { stroke_component: shared, symbols: vec![] })));
        put(&mut doc, back, component(compound(&[root])));
        put(&mut doc, shared, component(DgnLsComponentData::Stroke(pattern())));
        // Orphans: an internal component, and two compounds that refer to each other and to a
        // used component (which stays).
        let pattern_internal =
            DgnLsInternalComponent { pattern: pattern(), internal_version: 0, hardware_style: 0, is_hardware_style: false, line_code: 0 };
        put(&mut doc, internal, component(DgnLsComponentData::Internal(pattern_internal)));
        put(&mut doc, orphan, component(compound(&[orphan_cycle, shared])));
        put(&mut doc, orphan_cycle, component(compound(&[orphan])));
        let mut dict = Dictionary::new();
        dict.handle = container;
        dict.owner = nod;
        dict.entries = entries;
        doc.objects.insert(container, ObjectType::Dictionary(dict));
        let dwg = acadrust::DwgWriter::write_to_vec(&doc).unwrap();

        let (dxf, notes) = dwg_to_dxf_noted(&dwg, Limits::DEFAULT).unwrap();
        let dxf = String::from_utf8(dxf).unwrap();
        let handles = dxf_handles(&dxf);
        for kept in [def, root, stroke, point, back, shared] {
            assert!(handles.contains(&kept.value()), "{:X} was left out", kept.value());
        }
        for gone in [internal, orphan, orphan_cycle] {
            assert!(!handles.contains(&gone.value()), "{:X} was kept or is still referred to", gone.value());
        }
        let lines: Vec<&str> = dxf.lines().collect();
        let ls: Vec<&str> = lines.chunks(2).filter_map(|p| p.get(1).filter(|_| p[0].trim() == "0" && p[1].starts_with("LS")).copied()).collect();
        assert_eq!(ls.iter().filter(|t| t.ends_with("COMPONENT")).count(), 5, "{ls:?}");
        assert!(ls.contains(&"LSDEFINITION") && !ls.contains(&"LSINTERNALCOMPONENT"), "{ls:?}");
        assert_eq!(notes, ["DWG: 3 DGN line style components that no line style definition uses were left out"]);
    }

    /// A drawing of `blocks` block records and as many XRECORDs, one block record ("KEYED") and one
    /// layer ("NOTED") with an extension dictionary that only its owner names (none of the reader's
    /// look-up entries), each holding a record.
    fn many_blocks(blocks: usize) -> acadrust::CadDocument {
        use acadrust::objects::{Dictionary, ObjectType, XRecord};
        use acadrust::tables::{BlockRecord, Layer};
        let mut doc = acadrust::CadDocument::new();
        let record = |doc: &mut acadrust::CadDocument, name: &str| {
            let mut r = BlockRecord::new(name);
            r.handle = doc.allocate_handle();
            r.block_entity_handle = doc.allocate_handle();
            r.block_end_handle = doc.allocate_handle();
            let h = r.handle;
            doc.block_records.add(r).unwrap();
            h
        };
        for i in 0..blocks {
            record(&mut doc, &format!("B{i}"));
        }
        let nod = doc.header.named_objects_dict_handle;
        let mut list = Dictionary::new();
        list.handle = doc.allocate_handle();
        list.owner = nod;
        for i in 0..blocks {
            let mut x = XRecord::new();
            x.handle = doc.allocate_handle();
            x.owner = list.handle;
            x.add_string(1, format!("note {i}"));
            list.add_entry(format!("N{i}"), x.handle);
            doc.objects.insert(x.handle, ObjectType::XRecord(x));
        }
        let list_handle = list.handle;
        doc.objects.insert(list_handle, ObjectType::Dictionary(list));
        if let Some(ObjectType::Dictionary(d)) = doc.objects.get_mut(&nod) {
            d.add_entry("ACME_NOTES", list_handle);
        }
        let mut layer = Layer::new("NOTED");
        layer.handle = doc.allocate_handle();
        let layer_handle = layer.handle;
        doc.layers.add(layer).unwrap();
        for owner in [record(&mut doc, "KEYED"), layer_handle] {
            let mut x = XRecord::new();
            x.handle = doc.allocate_handle();
            x.add_string(1, "keyed");
            let mut d = Dictionary::new();
            d.handle = doc.allocate_handle();
            d.owner = owner;
            x.owner = d.handle;
            d.add_entry("ACME_KEY", x.handle);
            doc.objects.insert(x.handle, ObjectType::XRecord(x));
            doc.objects.insert(d.handle, ObjectType::Dictionary(d));
        }
        doc
    }

    fn dxf_of(doc: &acadrust::CadDocument) -> String {
        let mut dxf = Vec::new();
        acadrust::DxfWriter::new(doc).write_to_writer(&mut dxf).unwrap();
        String::from_utf8(dxf).unwrap()
    }

    /// Q6858: answering the table records' extension dictionaries before the DXF writer asks
    /// (which scanned every object per record) leaves the DXF byte for byte as it was, the
    /// dictionaries the records have included, and the handle allocator as it was.
    #[test]
    fn records_answered_ahead_write_the_same_dxf() {
        let doc = many_blocks(40);
        let before = dxf_of(&doc);
        let mut answered = doc.clone();
        // The 40 blocks, the model and paper space and the other tables' entries.
        assert!(native::answer_record_dictionaries(&mut answered) > 40);
        assert_eq!((answered.next_handle(), answered.header.handle_seed), (doc.next_handle(), doc.header.handle_seed));
        assert_eq!(answered.objects, doc.objects);
        let after = dxf_of(&answered);
        assert!(before == after, "the DXF changed");
        // The keyed block record and layer still name theirs.
        assert_eq!(after.matches("{ACAD_XDICTIONARY").count(), before.matches("{ACAD_XDICTIONARY").count());
        assert!(after.matches("{ACAD_XDICTIONARY").count() >= 2);
        // And through the bridge, a DWG read.
        let dwg = acadrust::DwgWriter::write_to_vec(&doc).unwrap();
        let (dxf, _) = dwg_to_dxf_noted(&dwg, Limits::DEFAULT).unwrap();
        let dxf = String::from_utf8(dxf).unwrap();
        assert_eq!(dxf.matches("ACME_KEY").count(), 2, "an extension dictionary was lost");
    }

    /// Q6858: giving an INSERT's attributes their entity mode before the DWG writer searches the
    /// block records for it leaves the DWG byte for byte as it was.
    #[test]
    fn attributes_given_their_mode_write_the_same_dwg() {
        use acadrust::entities::{AttributeEntity, EntityType, Insert};
        let mut doc = many_blocks(30);
        for i in 0..20 {
            let mut insert = Insert::new(format!("B{i}"), acadrust::types::Vector3::new(f64::from(i), 0.0, 0.0));
            insert.attributes.push(AttributeEntity::new("ROOM".into(), format!("{i}")));
            insert.attributes.push(AttributeEntity::new("AREA".into(), "12".into()));
            if i % 2 == 0 {
                doc.add_entity(EntityType::Insert(insert)).unwrap();
            } else {
                doc.add_paper_space_entity(EntityType::Insert(insert)).unwrap();
            }
        }
        let read = acadrust::DxfReader::from_reader(std::io::Cursor::new(dxf_of(&doc).into_bytes())).and_then(|r| r.read()).unwrap();
        let mut given = read.clone();
        // Paper space attributes carry their mode in the DXF (group 67); the others are given one.
        assert_eq!(native::attribute_entity_modes(&mut given), 20);
        assert_eq!(native::attribute_entity_modes(&mut given), 0, "given twice");
        let before = acadrust::DwgWriter::write_to_vec(&read).unwrap();
        assert!(acadrust::DwgWriter::write_to_vec(&given).unwrap() == before, "the DWG changed");
    }

    /// Q6858: a drawing whose handles leave no room past them for the answers is left as it is.
    #[test]
    fn records_are_not_answered_without_room_past_the_handles() {
        let mut doc = many_blocks(3);
        let mut x = acadrust::objects::XRecord::new();
        x.handle = acadrust::Handle::new(u64::MAX - 8);
        doc.objects.insert(x.handle, acadrust::objects::ObjectType::XRecord(x));
        let was = doc.clone();
        assert_eq!(native::answer_record_dictionaries(&mut doc), 0);
        assert!(doc == was);
    }

    #[test]
    fn reader_errors_are_plain_words() {
        assert_eq!(
            plain_error("file header read failed, returning partial document: IO error: failed to fill whole buffer"),
            "the DWG file is cut short (its header is incomplete); nothing could be read"
        );
        assert_eq!(
            plain_error("Failed to extract classes section: Parse error: Section 'AcDb:Classes' not found"),
            "the DWG file is damaged: a required part (classes) is missing"
        );
        assert_eq!(plain_error("something else, returning partial document"), "something else");
    }

    /// Q6280: the input limit that guards the converter against DXF from outside never applies to
    /// the DXF CADaddy wrote from a drawing it holds (a 1.35 M-object model's 1.6 GB bridge DXF failed
    /// every DWG save on the 1 GB limit). The same bytes over a limit: refused from outside,
    /// converted as CADaddy's own, and the public calls for each keep to that.
    #[test]
    fn the_input_limit_is_for_dxf_from_outside_not_cadaddys_own() {
        use native::{Source, convert};
        let dxf = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n5\n21\n5\n0\nENDSEC\n0\nEOF\n";
        let limit = dxf.len() - 1;
        let e = convert(dxf.as_bytes(), None, None, Source::Outside { max_bytes: limit }).unwrap_err();
        assert!(e.starts_with("DXF: the input is") && e.contains("larger than"), "{e}");
        assert!(convert(dxf.as_bytes(), None, None, Source::Outside { max_bytes: dxf.len() }).is_ok());
        let (own, _) = convert(dxf.as_bytes(), None, None, Source::Own).unwrap();
        assert!(is_dwg(&own));
        // The public calls: from outside held to the default limit, CADaddy's own to none.
        assert_eq!(dxf_to_dwg_as(dxf.as_bytes(), "AC1018").unwrap().len(), own_dxf_to_dwg(dxf.as_bytes(), "AC1018", &[]).unwrap().len());
        assert!(own_dxf_to_dwg(dxf.as_bytes(), "AC9999", &[]).is_err());
    }

    #[test]
    fn truncated_dwg_is_refused_in_plain_words() {
        let dxf = "0\nSECTION\n2\nENTITIES\n0\nLINE\n8\n0\n10\n0\n20\n0\n11\n5\n21\n5\n0\nENDSEC\n0\nEOF\n";
        let dwg = dxf_to_dwg(dxf.as_bytes()).unwrap();
        for keep in [16, dwg.len() / 2] {
            if let Err(e) = dwg_to_dxf_noted(&dwg[..keep], Limits::DEFAULT) {
                assert!(!e.contains("partial document") && !e.contains("IO error"), "{keep}: {e}");
            }
        }
    }

    /// Saving says what the DWG writer left out, per type: entities of types acadrust's DXF
    /// reader doesn't model (another program's custom entity) can't be written; a drawing the DWG
    /// keeps whole reports nothing.
    #[test]
    fn saving_lists_the_types_the_dwg_writer_leaves_out() {
        let line = "  0\nLINE\n  8\n0\n100\nAcDbEntity\n100\nAcDbLine\n 10\n0.0\n 20\n0.0\n 30\n0.0\n 11\n10.0\n 21\n0.0\n 31\n0.0\n";
        let widget = "  0\nACME_WIDGET\n  8\n0\n100\nAcDbEntity\n100\nAcmeWidget\n 10\n1.0\n 20\n2.0\n 30\n0.0\n";
        let dxf = |body: &str| {
            format!("  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1032\n  0\nENDSEC\n  0\nSECTION\n  2\nENTITIES\n{body}  0\nENDSEC\n  0\nEOF\n")
        };
        for version in ["AC1015", "AC1018", "AC1032"] {
            let (dwg, unwritten) = dxf_to_dwg_noted(dxf(&format!("{line}{widget}{widget}")).as_bytes(), version).unwrap();
            assert!(is_dwg(&dwg), "{version}");
            assert_eq!(unwritten, [("ACME_WIDGET".to_string(), 2)].into_iter().collect::<Unwritten>(), "{version}");
        }
        let (_, unwritten) = dxf_to_dwg_noted(dxf(line).as_bytes(), "AC1032").unwrap();
        assert!(unwritten.is_empty(), "{unwritten:?}");
    }

    /// An OLE2FRAME, which CADaddy keeps as its DXF groups without modelling it, is written to
    /// the DWG with its data: it isn't in the list of what the writer left out.
    #[test]
    fn ole_frames_are_written_with_their_data() {
        let ole = "  0\nOLE2FRAME\n  8\n0\n100\nAcDbEntity\n100\nAcDbOle2Frame\n 70\n2\n 10\n1.0\n 20\n9.0\n 30\n0.0\n 11\n8.0\n 21\n2.0\n 31\n0.0\n 71\n2\n 72\n0\n 73\n1\n 90\n4\n310\nDEADBEEF\n  1\nOLE\n";
        let dxf =
            format!("  0\nSECTION\n  2\nHEADER\n  9\n$ACADVER\n  1\nAC1032\n  0\nENDSEC\n  0\nSECTION\n  2\nENTITIES\n{ole}  0\nENDSEC\n  0\nEOF\n");
        for version in ["AC1015", "AC1018", "AC1032"] {
            let (dwg, unwritten) = dxf_to_dwg_noted(dxf.as_bytes(), version).unwrap();
            assert!(unwritten.is_empty(), "{version} {unwritten:?}");
            let back = acadrust::DwgReader::from_stream(std::io::Cursor::new(dwg)).read().unwrap();
            let frames: Vec<Vec<u8>> = back
                .entities()
                .filter_map(|e| match e {
                    acadrust::entities::EntityType::Ole2Frame(o) => Some(o.encoded_payload()),
                    _ => None,
                })
                .collect();
            assert_eq!(frames, [vec![0xDE, 0xAD, 0xBE, 0xEF]], "{version}");
        }
    }

    /// AutoCAD's DWG scale action (BLOCKSCALEACTION) ends with a byte after its three
    /// connections that DXF doesn't carry. acadrust 0.6.4 neither read nor wrote it, so AutoCAD
    /// read past the object and refused every DWG CADaddy wrote with a dynamic block that scales
    /// ("Error Decrypting Data"); 0.6.5, which this uses, added it. The byte reaches the DWG, and a scale action
    /// from DXF is written whole, with the byte AutoCAD writes (0).
    #[test]
    fn scale_actions_keep_the_byte_autocad_reads_after_their_connections() {
        use acadrust::objects::*;
        let scale_action = |doc: &acadrust::CadDocument| {
            doc.objects.values().find_map(|o| match o {
                ObjectType::DynamicBlock(DynamicBlockObject { data: DynamicBlockData::ScaleAction(s), .. }) => Some(s.clone()),
                _ => None,
            })
        };
        let mut doc = acadrust::CadDocument::new();
        let h = doc.allocate_handle();
        let conn = |code, name: &str| BlockConnection { code, name: name.into() };
        let mut action = DynamicBlockObject::new("BLOCKSCALEACTION", "AcDbBlockScaleAction");
        action.handle = h;
        action.owner = doc.header.named_objects_dict_handle;
        let mut a = BlockBasePointAction::default();
        a.action.action.element.name = "Scale".into();
        a.action.connections = vec![conn(2, "UpdatedBaseX"), conn(2, "UpdatedBaseY")];
        a.action.dependent = true;
        a.connections = vec![conn(2, "Scale"), conn(2, "XScale"), conn(2, "YScale")];
        a.dwg_tail_byte = 7;
        action.data = DynamicBlockData::ScaleAction(a.clone());
        doc.objects.insert(h, ObjectType::DynamicBlock(action));

        let dwg = acadrust::DwgWriter::write_to_vec(&doc).unwrap();
        let back = acadrust::DwgReader::from_stream(std::io::Cursor::new(dwg)).read().unwrap();
        assert_eq!(scale_action(&back).map(|s| s.dwg_tail_byte), Some(7), "the byte isn't written");

        let mut dxf = Vec::new();
        acadrust::DxfWriter::new(&doc).write_to_writer(&mut dxf).unwrap();
        for version in ["AC1018", "AC1032"] {
            let dwg = dxf_to_dwg_as(&dxf, version).unwrap();
            let back = acadrust::DwgReader::from_stream(std::io::Cursor::new(dwg)).read().unwrap();
            let read = scale_action(&back).unwrap_or_else(|| panic!("{version}: the scale action wasn't written"));
            assert_eq!(read.connections, a.connections, "{version}");
            assert_eq!(read.action.connections, a.action.connections, "{version}");
            assert_eq!(read.dwg_tail_byte, 0, "{version}");
        }
    }
}
