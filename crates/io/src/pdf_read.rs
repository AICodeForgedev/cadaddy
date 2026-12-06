//! PDF → Drawing: PDFIMPORT and "Convert PDF to DWG".
//!
//! Reads one page's vector content — paths (lines, Bézier curves, rectangles) from the page and
//! its form XObjects, with the current transformation matrix, colours and line widths — and its
//! text (positioned, sized and rotated, decoded through the fonts' ToUnicode maps or their simple
//! encodings). Images, shadings and clipping are not read (clipped-away content shows).
//!
//! What it does with them comes from converting real plotted sheets:
//! - Plotters draw curves as hundreds of separate short segments: touching pieces of one style
//!   are joined into polylines, and closed polylines that are round become circles.
//! - Some plotters draw a few objects twice, exactly on top: exact duplicates are dropped.
//! - White fills are masks behind tags and text; they hide what they mask on a dark drawing
//!   area, so they are left out unless asked for.
//! - Without PDF layers (optional content groups), the useful split is by pen: one layer per
//!   colour and line weight (the grey architectural background, the black electrical work), so
//!   a background can be frozen in one go. With PDF layers, those are the layers.
//! - Pure black becomes colour 7 (white on a dark drawing area, black on paper), as in CAD.
//! - The sheet's own scale note ("SCALE: 1/8" = 1'-0"") is found and offered as the scale.
//! - With a scale, the sheet is drawn full size in model space and a layout the size of the
//!   page shows it through one viewport at that scale, so it plots like the original.
//!
//! Lettering a plotter drew as strokes (SHX fonts) stays linework; real text stays text.

use std::collections::{BTreeMap, HashMap, HashSet};

use cadaddy_color::{Color, Rgb};
use cadaddy_doc::*;
use cadaddy_geom::{PolyVertex, Vec2, Vec3};
use cadaddy_walk3d::marks::unquoted;
use lopdf::content::Content;
use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::{IoError, Result};

/// Content-stream operations read per page (all forms included): a guard against hostile files.
const MAX_OPS: usize = 20_000_000;
/// Most bytes one content stream or form inflates to (a small "flate bomb" can't take all memory).
const MAX_STREAM_BYTES: usize = 256 << 20;
/// Nesting of form XObjects.
const MAX_DEPTH: usize = 12;
/// About how many bytes of a content stream are decoded into operations at once ([`Operations`]).
const CONTENT_PIECE_BYTES: usize = 1 << 20;
/// Objects created.
const MAX_OBJECTS: usize = 4_000_000;
/// Points in one path.
const MAX_PATH_POINTS: usize = 2_000_000;
/// Segments a Bézier curve is flattened into.
const CURVE_STEPS: usize = 8;

/// How objects are put on layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LayerMode {
    /// The PDF's layers (optional content groups); by pen when it has none.
    #[default]
    Pdf,
    /// One layer per colour and line weight.
    Pen,
    /// AutoCAD's PDFIMPORT object layers: PDF_Geometry, PDF_Solid Fills, PDF_Text.
    Object,
    /// Content-class layers: PDF-GRID, PDF-WALL, PDF-TEXT, PDF-SYMBOLS, PDF-TITLEBLOCK,
    /// PDF-HATCH, PDF-GEOMETRY — assigned by detecting what each element is.
    Content,
}

#[derive(Clone, Debug)]
pub struct PdfOptions {
    /// 1-based page number.
    pub page: u32,
    /// Drawing units per inch of the sheet; `None` = the sheet's own scale note, else 1 (the
    /// sheet in inches).
    pub scale: Option<f64>,
    pub layers: LayerMode,
    /// Keep white fills as solid white fills (off by default).
    pub white_fills: bool,
    /// White fills that aren't kept become wipeouts (masks in the drawing's background colour,
    /// as AutoCAD masks), in painting order: masks behind tags, cut-outs in logos (on by default).
    pub masks: bool,
    pub text: bool,
    /// Join touching pieces into polylines and turn round closed ones into circles.
    pub join: bool,
    /// When the scale isn't 1: a layout the size of the page, showing model space at the scale.
    pub layout: bool,
    /// Draw the page's annotations (markups: highlights, clouds, stamps, text boxes) as they
    /// appear, on their own layer PDF-MARKUP (on by default).
    pub markups: bool,
    /// Bring raster images (logos, photos, scans) in as IMAGE objects (on by default). Their
    /// pixels are returned in [`PdfImport::images`] for the caller to save as PNG files.
    pub images: bool,
    /// The folder the image files go in: IMAGE objects name `<folder>/<image_prefix>-<n>.png`.
    /// `None`: they name `pdf-image:<image_prefix>-<n>.png`, which only this session can show
    /// until the images are saved somewhere.
    pub image_folder: Option<String>,
    /// File name start of the images (the PDF's name and page).
    pub image_prefix: String,
    /// Recover SHX-stroked text and detect repeated symbol clusters (on by default).  Turn off
    /// for downstream geometry analysis (walls, conduits, grids) that needs every stroke intact.
    pub recover_text: bool,
    /// Draw an E sheet that has a scale note at that scale (off by default: E sheets are
    /// DO NOT SCALE and stay sheet-size).  Either way the import reports `do_not_scale` and
    /// `needs_registration`.  For a sheet opened on its own, with no architectural plan to
    /// register it to, so walls and rooms still read at building size.
    pub e_sheet_at_note_scale: bool,
    /// Fills smaller than [`SMALL_FILL_IN`] on the sheet (pattern dots and dashes, lettering
    /// painted as fills) become one solid hatch per layer and colour, not one hatch each: the
    /// sheet looks the same with far fewer objects (off by default; on for print-set jobs).
    pub merge_small_fills: bool,
    /// Read the sheet's scale from its scale notes (its text, or lettering read from its shapes;
    /// on by default). Off: a sheet given no `scale` is scaled from its dimension strings, else
    /// left at paper size, as one whose notes don't read is: for a plan whose only notes are its
    /// details' (Q6518).
    pub scale_notes: bool,
    /// Words the set prints as real text (its other sheets' text, title-block names, schedule
    /// marks), beside the page's own: a page lettered in strokes has its OCR readings matched to
    /// them ([`crate::pdf_lexicon`], Q6905). Empty: the page's own and the rule data's.
    pub ocr_words: std::sync::Arc<Vec<String>>,
    /// Read the tables the page prints as pictures (a schedule pasted as an image, scanned, or
    /// cut in strips) into text, in style [`crate::pdf_pictures::PICTURE_TEXT_STYLE`] (on by
    /// default, with `text` and `recover_text`). Pictures are decoded for it even when `images`
    /// is off.
    pub picture_text: bool,
    /// Read the page's ruled tables cell by cell whenever its lettering is mostly strokes (its
    /// loose strokes [`OCR_CELLS_STROKES_PER_CHAR`] times its real characters or more), not only
    /// on a page lettered in strokes alone: a sheet of schedules plotted with stroked lettering
    /// whose title block is filled in as real text (Q6949). Off by default: a plan's linework
    /// rules the space round its tags like a table, and a glyph kept there crowds the tag; the job
    /// turns it on when it reads a sheet of tables again.
    pub table_cells: bool,
}

/// The largest side (sheet inches) of a fill [`PdfOptions::merge_small_fills`] merges: smaller
/// than a wall's poché is long, larger than a pattern's dots and dashes.
pub const SMALL_FILL_IN: f64 = 0.06;
/// Most outlines one merged fill holds.
const MAX_MERGED_LOOPS: usize = 4_000;

/// The layer annotations (markups) are drawn on.
pub const MARKUP_LAYER: &str = "PDF-MARKUP";

/// The layer invisible text (text rendering mode 3: the searchable copy of lettering drawn as
/// linework, as AutoCAD writes SHX text) goes on, turned off: the sheet shows the lettering
/// once, and its words can still be searched and listed.
pub const HIDDEN_TEXT_LAYER: &str = "PDF-HIDDEN-TEXT";

/// The text style of words the SHX stroke OCR read on a page without hidden text to confirm
/// them.  They are searchable text, but a guess: two ticks beside a stroke read as `8"`, a
/// corner and a dash as `EL`.  Readers that take text as evidence (duct sizes and heights) skip
/// this style.
pub const OCR_TEXT_STYLE: &str = "PDF-SHX-OCR";
/// The text style of an OCR reading no hidden text confirms that reads unsure (its weakest
/// character under [`OCR_CELL_LOW_CONFIDENCE`]): marked so a reader (or a person) can find the
/// readings to check. It starts with [`OCR_TEXT_STYLE`]'s name.
pub const OCR_UNSURE_STYLE: &str = "PDF-SHX-OCR-UNSURE";

/// Whether a text style is one of the OCR's ([`OCR_TEXT_STYLE`], [`OCR_UNSURE_STYLE`]).
pub fn is_ocr_style(style: &str) -> bool {
    style.get(..OCR_TEXT_STYLE.len()).is_some_and(|s| s.eq_ignore_ascii_case(OCR_TEXT_STYLE))
}

/// The layer (off) that keeps the strokes recovered text was read from: the TEXT replaces them
/// on the sheet, and the plotted lettering is still there to check a reading against.
pub const SHX_SOURCE_LAYER: &str = "PDF-SHX-SOURCE";
/// Layer (off) of the OCR readings on a page with hidden text that no hidden string confirms and
/// that read like no word (a lone letter, mostly marks: a tick, a corner or a circle misread):
/// kept for review, not drawn as the sheet's lettering.
pub const OCR_REVIEW_LAYER: &str = "PDF-OCR-REVIEW";

/// The layer content classification ([`LayerMode::Content`]) puts a sheet's heavy black lines on:
/// the walls as cut.
pub fn content_wall_layer() -> &'static str {
    content_class_layer(ContentClass::Wall)
}

/// Whether a layer is one content classification ([`LayerMode::Content`]) leaves the linework on
/// that it called nothing in particular: thin short strokes (dimensions, leaders) and every other
/// line (casework, equipment, a wall's finish and insulation lines). The heavy cut lines went to
/// [`content_wall_layer`].
pub fn is_content_leftover_layer(layer: &str) -> bool {
    [ContentClass::Anno, ContentClass::Geometry].into_iter().any(|c| layer.eq_ignore_ascii_case(content_class_layer(c)))
}

/// The layer the import puts a page's white masks on (they hide what is under them).
pub const MASK_LAYER: &str = "PDF-MASK";

/// Whether a layer holds what the import found is not the sheet's drawing: lettering (and the
/// strokes it was read from, and the readings kept for review), the title block, fills and
/// hatching, the white masks, or the DXF layer that never plots (`Defpoints`). A reader that
/// weighs a plan's linework (how much of it is screened, say) leaves these out.
pub fn is_non_drawing_layer(layer: &str) -> bool {
    [ContentClass::Text, ContentClass::TitleBlock, ContentClass::Hatch].into_iter().any(|c| layer.eq_ignore_ascii_case(content_class_layer(c)))
        || [MASK_LAYER, SHX_SOURCE_LAYER, OCR_REVIEW_LAYER, crate::pdf_pictures::PICTURE_TEXT_LAYER, "Defpoints"]
            .iter()
            .any(|l| layer.eq_ignore_ascii_case(l))
}

impl Default for PdfOptions {
    fn default() -> Self {
        PdfOptions {
            page: 1,
            scale: None,
            layers: LayerMode::Pdf,
            white_fills: false,
            masks: true,
            text: true,
            join: true,
            layout: true,
            markups: true,
            images: true,
            image_folder: None,
            image_prefix: "pdf-image".into(),
            recover_text: true,
            e_sheet_at_note_scale: false,
            merge_small_fills: false,
            scale_notes: true,
            ocr_words: std::sync::Arc::default(),
            picture_text: true,
            table_cells: false,
        }
    }
}

/// A converted page and what happened on the way.
pub struct PdfImport {
    pub drawing: Drawing,
    /// The sheet in inches (as displayed, rotation applied).
    pub sheet: (f64, f64),
    /// The scale used, and where it came from ("scale note 1/8" = 1'-0"", "option", "none").
    pub scale: f64,
    pub scale_source: String,
    /// Whether a "DO NOT SCALE" note was detected (visible or recovered from SHX text).
    pub do_not_scale: bool,
    /// Whether the sheet needs registration (it carries a scale note but is kept at sheet size
    /// because of a DO NOT SCALE note).
    pub needs_registration: bool,
    pub pages: u32,
    pub stats: BTreeMap<String, usize>,
    pub notes: Vec<String>,
    /// The image files the IMAGE objects name (path as they name it) and their pixels.
    pub images: Vec<(String, std::sync::Arc<cadaddy_render::images::Raster>)>,
    /// What the stroke-lettering OCR read (empty when it didn't run).
    pub ocr: OcrReport,
}

/// The number of pages.
pub fn page_count(bytes: &[u8]) -> Result<u32> {
    let doc = load_cached(bytes)?;
    Ok(u32::try_from(doc.get_pages().len()).unwrap_or(u32::MAX))
}

fn load(bytes: &[u8]) -> Result<Document> {
    match Document::load_mem(bytes) {
        Ok(doc) => Ok(doc),
        Err(first_err) => {
            // Attempt xref rebuild: find `startxref` candidates by scanning backwards for
            // earlier xref offsets (incremental saves leave multiple). The last one may be
            // damaged while an earlier one is still valid.
            if let Some(repaired) = try_repair_xref(bytes) {
                return Ok(repaired);
            }
            Err(IoError::Format(format!("PDF: {first_err}")))
        }
    }
}

/// Scan `bytes` for `startxref` markers and try loading with each candidate offset (oldest
/// first), so a PDF with a damaged final xref section can still be read from an earlier save.
fn try_repair_xref(bytes: &[u8]) -> Option<Document> {
    // Collect all `startxref` positions (there may be several in an incrementally saved PDF).
    let needle = b"startxref";
    let mut positions = Vec::new();
    for i in 0..bytes.len().saturating_sub(needle.len()) {
        if bytes.get(i..i + needle.len()) == Some(needle) {
            positions.push(i);
        }
    }
    if positions.len() < 2 {
        // Only one (or zero) startxref — nothing earlier to try.
        return None;
    }
    // Try each startxref from the oldest: build patched bytes where %%EOF points at that xref.
    for &pos in positions.iter().rev().skip(1) {
        // Read the offset number after this startxref marker.
        let after = pos + needle.len();
        let tail = std::str::from_utf8(bytes.get(after..bytes.len().min(after + 30))?).ok()?;
        let offset_str = tail.trim().lines().next()?.trim();
        if offset_str.parse::<usize>().is_err() {
            continue;
        }
        // Build a truncated copy up to (and including) this %%EOF.
        if let Some(eof_pos) = bytes.get(after..).and_then(|b| {
            let eof = b"%%EOF";
            (0..b.len().saturating_sub(eof.len())).find(|&i| b.get(i..i + eof.len()) == Some(eof))
        }) {
            let end = after + eof_pos + b"%%EOF".len();
            if let Ok(doc) = Document::load_mem(bytes.get(..end)?) {
                return Some(doc);
            }
        }
    }
    None
}

/// Files at least this big are parsed once and kept for the next pages ([`load_cached`]).
const CACHE_MIN_BYTES: usize = 256 * 1024;
/// The parsed files kept: at most this many, and at most [`CACHE_MAX_BYTES`] of PDF between them.
const CACHE_MAX_DOCS: usize = 6;
const CACHE_MAX_BYTES: usize = 512 * 1024 * 1024;

type DocSlot = std::sync::Arc<std::sync::OnceLock<std::result::Result<std::sync::Arc<Document>, String>>>;

/// The last PDFs parsed, by content: `(fingerprint, length, parsed)`.
static DOC_CACHE: std::sync::Mutex<Vec<(u64, usize, DocSlot)>> = std::sync::Mutex::new(Vec::new());

/// A fingerprint of a file's bytes (which parsed file a page read can reuse).
fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0x9E37_79B9_7F4A_7C15 ^ bytes.len() as u64;
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        let mut w = [0u8; 8];
        w.copy_from_slice(c);
        h = (h ^ u64::from_le_bytes(w)).wrapping_mul(0x0000_0100_0000_01B3).rotate_left(29);
    }
    for &b in chunks.remainder() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3);
    }
    h
}

/// What reading a page's pictures gave: the lines read and the report.
type PictureReading = std::sync::Arc<(Vec<crate::pdf_pictures::PictureText>, crate::pdf_pictures::PictureReport)>;

/// Which page's pictures a reading is of: the file's fingerprint and length, the page, and
/// whether its images were decoded for drawing too (they share the decode budget).
type PictureKey = (u64, usize, u32, bool);

/// Page picture readings kept, newest last: a job imports each sheet once per stage, and the
/// pictures of a page (decoded, put together, read) are the same every time (Q6972).
static PICTURE_CACHE: std::sync::Mutex<Vec<(PictureKey, PictureReading)>> = std::sync::Mutex::new(Vec::new());

/// Most page picture readings kept, and the most lines read they hold between them.
const PICTURE_CACHE_PAGES: usize = 512;
const PICTURE_CACHE_LINES: usize = 400_000;

fn cached_pictures(key: &PictureKey) -> Option<PictureReading> {
    let cache = PICTURE_CACHE.lock().ok()?;
    cache.iter().find(|(k, _)| k == key).map(|(_, r)| std::sync::Arc::clone(r))
}

fn keep_pictures(key: PictureKey, reading: PictureReading) {
    let Ok(mut cache) = PICTURE_CACHE.lock() else { return };
    if cache.iter().any(|(k, _)| *k == key) {
        return;
    }
    cache.push((key, reading));
    while cache.len() > PICTURE_CACHE_PAGES || (cache.len() > 1 && cache.iter().map(|(_, r)| r.0.len()).sum::<usize>() > PICTURE_CACHE_LINES) {
        cache.remove(0);
    }
}

#[cfg(test)]
thread_local! {
    /// Pictures decoded on this thread only to read their tables (tests count them).
    pub(crate) static PICTURE_DECODES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The parsed document of `bytes`: a big file (a merged print set read page by page, by several
/// threads at once) is parsed once while it stays among the last few read.
fn load_cached(bytes: &[u8]) -> Result<std::sync::Arc<Document>> {
    if bytes.len() < CACHE_MIN_BYTES {
        return load(bytes).map(std::sync::Arc::new);
    }
    load_cached_as(bytes, fingerprint(bytes))
}

/// [`load_cached`] for a file whose [`fingerprint`] is `key`.
fn load_cached_as(bytes: &[u8], key: u64) -> Result<std::sync::Arc<Document>> {
    if bytes.len() < CACHE_MIN_BYTES {
        return load(bytes).map(std::sync::Arc::new);
    }
    let slot: DocSlot = {
        let Ok(mut cache) = DOC_CACHE.lock() else { return load(bytes).map(std::sync::Arc::new) };
        if let Some((_, _, slot)) = cache.iter().find(|(k, n, _)| *k == key && *n == bytes.len()) {
            std::sync::Arc::clone(slot)
        } else {
            let slot: DocSlot = std::sync::Arc::default();
            cache.push((key, bytes.len(), std::sync::Arc::clone(&slot)));
            while cache.len() > CACHE_MAX_DOCS || (cache.len() > 1 && cache.iter().map(|(_, n, _)| *n).sum::<usize>() > CACHE_MAX_BYTES) {
                cache.remove(0);
            }
            slot
        }
    };
    // Other threads wanting the same file wait for this parse instead of parsing it again.
    match slot.get_or_init(|| load(bytes).map(std::sync::Arc::new).map_err(|e| e.to_string())) {
        Ok(doc) => Ok(std::sync::Arc::clone(doc)),
        Err(e) => {
            if let Ok(mut cache) = DOC_CACHE.lock() {
                cache.retain(|(k, n, _)| !(*k == key && *n == bytes.len()));
            }
            Err(IoError::Format(e.clone()))
        }
    }
}

/// The words a file's pages print as text, by content: `(fingerprint, length, words)`.
type WordsSlot = std::sync::Arc<std::sync::OnceLock<std::sync::Arc<Vec<String>>>>;
static SET_WORDS: std::sync::Mutex<Vec<(u64, usize, WordsSlot)>> = std::sync::Mutex::new(Vec::new());

/// Most pages of a file whose text [`set_words`] reads, and the most a page's content may
/// decompress to for it.
const MAX_SET_WORD_PAGES: usize = 2_000;
const MAX_SET_PAGE_BYTES: usize = 64 << 20;
/// Most words [`set_words`] keeps of a file.
const MAX_SET_WORDS: usize = 20_000;

/// The words every page of `bytes`'s file prints as text (its text layer, hidden copies too),
/// each once, in order: the vocabulary a page of the set lettered in strokes is read against
/// ([`crate::pdf_lexicon`], Q6905). Read once per file while it is among the last few read; the
/// same for every page, whichever is read first.
fn set_words(bytes: &[u8], doc: &Document) -> std::sync::Arc<Vec<String>> {
    let key = fingerprint(bytes);
    let slot: WordsSlot = {
        let Ok(mut cache) = SET_WORDS.lock() else { return std::sync::Arc::default() };
        if let Some((_, _, slot)) = cache.iter().find(|(k, n, _)| *k == key && *n == bytes.len()) {
            std::sync::Arc::clone(slot)
        } else {
            let slot: WordsSlot = std::sync::Arc::default();
            cache.push((key, bytes.len(), std::sync::Arc::clone(&slot)));
            while cache.len() > CACHE_MAX_DOCS {
                cache.remove(0);
            }
            slot
        }
    };
    let words = slot.get_or_init(|| {
        let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for n in doc.get_pages().into_keys().take(MAX_SET_WORD_PAGES) {
            let Ok(text) = doc.extract_text_with_limit(&[n], MAX_SET_PAGE_BYTES) else { continue };
            for w in text.split_whitespace() {
                if seen.len() >= MAX_SET_WORDS {
                    break;
                }
                let w = w.trim_matches(|c: char| !c.is_alphanumeric());
                if w.chars().count() >= 2 && w.chars().count() <= 24 && w.chars().any(char::is_alphabetic) {
                    seen.insert(w.to_uppercase());
                }
            }
        }
        std::sync::Arc::new(seen.into_iter().collect())
    });
    std::sync::Arc::clone(words)
}

/// Whether the parsed file of `bytes` is kept for the next pages ([`load_cached`]).
pub fn is_cached(bytes: &[u8]) -> bool {
    let key = fingerprint(bytes);
    DOC_CACHE.lock().is_ok_and(|cache| cache.iter().any(|(k, n, _)| *k == key && *n == bytes.len()))
}

/// Forget the parsed files kept for the next pages (their memory is freed once no read uses them).
pub fn clear_cache() {
    if let Ok(mut cache) = DOC_CACHE.lock() {
        cache.clear();
    }
}

/// Forget the page readings kept for the next reads of the same pages ([`read_json`]).
pub fn clear_page_cache() {
    if let Ok(mut cache) = PAGE_CACHE.lock() {
        cache.clear();
    }
}

fn err(m: impl Into<String>) -> IoError {
    IoError::Format(format!("PDF: {}", m.into()))
}

// ---------------------------------------------------------------------------------------------
// Graphics state and painted output
// ---------------------------------------------------------------------------------------------

/// PDF matrix [a b c d e f]: x' = a x + c y + e, y' = b x + d y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
struct M([f64; 6]);

impl M {
    const ID: M = M([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    /// `self` then `o` (PDF's `self × o`).
    fn then(self, o: M) -> M {
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = o.0;
        M([a * a2 + b * c2, a * b2 + b * d2, c * a2 + d * c2, c * b2 + d * d2, e * a2 + f * c2 + e2, e * b2 + f * d2 + f2])
    }
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }
    /// The mean scale (line widths, text heights).
    fn scale(&self) -> f64 {
        let [a, b, c, d, ..] = self.0;
        (a * d - b * c).abs().sqrt()
    }
    fn finite(&self) -> bool {
        self.0.iter().all(|v| v.is_finite())
    }
}

#[derive(Clone)]
struct Gs {
    ctm: M,
    stroke: [f64; 3],
    fill: [f64; 3],
    width: f64,
    /// Components the current non-stroking / stroking colour space takes (1 gray, 3 RGB, 4 CMYK).
    fill_n: usize,
    stroke_n: usize,
    /// The clipping outline set with W/W* (sheet points); fills are clipped to its box, and a
    /// fill covering it draws the outline itself (logos and lettering exported as clip + fill).
    clip: Option<std::rc::Rc<Vec<Vec<(f64, f64)>>>>,
    /// Constant alpha (ExtGState ca / CA).
    fill_alpha: f64,
    stroke_alpha: f64,
    /// Painted with a darkening blend mode (ExtGState BM Multiply or Darken: a reviewer's
    /// highlight): on white paper its colour only tints what is under it.
    under: bool,
}

impl Default for Gs {
    fn default() -> Self {
        Gs {
            ctm: M::ID,
            stroke: [0.0; 3],
            fill: [0.0; 3],
            width: 1.0,
            fill_n: 1,
            stroke_n: 1,
            clip: None,
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            under: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Pen {
    rgb: [u8; 3],
    /// Line weight in hundredths of a millimetre on the sheet (0 for fills and text).
    lw: u16,
    /// Transparency percent (0 = opaque), from the PDF's constant alpha.
    transp: u8,
}

struct Stroke {
    pts: Vec<(f64, f64)>,
    closed: bool,
    pen: Pen,
    layer: Option<String>,
    /// From a curve (Bézier) of 4 segments forming a closed loop: a circle candidate.
    curve_loop: bool,
    /// Drawn with four or more curves that end where they start (closed or not): CAD geometry
    /// (a circle, a symbol's round outline); plot fonts flatten their arcs into lines.
    curved_loop: bool,
    /// Painting order on the page.
    order: usize,
}

struct Fill {
    loops: Vec<Vec<(f64, f64)>>,
    pen: Pen,
    layer: Option<String>,
    order: usize,
    /// Filled by the even-odd rule (`f*`), else non-zero winding.
    even_odd: bool,
    /// Painted with a darkening blend mode ([`Gs::under`]): drawn under the page's other
    /// objects, so the lettering it highlights stays legible.
    under: bool,
}

/// A raster image painted on the page: its pixels and where the unit square of image space
/// lands (`ctm`, sheet points; row 0 of the pixels at the top, y = 1).
struct ImageOut {
    ctm: M,
    raster: std::sync::Arc<cadaddy_render::images::Raster>,
    layer: Option<String>,
    clip: Option<std::rc::Rc<Vec<Vec<(f64, f64)>>>>,
    /// Transparency percent from the constant fill alpha.
    transp: u8,
    order: usize,
}

/// Pixel memory images of one page may take.
const MAX_IMAGE_BYTES: usize = 1 << 30;

struct TextOut {
    at: (f64, f64),
    /// Where the text's advance ends (the next character would start), sheet points.
    end: (f64, f64),
    height: f64,
    rotation: f64,
    width_factor: f64,
    value: String,
    pen: Pen,
    layer: Option<String>,
    /// (text style, TrueType file) when the PDF font has one.
    style: Option<(String, String)>,
    order: usize,
}

#[derive(Default)]
struct Out {
    strokes: Vec<Stroke>,
    fills: Vec<Fill>,
    texts: Vec<TextOut>,
    images: Vec<ImageOut>,
    /// Pictures decoded only to read the tables they print (images not wanted).
    pictures: Vec<ImageOut>,
    /// Images left out, by why.
    image_failures: BTreeMap<&'static str, usize>,
    /// Pixel bytes held by `images` (bounded: [`MAX_IMAGE_BYTES`]).
    image_bytes: usize,
    /// The next painting-order number.
    seq: usize,
    ops: usize,
    /// Most operations decoded and held at once (one piece of a content stream, [`Operations`]).
    ops_held: usize,
    clipped_ops: usize,
    /// Painting-order numbers of what Type3 glyph procedures drew (lettering, not linework).
    glyph_orders: HashSet<usize>,
}

fn to_rgb(c: &[f64]) -> [f64; 3] {
    let k = |v: f64| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
    match c {
        [g] => [k(*g); 3],
        [r, g, b] => [k(*r), k(*g), k(*b)],
        [cy, m, y, bk] => [(1.0 - k(*cy)) * (1.0 - k(*bk)), (1.0 - k(*m)) * (1.0 - k(*bk)), (1.0 - k(*y)) * (1.0 - k(*bk))],
        _ => [0.0; 3],
    }
}

/// Transparency percent from an alpha (1 = opaque); CAD transparency stops at 90 %.
fn transp(alpha: f64) -> u8 {
    if !alpha.is_finite() {
        return 0;
    }
    ((1.0 - alpha.clamp(0.0, 1.0)) * 100.0).round().clamp(0.0, 90.0) as u8
}

/// Whether an ExtGState blend mode (`BM`: a name, or a list of them, the first one the reader
/// knows applying) only darkens what lies under it: Multiply or Darken. On white paper such a
/// fill shows its colour and lets the lettering under it through.
fn darkens(doc: &Document, bm: &Object) -> bool {
    match deref(doc, bm) {
        Object::Name(n) => matches!(n.as_slice(), b"Multiply" | b"Darken"),
        Object::Array(a) => a.iter().take(16).find_map(|o| deref(doc, o).as_name().ok()).is_some_and(|n| matches!(n, b"Multiply" | b"Darken")),
        _ => false,
    }
}

fn rgb8(c: [f64; 3]) -> [u8; 3] {
    c.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Standard lineweights, hundredths of a millimetre.
const LINEWEIGHTS: [u16; 24] = [0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200, 211];

fn lineweight(width_pt: f64) -> u16 {
    let mm100 = width_pt.max(0.0) * 25.4 / 72.0 * 100.0;
    LINEWEIGHTS.iter().copied().min_by(|a, b| (f64::from(*a) - mm100).abs().total_cmp(&(f64::from(*b) - mm100).abs())).unwrap_or(0)
}

fn num(o: &Object) -> Option<f64> {
    match o {
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(f64::from(*r)),
        _ => None,
    }
    .filter(|v| v.is_finite())
}

fn nums(ops: &[Object]) -> Vec<f64> {
    ops.iter().filter_map(num).collect()
}

// ---------------------------------------------------------------------------------------------
// Fonts
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Font {
    /// Character code → text, from the ToUnicode CMap.
    map: HashMap<u32, String>,
    /// Codes are two bytes (composite fonts, or a 2-byte codespace).
    two_byte: bool,
    /// Glyph widths in text space × 1000.
    widths: HashMap<u32, f64>,
    default_width: f64,
    /// The CAD text style for the font: (style name, TrueType font file); `None` keeps Standard.
    style: Option<(String, String)>,
    /// Character code → text, from the glyph names of the font's `/Differences` (a simple font
    /// without a ToUnicode entry for the code).
    names: HashMap<u32, String>,
    /// A Type3 font's own glyphs.
    type3: Option<Type3>,
}

/// What a Type3 font draws its glyphs with: content streams in glyph space.
struct Type3 {
    /// FontMatrix: glyph space → text space.
    matrix: M,
    /// The glyph procedure of each code the font's encoding names.
    procs: HashMap<u32, std::sync::Arc<Vec<u8>>>,
    /// The top of each glyph's box (`d1`'s upper y) in text space: its height above the baseline.
    tops: HashMap<u32, f64>,
    /// The resources the glyph procedures use (the page's when the font has none).
    resources: Option<std::sync::Arc<Dictionary>>,
}

/// Bytes of glyph procedures one Type3 font may hold.
const MAX_TYPE3_BYTES: usize = 16 << 20;

/// The glyph names of a simple font's encoding by code (`/Encoding << /Differences [code /name
/// /name … code /name …] >>`).
fn differences(doc: &Document, fd: &Dictionary) -> HashMap<u32, Vec<u8>> {
    let mut out = HashMap::new();
    let Some(Object::Dictionary(enc)) = dict_get(doc, fd, b"Encoding") else { return out };
    let Some(Object::Array(diffs)) = dict_get(doc, enc, b"Differences") else { return out };
    let mut code = 0u32;
    for o in diffs.iter().take(4096) {
        match deref(doc, o) {
            Object::Name(n) => {
                if code <= 0xFFFF {
                    out.insert(code, n.clone());
                }
                code = code.saturating_add(1);
            }
            o => {
                if let Some(c) = num(o).filter(|c| (0.0..=65_535.0).contains(c)) {
                    code = c as u32;
                }
            }
        }
    }
    out
}

/// A glyph procedure's `d0` / `d1` (its first operator, set apart: the content parser reads
/// operator names of letters only, so `d1` would come apart into `d` and a stray `1` that
/// spoils the path after it) and the rest of the procedure. The box is `d1`'s six numbers.
fn glyph_proc(data: &[u8]) -> (Option<[f64; 6]>, Vec<u8>) {
    let mut pos = 0usize;
    let mut operands: Vec<f64> = Vec::new();
    while operands.len() <= 6 {
        while data.get(pos).is_some_and(|b| b.is_ascii_whitespace()) {
            pos += 1;
        }
        let start = pos;
        while data.get(pos).is_some_and(|b| !b.is_ascii_whitespace()) {
            pos += 1;
        }
        let Some(token) = data.get(start..pos).filter(|t| !t.is_empty()) else { break };
        match token {
            b"d0" => return (None, data.get(pos..).unwrap_or_default().to_vec()),
            b"d1" => return (<[f64; 6]>::try_from(operands).ok(), data.get(pos..).unwrap_or_default().to_vec()),
            t => match std::str::from_utf8(t).ok().and_then(|t| t.parse::<f64>().ok()).filter(|v| v.is_finite()) {
                Some(v) => operands.push(v),
                None => break,
            },
        }
    }
    (None, data.to_vec())
}

/// A Type3 font's matrix, glyph procedures (by code, through its encoding's glyph names) and
/// glyph tops.
fn load_type3(doc: &Document, fd: &Dictionary, names: &HashMap<u32, Vec<u8>>) -> Type3 {
    let matrix = dict_get(doc, fd, b"FontMatrix")
        .and_then(|o| o.as_array().ok())
        .map(|a| nums(a))
        .and_then(|v| <[f64; 6]>::try_from(v).ok())
        .map(M)
        .filter(|m| m.finite() && m.scale() > 1e-9)
        .unwrap_or(M([0.001, 0.0, 0.0, 0.001, 0.0, 0.0]));
    let mut t3 = Type3 { matrix, procs: HashMap::new(), tops: HashMap::new(), resources: None };
    t3.resources = dict_get(doc, fd, b"Resources").and_then(|o| o.as_dict().ok()).cloned().map(std::sync::Arc::new);
    let Some(Object::Dictionary(char_procs)) = dict_get(doc, fd, b"CharProcs") else { return t3 };
    let mut bytes = 0usize;
    let mut by_name: HashMap<&[u8], (std::sync::Arc<Vec<u8>>, Option<[f64; 6]>)> = HashMap::new();
    for (&code, name) in names {
        let proc = match by_name.get(name.as_slice()) {
            Some(p) => p.clone(),
            None => {
                let Some(data) = char_procs.get(name).ok().and_then(|o| stream_bytes(doc, o)) else { continue };
                bytes += data.len();
                if bytes > MAX_TYPE3_BYTES {
                    break;
                }
                let (glyph_box, body) = glyph_proc(&data);
                let p = (std::sync::Arc::new(body), glyph_box);
                by_name.insert(name.as_slice(), p.clone());
                p
            }
        };
        // `wx wy llx lly urx ury d1`: the glyph's box (a coloured glyph's `d0` has none)
        if let Some([_, _, _, lly, _, ury]) = proc.1 {
            let (_, top) = matrix.apply(0.0, ury.max(lly));
            let (_, base) = matrix.apply(0.0, 0.0);
            if (top - base).is_finite() {
                t3.tops.insert(code, (top - base).abs());
            }
        }
        t3.procs.insert(code, proc.0);
    }
    t3
}

/// The CAD text style for a PDF font (its BaseFont, subset prefix and all): a style named after
/// the font, using the TrueType file AutoCAD and CADaddy find it by (arial.ttf, arialbd.ttf, …).
fn ttf_style(base: &str) -> Option<(String, String)> {
    let name = base.split_once('+').map_or(base, |(_, n)| n);
    let lower = name.to_ascii_lowercase();
    let bold = lower.contains("bold") || lower.contains("black") || lower.ends_with(",b");
    let italic = lower.contains("italic") || lower.contains("oblique");
    let fam: String = lower.split([',', '-']).next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let fam = fam.trim_end_matches("mt").trim_end_matches("psmt").to_string();
    let (label, file) = match fam.as_str() {
        "arialblack" => ("Arial Black", "ariblk.ttf".to_string()),
        "arialnarrow" => (
            "Arial Narrow",
            match (bold, italic) {
                (true, true) => "arialnbi.ttf",
                (true, false) => "arialnb.ttf",
                (false, true) => "arialni.ttf",
                _ => "arialn.ttf",
            }
            .to_string(),
        ),
        // Swiss 721 is Bitstream's Helvetica, with Arial's widths; Arial is on every system
        "arial" | "helvetica" | "arialmt" | "swiss721bt" | "swiss721" | "swis721bt" => (
            "Arial",
            match (bold, italic) {
                (true, true) => "arialbi.ttf",
                (true, false) => "arialbd.ttf",
                (false, true) => "ariali.ttf",
                _ => "arial.ttf",
            }
            .to_string(),
        ),
        "twcen" => (
            "Tw Cen MT",
            match (bold, italic) {
                (true, true) => "tcbi____.ttf",
                (true, false) => "tcb_____.ttf",
                (false, true) => "tcmi____.ttf",
                _ => "tcm_____.ttf",
            }
            .to_string(),
        ),
        "bradleyhanditc" => ("Bradley Hand ITC", "bradhitc.ttf".to_string()),
        "centurygothic" => ("Century Gothic", if bold { "GOTHICB.TTF" } else { "GOTHIC.TTF" }.to_string()),
        "timesnewroman" | "times" | "timesroman" => ("Times New Roman", if bold { "timesbd.ttf" } else { "times.ttf" }.to_string()),
        "calibri" => ("Calibri", if bold { "calibrib.ttf" } else { "calibri.ttf" }.to_string()),
        "couriernew" | "courier" => ("Courier New", if bold { "courbd.ttf" } else { "cour.ttf" }.to_string()),
        "verdana" => ("Verdana", if bold { "verdanab.ttf" } else { "verdana.ttf" }.to_string()),
        "tahoma" => ("Tahoma", if bold { "tahomabd.ttf" } else { "tahoma.ttf" }.to_string()),
        "" => return None,
        // AutoCAD's own SHX-as-TrueType stand-ins and symbol fonts: keep the default style
        f if f.starts_with("symbol") || f.starts_with("zapf") || f.starts_with("wingding") || f.contains("shx") => return None,
        _ => {
            let fam_name = name.split([',', '-']).next().unwrap_or(name).to_string();
            let styled = if bold { format!("{fam_name} Bold") } else { fam_name.clone() };
            return Some((format!("PDF-{}", styled.replace(' ', "")), styled));
        }
    };
    let style =
        format!("PDF-{}{}{}", label.replace(' ', ""), if bold && label != "Arial Black" { "-Bold" } else { "" }, if italic { "-Italic" } else { "" });
    Some((style, file))
}

fn deref<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(id) => doc.get_object(*id).unwrap_or(o),
        _ => o,
    }
}

fn dict_get<'a>(doc: &'a Document, d: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    d.get(key).ok().map(|o| deref(doc, o))
}

fn stream_bytes(doc: &Document, o: &Object) -> Option<Vec<u8>> {
    match deref(doc, o) {
        Object::Stream(s) => s.decompressed_content_with_limit(MAX_STREAM_BYTES).ok().or_else(|| Some(s.content.clone())),
        _ => None,
    }
}

fn hex_code(s: &str) -> Option<(u32, usize)> {
    let s = s.trim_start_matches('<').trim_end_matches('>');
    if s.is_empty() || s.len() > 8 {
        return None;
    }
    u32::from_str_radix(s, 16).ok().map(|v| (v, s.len().div_ceil(2)))
}

fn utf16_hex(s: &str) -> String {
    let s = s.trim_start_matches('<').trim_end_matches('>');
    let units: Vec<u16> = s.as_bytes().chunks(4).filter_map(|c| std::str::from_utf8(c).ok().and_then(|h| u16::from_str_radix(h, 16).ok())).collect();
    String::from_utf16_lossy(&units)
}

/// Parse a ToUnicode CMap (bfchar, bfrange, codespacerange).
fn parse_cmap(data: &[u8], font: &mut Font) {
    let text = String::from_utf8_lossy(data);
    let tokens: Vec<&str> = text
        .split(|c: char| c.is_whitespace())
        .flat_map(|t| {
            // "<0041><0041>" written together
            let mut parts = Vec::new();
            let mut rest = t;
            while let Some(i) = rest[1.min(rest.len())..].find('<').map(|i| i + 1) {
                if rest.starts_with('<') && i > 0 {
                    parts.push(&rest[..i]);
                    rest = &rest[i..];
                } else {
                    break;
                }
            }
            parts.push(rest);
            parts
        })
        .filter(|t| !t.is_empty())
        .collect();
    let mut i = 0;
    let mut mode = "";
    let mut guard = 0usize;
    while i < tokens.len() && guard < 2_000_000 {
        guard += 1;
        let t = tokens.get(i).copied().unwrap_or("");
        match t {
            "begincodespacerange" | "beginbfchar" | "beginbfrange" => {
                mode = t;
                i += 1;
                continue;
            }
            "endcodespacerange" | "endbfchar" | "endbfrange" => {
                mode = "";
                i += 1;
                continue;
            }
            _ => {}
        }
        match mode {
            "begincodespacerange" => {
                if let Some((_, n)) = hex_code(t) {
                    font.two_byte |= n >= 2;
                }
                i += 1;
            }
            "beginbfchar" => {
                if let (Some((code, n)), Some(dst)) = (hex_code(t), tokens.get(i + 1)) {
                    font.two_byte |= n >= 2;
                    font.map.insert(code, utf16_hex(dst));
                }
                i += 2;
            }
            "beginbfrange" => {
                let (Some((lo, n)), Some((hi, _))) = (hex_code(t), tokens.get(i + 1).and_then(|t| hex_code(t))) else {
                    i += 1;
                    continue;
                };
                font.two_byte |= n >= 2;
                let dst = tokens.get(i + 2).copied().unwrap_or("");
                if dst.starts_with('[') {
                    // [<dst1> <dst2> ...]
                    let mut k = i + 2;
                    let mut code = lo;
                    let mut first = true;
                    while let Some(tok) = tokens.get(k) {
                        let tk = if first { tok.trim_start_matches('[') } else { tok };
                        first = false;
                        let end = tk.ends_with(']');
                        let tk = tk.trim_end_matches(']');
                        if !tk.is_empty() && code <= hi {
                            font.map.insert(code, utf16_hex(tk));
                            code += 1;
                        }
                        k += 1;
                        if end {
                            break;
                        }
                    }
                    i = k;
                } else {
                    let base: Vec<u16> = {
                        let s = utf16_hex(dst);
                        s.encode_utf16().collect()
                    };
                    if hi >= lo && hi - lo < 65_536 {
                        for (n, code) in (lo..=hi).enumerate() {
                            let mut u = base.clone();
                            if let Some(last) = u.last_mut() {
                                *last = last.wrapping_add(u16::try_from(n).unwrap_or(0));
                            }
                            font.map.insert(code, String::from_utf16_lossy(&u));
                        }
                    }
                    i += 3;
                }
            }
            _ => i += 1,
        }
    }
}

fn load_font(doc: &Document, fd: &Dictionary) -> Font {
    let mut font = Font { default_width: 500.0, ..Font::default() };
    if let Some(Object::Name(base)) = dict_get(doc, fd, b"BaseFont") {
        font.style = ttf_style(&String::from_utf8_lossy(base));
    }
    let subtype = dict_get(doc, fd, b"Subtype").and_then(|o| o.as_name().ok()).unwrap_or(b"");
    if subtype != b"Type0" {
        let names = differences(doc, fd);
        font.names = names.iter().filter_map(|(&c, n)| crate::pdf_glyphs::glyph_name_text(&String::from_utf8_lossy(n)).map(|t| (c, t))).collect();
        if subtype == b"Type3" {
            font.type3 = Some(load_type3(doc, fd, &names));
            font.style = None;
        }
    }
    if subtype == b"Type0" {
        font.two_byte = true;
        font.default_width = 1000.0;
        if let Some(Object::Array(desc)) = dict_get(doc, fd, b"DescendantFonts")
            && let Some(Object::Dictionary(cid)) = desc.first().map(|o| deref(doc, o))
        {
            if let Some(dw) = dict_get(doc, cid, b"DW").and_then(num) {
                font.default_width = dw;
            }
            if let Some(Object::Array(w)) = dict_get(doc, cid, b"W") {
                // c [w1 w2 ...] | c_first c_last w
                let mut k = 0;
                while k < w.len() && k < 200_000 {
                    let Some(c) = w.get(k).and_then(num) else { break };
                    match w.get(k + 1).map(|o| deref(doc, o)) {
                        Some(Object::Array(ws)) => {
                            for (n, x) in ws.iter().filter_map(num).enumerate() {
                                font.widths.insert(c as u32 + n as u32, x);
                            }
                            k += 2;
                        }
                        Some(o) => {
                            let (Some(last), Some(x)) = (num(o), w.get(k + 2).and_then(num)) else { break };
                            let (c0, c1) = (c as u32, (last as u32).min(c as u32 + 65_535));
                            for code in c0..=c1 {
                                font.widths.insert(code, x);
                            }
                            k += 3;
                        }
                        None => break,
                    }
                }
            }
        }
    } else {
        let first = dict_get(doc, fd, b"FirstChar").and_then(num).filter(|c| (0.0..=65_535.0).contains(c)).unwrap_or(0.0) as u32;
        // a Type3 font's widths are in its glyph space (FontMatrix maps them to text space)
        let per_mille = font.type3.as_ref().map_or(1.0, |t| t.matrix.0[0].hypot(t.matrix.0[1]) * 1000.0);
        if let Some(Object::Array(ws)) = dict_get(doc, fd, b"Widths") {
            for (n, x) in ws.iter().take(65_536).map(|o| deref(doc, o)).filter_map(num).enumerate() {
                font.widths.insert(first + n as u32, x * per_mille);
            }
        }
        if let Some(Object::Dictionary(desc)) = dict_get(doc, fd, b"FontDescriptor")
            && let Some(mw) = dict_get(doc, desc, b"MissingWidth").and_then(num)
            && mw > 0.0
        {
            font.default_width = mw;
        }
    }
    if let Some(o) = fd.get(b"ToUnicode").ok()
        && let Some(data) = stream_bytes(doc, o)
    {
        parse_cmap(&data, &mut font);
    }
    // A simple font's codes are one byte each, whatever code space its ToUnicode CMap declares
    // (some writers declare <0000> <FFFF> and map single bytes): only a composite font's are two.
    if subtype != b"Type0" {
        font.two_byte = false;
    }
    font
}

/// Character codes of a shown string.
fn codes(font: &Font, bytes: &[u8]) -> Vec<u32> {
    if font.two_byte {
        bytes.chunks(2).map(|c| c.iter().fold(0u32, |a, b| (a << 8) | u32::from(*b))).collect()
    } else {
        bytes.iter().map(|b| u32::from(*b)).collect()
    }
}

/// WinAnsi codes 0x80–0x9F that differ from Latin-1.
fn win_ansi(c: u32) -> char {
    const HI: [u16; 32] = [
        0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C,
        0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
    ];
    if (0x80..0xA0).contains(&c) {
        let u = HI.get((c - 0x80) as usize).copied().unwrap_or(0);
        return char::from_u32(u32::from(u)).filter(|_| u != 0).unwrap_or('?');
    }
    char::from_u32(c).unwrap_or('?')
}

fn decode(font: &Font, code: u32) -> String {
    match font.map.get(&code).or_else(|| font.names.get(&code)) {
        Some(s) => s.clone(),
        None if font.two_byte => String::new(),
        // a Type3 glyph nothing names is only its drawing (see `Interp::show_text`)
        None if font.type3.is_some() => String::new(),
        None => win_ansi(code).to_string(),
    }
}

/// Whether a code of `font` decodes to text (its ToUnicode map or a glyph name says what it is).
fn decodes(font: &Font, code: u32) -> bool {
    font.map.contains_key(&code) || font.names.contains_key(&code) || (font.type3.is_none() && !font.two_byte)
}

// ---------------------------------------------------------------------------------------------
// The content-stream interpreter
// ---------------------------------------------------------------------------------------------

struct Interp<'a> {
    doc: &'a Document,
    out: Out,
    fonts: HashMap<ObjectId, Font>,
    /// Optional content group names by object id.
    ocg_names: HashMap<ObjectId, String>,
    want_text: bool,
    want_images: bool,
    /// Decode the pictures big enough to hold a table (into [`Out::pictures`]) when images
    /// aren't wanted, for reading tables printed as pictures.
    want_pictures: bool,
    /// Everything drawn goes on this layer (annotations).
    force_layer: Option<String>,
    /// About how many bytes of a content stream are decoded at once ([`CONTENT_PIECE_BYTES`]).
    piece_bytes: usize,
}

/// The operations of a content stream, decoded a piece at a time ([`content_pieces`]) as they
/// are read. Decoded whole, a dense sheet's stream (tens of MB) is millions of operations held
/// at once, several times the size of the drawing read from them; a print set's dense civil
/// sheet took 0.85 GB for a moment that way.
///
/// The operations are those of decoding the whole stream: where a piece doesn't decode to its
/// end (damaged data), the stream ends with the operations before the damage, as it would.
/// One difference: an inline image whose dictionary is damaged makes the library refuse the
/// whole stream, and here the pieces before it are kept.
struct Operations<'a> {
    pieces: std::vec::IntoIter<&'a [u8]>,
    ops: std::vec::IntoIter<lopdf::content::Operation>,
    /// Operations of the piece decoded now.
    held: usize,
    /// A piece didn't decode to its end: nothing after it is read.
    stopped: bool,
}

impl<'a> Operations<'a> {
    fn new(data: &'a [u8], piece_bytes: usize) -> Self {
        Operations { pieces: content_pieces(data, piece_bytes).into_iter(), ops: Vec::new().into_iter(), held: 0, stopped: false }
    }
}

impl Iterator for Operations<'_> {
    type Item = lopdf::content::Operation;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(op) = self.ops.next() {
                return Some(op);
            }
            if self.stopped {
                return None;
            }
            let piece = self.pieces.next()?;
            let ops = match Content::decode_strict(piece) {
                Ok(c) => c.operations,
                Err(_) => {
                    self.stopped = true;
                    Content::decode(piece).map(|c| c.operations).unwrap_or_default()
                }
            };
            self.held = ops.len();
            self.ops = ops.into_iter();
        }
    }
}

/// A content stream cut into pieces of about `size` bytes that decode, one after another, to the
/// operations the whole stream does: each cut comes after an operator and the white space after
/// it, never inside a string, an array, a dictionary or a comment. Inline image data is binary,
/// so from the first inline image on the rest of the stream is one piece.
fn content_pieces(data: &[u8], size: usize) -> Vec<&[u8]> {
    // PDF white space and delimiters; every other byte is a regular character.
    let regular = |b: u8| !matches!(b, 0 | b'\t' | b'\n' | 12 | b'\r' | b' ' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%');
    let mut pieces = Vec::new();
    let (mut start, mut i, mut depth) = (0usize, 0usize, 0usize);
    while let Some(&c) = data.get(i) {
        match c {
            // a comment, to the end of its line
            b'%' => {
                while data.get(i).is_some_and(|b| !matches!(b, b'\r' | b'\n')) {
                    i += 1;
                }
            }
            // a string: balanced parentheses, a backslash escapes the byte after it
            b'(' => {
                let mut open = 0usize;
                while let Some(&b) = data.get(i) {
                    i += 1;
                    match b {
                        b'\\' => i += 1,
                        b'(' => open += 1,
                        b')' => {
                            open = open.saturating_sub(1);
                            if open == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            b'<' if data.get(i + 1) == Some(&b'<') => {
                depth += 1;
                i += 2;
            }
            b'>' if data.get(i + 1) == Some(&b'>') => {
                depth = depth.saturating_sub(1);
                i += 2;
            }
            // a hex string
            b'<' => {
                while let Some(&b) = data.get(i) {
                    i += 1;
                    if b == b'>' {
                        break;
                    }
                }
            }
            b'[' => {
                depth += 1;
                i += 1;
            }
            b']' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            // a name: the slash and its characters
            b'/' => {
                i += 1;
                while data.get(i).is_some_and(|&b| regular(b)) {
                    i += 1;
                }
            }
            c if regular(c) => {
                let from = i;
                while data.get(i).is_some_and(|&b| regular(b)) {
                    i += 1;
                }
                let word = data.get(from..i).unwrap_or_default();
                if word == b"BI" {
                    break;
                }
                // An operator as the library reads one (letters, `*`, `'` and `"`), not a word
                // its operands start with (`true`, `false`, `null`).
                let operator = depth == 0
                    && word.iter().all(|b| b.is_ascii_alphabetic() || b"*'\"".contains(b))
                    && ![&b"true"[..], b"false", b"null"].iter().any(|w| word.starts_with(w));
                if operator
                    && i - start >= size
                    && data.get(i).is_some_and(|b| b" \t\r\n".contains(b))
                    && let Some(piece) = data.get(start..=i)
                {
                    pieces.push(piece);
                    start = i + 1;
                }
            }
            _ => i += 1,
        }
    }
    if let Some(rest) = data.get(start..).filter(|r| !r.is_empty()) {
        pieces.push(rest);
    }
    pieces
}

struct TextState {
    font: Option<ObjectId>,
    size: f64,
    char_space: f64,
    word_space: f64,
    hscale: f64,
    leading: f64,
    rise: f64,
    /// Text rendering mode (Tr): 3 and 7 are invisible (the searchable copy of lettering the
    /// PDF draws as linework).
    render: i64,
    tm: M,
    tlm: M,
}

impl Default for TextState {
    fn default() -> Self {
        TextState { font: None, size: 0.0, char_space: 0.0, word_space: 0.0, hscale: 1.0, leading: 0.0, rise: 0.0, render: 0, tm: M::ID, tlm: M::ID }
    }
}

#[derive(Clone, Copy)]
enum Seg {
    Move(f64, f64),
    Line(f64, f64),
    Curve(f64, f64, f64, f64, f64, f64),
    Close,
}

impl<'a> Interp<'a> {
    fn font(&mut self, id: ObjectId) -> &Font {
        if !self.fonts.contains_key(&id) {
            let f = match self.doc.get_object(id) {
                Ok(Object::Dictionary(d)) => load_font(self.doc, d),
                _ => Font { default_width: 500.0, ..Font::default() },
            };
            self.fonts.insert(id, f);
        }
        static EMPTY: std::sync::OnceLock<Font> = std::sync::OnceLock::new();
        self.fonts.get(&id).unwrap_or_else(|| EMPTY.get_or_init(Font::default))
    }

    fn run(&mut self, data: &[u8], resources: Option<&Dictionary>, gs0: Gs, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let mut ops = Operations::new(data, self.piece_bytes);
        // lopdf drops filtered inline images: read them from the bytes (the n-th BI is the n-th)
        let inline = if self.want_images { crate::pdf_image::scan_inline(data, resources, self.doc) } else { Vec::new() };
        let mut inline_at = 0usize;
        let mut gs = gs0;
        let mut stack: Vec<Gs> = Vec::new();
        let mut path: Vec<Seg> = Vec::new();
        let mut ts = TextState::default();
        let mut ocg: Vec<Option<String>> = Vec::new();
        let mut clip_pending = false;
        while let Some(op) = ops.next() {
            self.out.ops += 1;
            self.out.ops_held = self.out.ops_held.max(ops.held);
            if self.out.ops > MAX_OPS {
                return;
            }
            let a = &op.operands;
            let n = nums(a);
            match op.operator.as_str() {
                "q" => {
                    if stack.len() < 256 {
                        stack.push(gs.clone());
                    }
                }
                "Q" => {
                    if let Some(g) = stack.pop() {
                        gs = g;
                    }
                }
                "cm" => {
                    if let [a, b, c, d, e, f] = n[..] {
                        let m = M([a, b, c, d, e, f]).then(gs.ctm);
                        if m.finite() {
                            gs.ctm = m;
                        }
                    }
                }
                "w" => {
                    if let Some(w) = n.first() {
                        gs.width = *w;
                    }
                }
                // graphics state parameters: line width and constant alpha
                "gs" => {
                    if let Some(Object::Name(nm)) = a.first()
                        && let Some(Object::Dictionary(eg)) = resources
                            .and_then(|r| dict_get(self.doc, r, b"ExtGState"))
                            .and_then(|e| e.as_dict().ok())
                            .and_then(|e| e.get(nm).ok())
                            .map(|o| deref(self.doc, o))
                    {
                        if let Some(v) = dict_get(self.doc, eg, b"ca").and_then(num) {
                            gs.fill_alpha = v;
                        }
                        if let Some(v) = dict_get(self.doc, eg, b"CA").and_then(num) {
                            gs.stroke_alpha = v;
                        }
                        if let Some(v) = dict_get(self.doc, eg, b"LW").and_then(num) {
                            gs.width = v;
                        }
                        if let Some(bm) = dict_get(self.doc, eg, b"BM") {
                            gs.under = darkens(self.doc, bm);
                        }
                    }
                }
                "G" => gs.stroke = to_rgb(&n),
                "g" => gs.fill = to_rgb(&n),
                "RG" => gs.stroke = to_rgb(&n),
                "rg" => gs.fill = to_rgb(&n),
                "K" => gs.stroke = to_rgb(&n),
                "k" => gs.fill = to_rgb(&n),
                "CS" | "cs" => {
                    let comps = a.first().and_then(|o| o.as_name().ok()).map_or(1, |name| match name {
                        b"DeviceRGB" | b"CalRGB" => 3,
                        b"DeviceCMYK" => 4,
                        b"DeviceGray" | b"CalGray" => 1,
                        _ => 3,
                    });
                    if op.operator == "CS" {
                        gs.stroke_n = comps;
                        gs.stroke = [0.0; 3];
                    } else {
                        gs.fill_n = comps;
                        gs.fill = [0.0; 3];
                    }
                }
                "SC" | "SCN" => {
                    if n.len() >= gs.stroke_n.min(4) && !n.is_empty() {
                        gs.stroke = to_rgb(&n[..n.len().min(4)]);
                    }
                }
                "sc" | "scn" => {
                    if n.len() >= gs.fill_n.min(4) && !n.is_empty() {
                        gs.fill = to_rgb(&n[..n.len().min(4)]);
                    }
                }
                // path construction
                "m" => {
                    if let [x, y] = n[..] {
                        path.push(Seg::Move(x, y));
                    }
                }
                "l" => {
                    if let [x, y] = n[..] {
                        path.push(Seg::Line(x, y));
                    }
                }
                "c" => {
                    if let [x1, y1, x2, y2, x3, y3] = n[..] {
                        path.push(Seg::Curve(x1, y1, x2, y2, x3, y3));
                    }
                }
                "v" => {
                    if let [x2, y2, x3, y3] = n[..] {
                        let (x0, y0) = current(&path);
                        path.push(Seg::Curve(x0, y0, x2, y2, x3, y3));
                    }
                }
                "y" => {
                    if let [x1, y1, x3, y3] = n[..] {
                        path.push(Seg::Curve(x1, y1, x3, y3, x3, y3));
                    }
                }
                "h" => path.push(Seg::Close),
                "re" => {
                    if let [x, y, w, h] = n[..] {
                        path.extend([Seg::Move(x, y), Seg::Line(x + w, y), Seg::Line(x + w, y + h), Seg::Line(x, y + h), Seg::Close]);
                    }
                }
                "W" | "W*" => clip_pending = true,
                // painting
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "n" => {
                    let o = op.operator.as_str();
                    if matches!(o, "s" | "b" | "b*") {
                        path.push(Seg::Close);
                    }
                    let layer = self.force_layer.clone().or_else(|| ocg.iter().rev().find_map(|l| l.clone()));
                    if clip_pending {
                        // the new clip applies to what follows (and is popped with Q)
                        let loops: Vec<Vec<(f64, f64)>> = flatten(&path, &gs.ctm).into_iter().map(|s| s.0).filter(|l| l.len() >= 3).collect();
                        if !loops.is_empty() {
                            // nested rectangular clips (viewport inside viewport): their intersection
                            let new = match (gs.clip.as_deref().and_then(|c| clip_rect(c)), clip_rect(&loops)) {
                                (Some(a), Some(b)) => {
                                    let r = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
                                    if r[0] < r[2] && r[1] < r[3] {
                                        vec![vec![(r[0], r[1]), (r[2], r[1]), (r[2], r[3]), (r[0], r[3])]]
                                    } else {
                                        loops
                                    }
                                }
                                _ => loops,
                            };
                            gs.clip = Some(std::rc::Rc::new(new));
                        }
                    }
                    if o != "n" {
                        let fill = matches!(o, "f" | "F" | "f*" | "B" | "B*" | "b" | "b*");
                        let stroke = matches!(o, "S" | "s" | "B" | "B*" | "b" | "b*");
                        self.paint(&path, &gs, fill, stroke, layer, matches!(o, "f*" | "B*" | "b*"));
                    }
                    path.clear();
                    clip_pending = false;
                }
                // optional content (PDF layers)
                "BDC" => {
                    let mut name = None;
                    if a.first().and_then(|o| o.as_name().ok()) == Some(b"OC".as_slice()) {
                        let prop = a.get(1);
                        let ocg_obj = match prop {
                            Some(Object::Name(nm)) => resources
                                .and_then(|r| dict_get(self.doc, r, b"Properties"))
                                .and_then(|p| p.as_dict().ok())
                                .and_then(|p| p.get(nm).ok()),
                            Some(o) => Some(o),
                            None => None,
                        };
                        if let Some(Object::Reference(id)) = ocg_obj {
                            name = self.ocg_names.get(id).cloned();
                        }
                    }
                    ocg.push(name);
                }
                "BMC" => ocg.push(None),
                "EMC" => {
                    ocg.pop();
                }
                // text
                "BT" => {
                    ts.tm = M::ID;
                    ts.tlm = M::ID;
                }
                "Tf" => {
                    if let (Some(Object::Name(nm)), Some(size)) = (a.first(), a.get(1).and_then(num)) {
                        ts.size = size;
                        ts.font = resources
                            .and_then(|r| dict_get(self.doc, r, b"Font"))
                            .and_then(|f| f.as_dict().ok())
                            .and_then(|f| f.get(nm).ok())
                            .and_then(|o| o.as_reference().ok());
                    }
                }
                "Tc" => ts.char_space = n.first().copied().unwrap_or(0.0),
                "Tw" => ts.word_space = n.first().copied().unwrap_or(0.0),
                "Tz" => ts.hscale = n.first().copied().unwrap_or(100.0) / 100.0,
                "TL" => ts.leading = n.first().copied().unwrap_or(0.0),
                "Ts" => ts.rise = n.first().copied().unwrap_or(0.0),
                "Tr" => ts.render = n.first().map_or(0, |v| *v as i64),
                "Td" | "TD" => {
                    if let [tx, ty] = n[..] {
                        if op.operator == "TD" {
                            ts.leading = -ty;
                        }
                        ts.tlm = M([1.0, 0.0, 0.0, 1.0, tx, ty]).then(ts.tlm);
                        ts.tm = ts.tlm;
                    }
                }
                "Tm" => {
                    if let [a, b, c, d, e, f] = n[..] {
                        let m = M([a, b, c, d, e, f]);
                        if m.finite() {
                            ts.tlm = m;
                            ts.tm = m;
                        }
                    }
                }
                "T*" => {
                    ts.tlm = M([1.0, 0.0, 0.0, 1.0, 0.0, -ts.leading]).then(ts.tlm);
                    ts.tm = ts.tlm;
                }
                "Tj" | "'" | "\"" | "TJ" => {
                    if op.operator == "'" || op.operator == "\"" {
                        if op.operator == "\"" {
                            ts.word_space = n.first().copied().unwrap_or(ts.word_space);
                            ts.char_space = n.get(1).copied().unwrap_or(ts.char_space);
                        }
                        ts.tlm = M([1.0, 0.0, 0.0, 1.0, 0.0, -ts.leading]).then(ts.tlm);
                        ts.tm = ts.tlm;
                    }
                    let mut parts: Vec<(Vec<u8>, f64)> = Vec::new();
                    match op.operator.as_str() {
                        "TJ" => {
                            if let Some(Object::Array(items)) = a.first() {
                                let mut adj = 0.0;
                                for it in items {
                                    match it {
                                        Object::String(s, _) => {
                                            parts.push((s.clone(), adj));
                                            adj = 0.0;
                                        }
                                        o => adj += num(o).unwrap_or(0.0),
                                    }
                                }
                            }
                        }
                        _ => {
                            if let Some(Object::String(s, _)) = a.last() {
                                parts.push((s.clone(), 0.0));
                            }
                        }
                    }
                    // invisible text goes on its own layer, off: the sheet shows the lettering once
                    let layer = if matches!(ts.render, 3 | 7) {
                        Some(HIDDEN_TEXT_LAYER.to_string())
                    } else {
                        self.force_layer.clone().or_else(|| ocg.iter().rev().find_map(|l| l.clone()))
                    };
                    self.show_text(&mut ts, &gs, &parts, layer, resources, depth);
                }
                // form XObjects
                "Do" => {
                    let Some(Object::Name(nm)) = a.first() else { continue };
                    let Some(xo) =
                        resources.and_then(|r| dict_get(self.doc, r, b"XObject")).and_then(|x| x.as_dict().ok()).and_then(|x| x.get(nm).ok())
                    else {
                        continue;
                    };
                    let Object::Stream(st) = deref(self.doc, xo) else { continue };
                    match st.dict.get(b"Subtype").ok().and_then(|o| o.as_name().ok()) {
                        Some(b"Form") => {
                            let m = st
                                .dict
                                .get(b"Matrix")
                                .ok()
                                .and_then(|o| deref(self.doc, o).as_array().ok())
                                .map(|arr| nums(arr))
                                .and_then(|v| <[f64; 6]>::try_from(v).ok())
                                .map(M)
                                .unwrap_or(M::ID);
                            let mut g = gs.clone();
                            g.ctm = m.then(gs.ctm);
                            let res = st.dict.get(b"Resources").ok().and_then(|o| deref(self.doc, o).as_dict().ok()).or(resources);
                            let data = st.decompressed_content_with_limit(MAX_STREAM_BYTES).unwrap_or_else(|_| st.content.clone());
                            self.run(&data, res, g, depth + 1);
                        }
                        Some(b"Image") => {
                            let layer = self.force_layer.clone().or_else(|| ocg.iter().rev().find_map(|l| l.clone()));
                            self.image(&st.dict, &st.content, resources, &gs, layer);
                        }
                        _ => {}
                    }
                }
                "BI" => {
                    let found = inline.get(inline_at).cloned().flatten();
                    inline_at += 1;
                    match found {
                        Some((dict, bytes)) => {
                            let layer = self.force_layer.clone().or_else(|| ocg.iter().rev().find_map(|l| l.clone()));
                            self.image(&dict, &bytes, resources, &gs, layer);
                        }
                        None if self.want_images => *self.out.image_failures.entry("damaged or unsupported").or_default() += 1,
                        None => {}
                    }
                }
                _ => {}
            }
        }
    }

    /// Decode an image (XObject or inline) and keep it with where it lands.
    fn image(&mut self, dict: &Dictionary, raw: &[u8], resources: Option<&Dictionary>, gs: &Gs, layer: Option<String>) {
        if !gs.ctm.finite() {
            return;
        }
        if !self.want_images {
            // only to read a table printed as a picture: big pictures, decoded quietly
            if !self.want_pictures || !crate::pdf_pictures::worth_reading(&gs.ctm.0) {
                return;
            }
            #[cfg(test)]
            PICTURE_DECODES.with(|n| n.set(n.get() + 1));
            if let Ok(raster) = crate::pdf_image::decode(self.doc, dict, raw, resources, rgb8(gs.fill))
                && self.out.image_bytes.saturating_add(raster.rgba.len()) <= MAX_IMAGE_BYTES
            {
                self.out.image_bytes += raster.rgba.len();
                self.out.pictures.push(ImageOut {
                    ctm: gs.ctm,
                    raster: std::sync::Arc::new(raster),
                    layer,
                    clip: None,
                    transp: transp(gs.fill_alpha),
                    order: self.out.seq,
                });
                self.out.seq += 1;
            }
            return;
        }
        match crate::pdf_image::decode(self.doc, dict, raw, resources, rgb8(gs.fill)) {
            Ok(raster) if self.out.image_bytes.saturating_add(raster.rgba.len()) <= MAX_IMAGE_BYTES => {
                self.out.image_bytes += raster.rgba.len();
                self.out.images.push(ImageOut {
                    ctm: gs.ctm,
                    raster: std::sync::Arc::new(raster),
                    layer,
                    clip: gs.clip.clone(),
                    transp: transp(gs.fill_alpha),
                    order: self.out.seq,
                });
                self.out.seq += 1;
            }
            Ok(_) => *self.out.image_failures.entry("too much image data").or_default() += 1,
            Err(e) => *self.out.image_failures.entry(e.label()).or_default() += 1,
        }
    }

    /// Draw the page's annotations from their normal appearance streams, on [`MARKUP_LAYER`].
    /// The appearance's box (BBox through its Matrix) is fitted to the annotation's Rect.
    fn annotations(&mut self, page: &Dictionary, page_box: [f64; 4]) -> usize {
        let Some(Object::Array(annots)) = dict_get(self.doc, page, b"Annots") else { return 0 };
        let mut drawn = 0;
        for a in annots.iter().take(10_000) {
            let Object::Dictionary(ad) = deref(self.doc, a) else { continue };
            let sub = dict_get(self.doc, ad, b"Subtype").and_then(|o| o.as_name().ok()).unwrap_or(b"");
            if matches!(sub, b"Link" | b"Popup") {
                continue;
            }
            // hidden (2) or not shown on screen (32)
            let flags = dict_get(self.doc, ad, b"F").and_then(num).unwrap_or(0.0) as i64;
            if flags & (2 | 32) != 0 {
                continue;
            }
            let Some(rect) =
                dict_get(self.doc, ad, b"Rect").and_then(|o| o.as_array().ok()).map(|v| nums(v)).and_then(|v| <[f64; 4]>::try_from(v).ok())
            else {
                continue;
            };
            let Some(Object::Dictionary(ap)) = dict_get(self.doc, ad, b"AP") else { continue };
            let n = match dict_get(self.doc, ap, b"N") {
                Some(Object::Stream(st)) => Some(st),
                Some(Object::Dictionary(states)) => {
                    let st_name = dict_get(self.doc, ad, b"AS").and_then(|o| o.as_name().ok()).map(<[u8]>::to_vec);
                    st_name.and_then(|k| dict_get(self.doc, states, &k)).and_then(|o| o.as_stream().ok())
                }
                _ => None,
            };
            let Some(st) = n else { continue };
            let bbox = st
                .dict
                .get(b"BBox")
                .ok()
                .and_then(|o| deref(self.doc, o).as_array().ok())
                .map(|v| nums(v))
                .and_then(|v| <[f64; 4]>::try_from(v).ok());
            let Some([bx0, by0, bx1, by1]) = bbox else { continue };
            let mat = st
                .dict
                .get(b"Matrix")
                .ok()
                .and_then(|o| deref(self.doc, o).as_array().ok())
                .map(|v| nums(v))
                .and_then(|v| <[f64; 6]>::try_from(v).ok())
                .map(M)
                .unwrap_or(M::ID);
            // the appearance box after its matrix, then onto Rect
            let corners = [(bx0, by0), (bx1, by0), (bx1, by1), (bx0, by1)].map(|(x, y)| mat.apply(x, y));
            let (tx0, tx1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
            let (ty0, ty1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
            let [rx0, ry0, rx1, ry1] = rect;
            let (rx0, rx1, ry0, ry1) = (rx0.min(rx1), rx0.max(rx1), ry0.min(ry1), ry0.max(ry1));
            if tx1 - tx0 <= 1e-9 || ty1 - ty0 <= 1e-9 {
                continue;
            }
            let (sx, sy) = ((rx1 - rx0) / (tx1 - tx0), (ry1 - ry0) / (ty1 - ty0));
            let fit = M([sx, 0.0, 0.0, sy, rx0 - tx0 * sx, ry0 - ty0 * sy]);
            // Clipped to the annotation's Rect and the page, as viewers show it: a markup drawn
            // off the sheet (a PDF-XChange dimension with a bogus /LL leader length) stays off it.
            let [px0, py0, px1, py1] = page_box;
            let (cx0, cx1, cy0, cy1) = (rx0.max(px0.min(px1)), rx1.min(px0.max(px1)), ry0.max(py0.min(py1)), ry1.min(py0.max(py1)));
            if cx1 <= cx0 || cy1 <= cy0 {
                continue;
            }
            let frame = vec![vec![(cx0, cy0), (cx1, cy0), (cx1, cy1), (cx0, cy1)]];
            let g = Gs { ctm: mat.then(fit), clip: Some(std::rc::Rc::new(frame)), ..Gs::default() };
            if !g.ctm.finite() {
                continue;
            }
            let res = st.dict.get(b"Resources").ok().and_then(|o| deref(self.doc, o).as_dict().ok());
            let data = st.decompressed_content_with_limit(MAX_STREAM_BYTES).unwrap_or_else(|_| st.content.clone());
            self.force_layer = Some(MARKUP_LAYER.to_string());
            let texts_before = self.out.texts.len();
            self.run(&data, res, g, 1);
            self.force_layer = None;
            let slack = ((cx1 - cx0) + (cy1 - cy0)) * 0.05 + 1.0;
            let inside = |p: (f64, f64)| p.0 >= cx0 - slack && p.0 <= cx1 + slack && p.1 >= cy0 - slack && p.1 <= cy1 + slack;
            let mut i = 0usize;
            self.out.texts.retain(|t| {
                i += 1;
                i <= texts_before || inside(t.at)
            });
            drawn += 1;
        }
        drawn
    }

    fn show_text(
        &mut self,
        ts: &mut TextState,
        gs: &Gs,
        parts: &[(Vec<u8>, f64)],
        layer: Option<String>,
        resources: Option<&Dictionary>,
        depth: usize,
    ) {
        let Some(fid) = ts.font else { return };
        let (size, cs, ws, hs, rise) = (ts.size, ts.char_space, ts.word_space, ts.hscale, ts.rise);
        let font = self.font(fid);
        let style = font.style.clone();
        let type3 = font.type3.as_ref().map(|t| (t.matrix, t.resources.clone()));
        // (text, adjustment before, advance, top of a Type3 glyph, its procedure to draw)
        let mut glyphs: Vec<(String, f64, f64, Option<f64>, Option<std::sync::Arc<Vec<u8>>>)> = Vec::new();
        for (bytes, adj) in parts {
            let mut first = true;
            for code in codes(font, bytes) {
                let w = font.widths.get(&code).copied().unwrap_or(font.default_width) / 1000.0;
                let s = decode(font, code);
                let space = if !font.two_byte && code == 32 { ws } else { 0.0 };
                let t3 = font.type3.as_ref();
                let top = t3.and_then(|t| t.tops.get(&code).copied());
                // A Type3 glyph no map or name decodes is drawn as the page shows it; the
                // lettering OCR reads it.
                let proc = t3.filter(|_| !decodes(font, code)).and_then(|t| t.procs.get(&code).cloned());
                glyphs.push((s, if first { *adj } else { 0.0 }, (w * size + cs + space) * hs, top, proc));
                first = false;
            }
        }
        // Some writers pack separate labels into one TJ with large jumps between them: a jump of
        // more than a character width starts a new text where it lands; a smaller gap is a space.
        let mut runs: Vec<(M, String, M, Option<f64>)> = Vec::new();
        let mut draws: Vec<(M, std::sync::Arc<Vec<u8>>)> = Vec::new();
        let mut value = String::new();
        let mut start: Option<M> = None;
        let mut run_top: Option<f64> = None;
        for (s, adj, advance, top, proc) in glyphs {
            if adj != 0.0 {
                if adj.abs() > 1000.0 && start.is_some() {
                    if let Some(m) = start.take() {
                        runs.push((m, std::mem::take(&mut value), ts.tm, run_top.take()));
                    }
                } else if adj < -200.0 && !value.is_empty() && !value.ends_with(' ') {
                    value.push(' ');
                }
                ts.tm = M([1.0, 0.0, 0.0, 1.0, -adj / 1000.0 * size * hs, 0.0]).then(ts.tm);
            }
            if let Some(p) = proc {
                draws.push((ts.tm, p));
            }
            // (a Type3 text starts at its first glyph that decodes: the ones before are drawn)
            if !s.is_empty() || type3.is_none() {
                if start.is_none() {
                    start = Some(ts.tm);
                }
                if let Some(t) = top {
                    run_top = Some(run_top.map_or(t, |r: f64| r.max(t)));
                }
            }
            value.push_str(&s);
            ts.tm = M([1.0, 0.0, 0.0, 1.0, advance, 0.0]).then(ts.tm);
        }
        if let Some(m) = start {
            runs.push((m, value, ts.tm, run_top));
        }
        // the undecoded Type3 glyphs, drawn through FontMatrix where each one stands (not when
        // the text is invisible: that is the searchable copy of lettering drawn elsewhere)
        if let Some((fm, glyph_res)) = type3
            && layer.as_deref() != Some(HIDDEN_TEXT_LAYER)
        {
            let res = glyph_res.as_deref().or(resources);
            let saved = self.force_layer.clone();
            if saved.is_none() {
                self.force_layer = layer.clone();
            }
            for (tm, proc) in draws {
                let mut g = gs.clone();
                g.ctm = fm.then(M([size * hs, 0.0, 0.0, size, 0.0, rise])).then(tm).then(gs.ctm);
                if !g.ctm.finite() {
                    continue;
                }
                let before = self.out.seq;
                self.run(&proc, res, g, depth + 1);
                self.out.glyph_orders.extend(before..self.out.seq);
            }
            self.force_layer = saved;
        }
        if !self.want_text {
            return;
        }
        for (tm, value, end_tm, top) in runs {
            let value = value.replace('\u{0}', "");
            if value.trim().is_empty() {
                continue;
            }
            // rendering matrix: [size·Th 0 0 size 0 rise] × Tm × CTM
            let trm = M([size * hs, 0.0, 0.0, size, 0.0, rise]).then(tm).then(gs.ctm);
            if !trm.finite() {
                continue;
            }
            let [a, b, c, d, e, f] = trm.0;
            let (xlen, ylen) = (a.hypot(b), c.hypot(d));
            if ylen < 1e-9 {
                continue;
            }
            // leading spaces move the start, not the text
            let lead = value.len() - value.trim_start().len();
            let shift = lead as f64 * 0.278 * xlen / hs.max(1e-9) * hs;
            let (ux, uy) = (a / xlen.max(1e-12), b / xlen.max(1e-12));
            let em = M([size * hs, 0.0, 0.0, size, 0.0, rise]).then(end_tm).then(gs.ctm);
            self.out.texts.push(TextOut {
                at: (e + ux * shift, f + uy * shift),
                end: (em.0[4], em.0[5]),
                // cap height of the common sans fonts, as CAD text heights are; a Type3 font's
                // glyphs say how tall they are
                height: ylen * top.filter(|t| *t > 1e-6 && t.is_finite()).unwrap_or(0.716),
                rotation: b.atan2(a).to_degrees(),
                width_factor: if hs > 0.0 { (xlen / ylen).clamp(0.05, 20.0) } else { 1.0 },
                value: value.trim().to_string(),
                pen: Pen { rgb: rgb8(gs.fill), lw: 0, transp: transp(gs.fill_alpha) },
                layer: layer.clone(),
                style: style.clone(),
                order: self.out.seq,
            });
            self.out.seq += 1;
        }
    }

    fn paint(&mut self, path: &[Seg], gs: &Gs, fill: bool, stroke: bool, layer: Option<String>, even_odd: bool) {
        let subs = flatten(path, &gs.ctm);
        if subs.is_empty() {
            return;
        }
        let order = self.out.seq;
        self.out.seq += 1;
        let clip_box = gs.clip.as_deref().and_then(|c| bbox(c));
        let outside = |b: [f64; 4]| clip_box.is_some_and(|c| b[2] < c[0] - 0.01 || b[0] > c[2] + 0.01 || b[3] < c[1] - 0.01 || b[1] > c[3] + 0.01);
        if fill {
            let pen = Pen { rgb: rgb8(gs.fill), lw: 0, transp: transp(gs.fill_alpha) };
            let mut loops: Vec<Vec<(f64, f64)>> = subs.iter().map(|s| s.0.clone()).collect();
            if let (Some(c), Some(fb), Some(clip)) = (clip_box, bbox(&loops), gs.clip.as_deref()) {
                if outside(fb) {
                    loops.clear();
                } else if let Some(r) =
                    clip_rect(clip).filter(|r| fb[0] < r[0] - 0.01 || fb[1] < r[1] - 0.01 || fb[2] > r[2] + 0.01 || fb[3] > r[3] + 0.01)
                {
                    // a fill crossing a rectangular clip: cut at it, unless it covers it (then it is the clip)
                    if fb[0] <= r[0] + 0.01
                        && fb[1] <= r[1] + 0.01
                        && fb[2] >= r[2] - 0.01
                        && fb[3] >= r[3] - 0.01
                        && loops.len() == 1
                        && clip_rect(&loops).is_some()
                    {
                        loops = clip.clone();
                    } else {
                        loops = loops.iter().map(|l| clip_polygon(l, r)).filter(|l| l.len() >= 3).collect();
                    }
                } else if fb[0] <= c[0] + 0.01 && fb[1] <= c[1] + 0.01 && fb[2] >= c[2] - 0.01 && fb[3] >= c[3] - 0.01 {
                    // a fill over the whole clip: the clip outline is the shape
                    loops = clip.clone();
                    self.out.clipped_ops += 1;
                }
            }
            if !loops.is_empty() {
                self.out.fills.push(Fill { loops, pen, layer: layer.clone(), order, even_odd, under: gs.under });
            }
        }
        if stroke {
            let pen = Pen { rgb: rgb8(gs.stroke), lw: lineweight(gs.width * gs.ctm.scale()), transp: transp(gs.stroke_alpha) };
            let rect = gs.clip.as_deref().and_then(|c| clip_rect(c));
            for (pts, closed, curves) in subs {
                if bbox(std::slice::from_ref(&pts)).is_some_and(outside) {
                    continue;
                }
                if let Some(r) = rect
                    && bbox(std::slice::from_ref(&pts))
                        .is_some_and(|b| b[0] < r[0] - 0.01 || b[1] < r[1] - 0.01 || b[2] > r[2] + 0.01 || b[3] > r[3] + 0.01)
                {
                    let mut ring = pts.clone();
                    if closed && let Some(f) = ring.first().copied() {
                        ring.push(f);
                    }
                    for piece in clip_polyline(&ring, r) {
                        self.out.strokes.push(Stroke {
                            pts: piece,
                            closed: false,
                            pen,
                            layer: layer.clone(),
                            curve_loop: false,
                            curved_loop: false,
                            order,
                        });
                    }
                    continue;
                }
                let ends_meet = match (pts.first(), pts.last()) {
                    (Some(a), Some(b)) => (a.0 - b.0).hypot(a.1 - b.1) < 0.01,
                    _ => false,
                };
                let curved_loop = curves >= 4 && (closed || ends_meet);
                self.out.strokes.push(Stroke { pts, closed, pen, layer: layer.clone(), curve_loop: closed && curves == 4, curved_loop, order });
            }
        }
    }
}

/// A path's subpaths in sheet points: (points, closed, Bézier segments).
fn flatten(path: &[Seg], ctm: &M) -> Vec<(Vec<(f64, f64)>, bool, usize)> {
    let ctm = *ctm;
    // subpaths in sheet points
    let mut subs: Vec<(Vec<(f64, f64)>, bool, usize)> = Vec::new(); // points, closed, curve count
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let mut closed = false;
    let mut curves = 0usize;
    let mut total = 0usize;
    let mut last = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    for seg in path {
        match *seg {
            Seg::Move(x, y) => {
                if cur.len() > 1 {
                    subs.push((std::mem::take(&mut cur), closed, curves));
                }
                cur.clear();
                closed = false;
                curves = 0;
                last = (x, y);
                start = last;
                cur.push(ctm.apply(x, y));
            }
            Seg::Line(x, y) => {
                if cur.is_empty() {
                    cur.push(ctm.apply(last.0, last.1));
                }
                last = (x, y);
                cur.push(ctm.apply(x, y));
            }
            Seg::Curve(x1, y1, x2, y2, x3, y3) => {
                if cur.is_empty() {
                    cur.push(ctm.apply(last.0, last.1));
                }
                let (x0, y0) = last;
                for k in 1..=CURVE_STEPS {
                    let t = k as f64 / CURVE_STEPS as f64;
                    let u = 1.0 - t;
                    let x = u * u * u * x0 + 3.0 * u * u * t * x1 + 3.0 * u * t * t * x2 + t * t * t * x3;
                    let y = u * u * u * y0 + 3.0 * u * u * t * y1 + 3.0 * u * t * t * y2 + t * t * t * y3;
                    cur.push(ctm.apply(x, y));
                }
                curves += 1;
                last = (x3, y3);
            }
            Seg::Close => {
                closed = true;
                last = start;
            }
        }
        total += 1;
        if total > MAX_PATH_POINTS {
            break;
        }
    }
    if cur.len() > 1 {
        subs.push((cur, closed, curves));
    }
    subs
}

/// The clip as an axis-aligned rectangle [x0, y0, x1, y1], when it is one (a viewport's clip).
fn clip_rect(loops: &[Vec<(f64, f64)>]) -> Option<[f64; 4]> {
    let [l] = loops else { return None };
    let pts: Vec<(f64, f64)> = if l.len() == 5 && l.first() == l.last() { l[..4].to_vec() } else { l.clone() };
    if pts.len() != 4 {
        return None;
    }
    let b = bbox(std::slice::from_ref(&pts))?;
    let on_edge = |(x, y): (f64, f64)| ((x - b[0]).abs() < 0.01 || (x - b[2]).abs() < 0.01) && ((y - b[1]).abs() < 0.01 || (y - b[3]).abs() < 0.01);
    pts.iter().all(|p| on_edge(*p)).then_some(b)
}

/// Cut a polyline at a rectangle: the pieces inside (Liang–Barsky per segment).
fn clip_polyline(pts: &[(f64, f64)], r: [f64; 4]) -> Vec<Vec<(f64, f64)>> {
    let mut out: Vec<Vec<(f64, f64)>> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    for w in pts.windows(2) {
        let (&(x0, y0), &(x1, y1)) = match w {
            [a, b] => (a, b),
            _ => continue,
        };
        let (dx, dy) = (x1 - x0, y1 - y0);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        let mut keep = true;
        for (p, q) in [(-dx, x0 - r[0]), (dx, r[2] - x0), (-dy, y0 - r[1]), (dy, r[3] - y0)] {
            if p.abs() < 1e-12 {
                if q < 0.0 {
                    keep = false;
                }
            } else {
                let t = q / p;
                if p < 0.0 {
                    t0 = t0.max(t);
                } else {
                    t1 = t1.min(t);
                }
            }
        }
        if !keep || t0 > t1 {
            if cur.len() > 1 {
                out.push(std::mem::take(&mut cur));
            }
            cur.clear();
            continue;
        }
        let a = (x0 + t0 * dx, y0 + t0 * dy);
        let b = (x0 + t1 * dx, y0 + t1 * dy);
        if cur.last().is_none_or(|l| (l.0 - a.0).abs() > 1e-9 || (l.1 - a.1).abs() > 1e-9) {
            if cur.len() > 1 {
                out.push(std::mem::take(&mut cur));
            }
            cur = vec![a];
        }
        cur.push(b);
        if t1 < 1.0 {
            out.push(std::mem::take(&mut cur));
        }
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

/// Cut a polygon at a rectangle (Sutherland–Hodgman).
fn clip_polygon(pts: &[(f64, f64)], r: [f64; 4]) -> Vec<(f64, f64)> {
    let mut poly = pts.to_vec();
    for edge in 0..4 {
        let inside = |p: (f64, f64)| match edge {
            0 => p.0 >= r[0],
            1 => p.0 <= r[2],
            2 => p.1 >= r[1],
            _ => p.1 <= r[3],
        };
        let cut = |a: (f64, f64), b: (f64, f64)| {
            let t = match edge {
                0 => (r[0] - a.0) / (b.0 - a.0),
                1 => (r[2] - a.0) / (b.0 - a.0),
                2 => (r[1] - a.1) / (b.1 - a.1),
                _ => (r[3] - a.1) / (b.1 - a.1),
            };
            (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
        };
        let n = poly.len();
        let mut next = Vec::with_capacity(n + 4);
        for i in 0..n {
            let (Some(&cur), Some(&prev)) = (poly.get(i), poly.get((i + n - 1) % n)) else { continue };
            match (inside(prev), inside(cur)) {
                (true, true) => next.push(cur),
                (true, false) => next.push(cut(prev, cur)),
                (false, true) => {
                    next.push(cut(prev, cur));
                    next.push(cur);
                }
                (false, false) => {}
            }
        }
        poly = next;
        if poly.is_empty() {
            break;
        }
    }
    poly
}

fn bbox(loops: &[Vec<(f64, f64)>]) -> Option<[f64; 4]> {
    let mut it = loops.iter().flatten();
    let (x, y) = *it.next()?;
    Some(it.fold([x, y, x, y], |b, (x, y)| [b[0].min(*x), b[1].min(*y), b[2].max(*x), b[3].max(*y)]))
}

fn current(path: &[Seg]) -> (f64, f64) {
    for s in path.iter().rev() {
        match *s {
            Seg::Move(x, y) | Seg::Line(x, y) | Seg::Curve(_, _, _, _, x, y) => return (x, y),
            Seg::Close => continue,
        }
    }
    (0.0, 0.0)
}

// ---------------------------------------------------------------------------------------------
// Clean-up: duplicates, joining, circles
// ---------------------------------------------------------------------------------------------

fn key_pts(pts: &[(f64, f64)]) -> Vec<(i64, i64)> {
    pts.iter().map(|(x, y)| ((x * 100.0).round() as i64, (y * 100.0).round() as i64)).collect()
}

/// A door swing's sweep, degrees: a quarter-ish circle.
const SWING_DEG: std::ops::RangeInclusive<f64> = 60.0..=100.0;
/// Points on a door swing's circle lie this close to it (share of the radius).
const SWING_ROUND: f64 = 0.03;
/// A door swing's hinge or end meets the other linework this close (share of the radius; at
/// least [`SWING_MEET_MIN`] points).
const SWING_MEET: f64 = 0.02;
const SWING_MEET_MIN: f64 = 0.1;
/// A door's leaf is the swing's radius long, within this share.
const LEAF_LEN: f64 = 0.05;
/// Strokes looked at for door swings, at most (hostile files).
const MAX_SWING_SCAN: usize = 2_000_000;

/// An open stroke drawn round one circle through a door swing's sweep: its centre, radius and two
/// ends. Four points at least (a flattened curve, not a line or a corner).
fn swing_arc(s: &Stroke) -> Option<((f64, f64), f64, [(f64, f64); 2])> {
    if s.closed || s.pts.len() < 4 {
        return None;
    }
    let (first, last) = (*s.pts.first()?, *s.pts.last()?);
    let mid = *s.pts.get(s.pts.len() / 2)?;
    let d = 2.0 * (first.0 * (mid.1 - last.1) + mid.0 * (last.1 - first.1) + last.0 * (first.1 - mid.1));
    if !d.is_finite() || d.abs() < 1e-9 {
        return None;
    }
    let sq = |p: (f64, f64)| p.0 * p.0 + p.1 * p.1;
    let (a2, b2, c2) = (sq(first), sq(mid), sq(last));
    let c = (
        (a2 * (mid.1 - last.1) + b2 * (last.1 - first.1) + c2 * (first.1 - mid.1)) / d,
        (a2 * (last.0 - mid.0) + b2 * (first.0 - last.0) + c2 * (mid.0 - first.0)) / d,
    );
    let dist = |p: (f64, f64)| (p.0 - c.0).hypot(p.1 - c.1);
    let r = dist(first);
    if !(c.0.is_finite() && c.1.is_finite() && r.is_finite() && r > 0.0) || s.pts.iter().any(|p| (dist(*p) - r).abs() > SWING_ROUND * r) {
        return None;
    }
    // The sweep from the first to the last point, the way through the middle one; every point
    // turns the same way (a circle's arc, not a wiggle on it).
    let ang = |p: (f64, f64)| (p.1 - c.1).atan2(p.0 - c.0);
    let turn = |a: (f64, f64), b: (f64, f64)| (ang(b) - ang(a) + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
    let turns: Vec<f64> = s.pts.windows(2).filter_map(|w| Some(turn(*w.first()?, *w.get(1)?))).collect();
    let sweep: f64 = turns.iter().sum();
    if turns.iter().any(|t| t.abs() > 1e-12 && t.signum() != sweep.signum()) {
        return None;
    }
    SWING_DEG.contains(&sweep.abs().to_degrees()).then_some((c, r, [first, last]))
}

/// The door swings (and their leaves) of a page's strokes that are kept out of joining: a swing
/// is an arc through a quarter-ish circle whose centre — the hinge — is at the end of a straight
/// stroke (its leaf, or the wall's face or jamb it hangs on), with its leaf drawn from the hinge
/// to one of its ends or its other end on a straight stroke (the jamb it closes on). Joined
/// with the wall's lines of the same pen, a swing and its leaf became one outline with the room's
/// faces: no door read there, and the outline round the swing taken for no wall's face.
fn door_swings_apart(strokes: &[Stroke]) -> HashSet<usize> {
    let mut out = HashSet::new();
    let arcs: Vec<(usize, ((f64, f64), f64, [(f64, f64); 2]))> =
        strokes.iter().enumerate().take(MAX_SWING_SCAN).filter_map(|(i, s)| swing_arc(s).map(|a| (i, a))).collect();
    if arcs.is_empty() {
        return out;
    }
    // The ends of the straight strokes (two points), filed by cell.
    const CELL: f64 = 1.0; // points
    let key = |p: (f64, f64)| ((p.0 / CELL).floor() as i64, (p.1 / CELL).floor() as i64);
    let mut ends: HashMap<(i64, i64), Vec<(usize, usize)>> = HashMap::new();
    for (i, s) in strokes.iter().enumerate().take(MAX_SWING_SCAN) {
        if s.closed || s.pts.len() != 2 {
            continue;
        }
        for (j, p) in s.pts.iter().enumerate() {
            if p.0.is_finite() && p.1.is_finite() {
                ends.entry(key(*p)).or_default().push((i, j));
            }
        }
    }
    // The straight strokes with an end within `tol` of `p`: (stroke, which end).
    let near = |p: (f64, f64), tol: f64| -> Vec<(usize, usize)> {
        let (cx, cy) = key(p);
        let k = (tol / CELL).ceil() as i64;
        let mut v = Vec::new();
        for dx in -k..=k {
            for dy in -k..=k {
                for &(i, j) in ends.get(&(cx + dx, cy + dy)).into_iter().flatten() {
                    if strokes.get(i).and_then(|s| s.pts.get(j)).is_some_and(|q| (q.0 - p.0).hypot(q.1 - p.1) <= tol) {
                        v.push((i, j));
                    }
                }
            }
        }
        v
    };
    for (a, (c, r, arc_ends)) in arcs {
        let tol = (SWING_MEET * r).max(SWING_MEET_MIN);
        let at_hinge = near(c, tol);
        if at_hinge.is_empty() {
            continue;
        }
        // The leaf: from the hinge to an end of the swing, the radius long.
        let leaf = at_hinge.iter().find_map(|&(i, j)| {
            let s = strokes.get(i)?;
            let other = *s.pts.get(1 - j)?;
            let long = (other.0 - c.0).hypot(other.1 - c.1);
            ((long - r).abs() <= LEAF_LEN * r && arc_ends.iter().any(|e| (e.0 - other.0).hypot(e.1 - other.1) <= tol)).then_some(i)
        });
        let on_jamb = || arc_ends.iter().any(|&e| near(e, tol).iter().any(|&(i, _)| !at_hinge.iter().any(|h| h.0 == i)));
        match leaf {
            Some(l) => {
                out.insert(a);
                out.insert(l);
            }
            None if on_jamb() => {
                out.insert(a);
            }
            None => {}
        }
    }
    out
}

/// Join open strokes of one pen and layer whose ends touch, end to end. The strokes `apart` (by
/// index: door swings and their leaves, [`door_swings_apart`]) stay as the drawing drew them.
fn join(strokes: Vec<Stroke>, apart: &HashSet<usize>) -> Vec<Stroke> {
    const EPS: f64 = 0.05; // points
    let q = |p: (f64, f64)| ((p.0 / EPS).round() as i64, (p.1 / EPS).round() as i64);
    let mut out: Vec<Stroke> = Vec::new();
    let mut open: Vec<Option<Stroke>> = Vec::new();
    for (i, s) in strokes.into_iter().enumerate() {
        if s.closed || s.pts.len() < 2 || apart.contains(&i) {
            out.push(s);
        } else {
            open.push(Some(s));
        }
    }
    // endpoint index per (pen, layer)
    let mut ends: HashMap<((i64, i64), Pen, Option<String>), Vec<usize>> = HashMap::new();
    for (i, s) in open.iter().enumerate() {
        if let Some(s) = s {
            for p in [s.pts.first(), s.pts.last()].into_iter().flatten() {
                ends.entry((q(*p), s.pen, s.layer.clone())).or_default().push(i);
            }
        }
    }
    for i in 0..open.len() {
        let Some(mut cur) = open.get_mut(i).and_then(Option::take) else { continue };
        let mut guard = 0;
        // grow at the end, then at the start
        for at_end in [true, false] {
            loop {
                guard += 1;
                if guard > 100_000 {
                    break;
                }
                let tip = if at_end { cur.pts.last() } else { cur.pts.first() };
                let Some(tip) = tip.copied() else { break };
                let key = (q(tip), cur.pen, cur.layer.clone());
                let cand = ends.get(&key).and_then(|v| v.iter().copied().find(|j| *j != i && open.get(*j).is_some_and(Option::is_some)));
                let Some(j) = cand else { break };
                let Some(mut next) = open.get_mut(j).and_then(Option::take) else { break };
                cur.order = cur.order.min(next.order);
                cur.curved_loop |= next.curved_loop;
                // orient `next` to continue from `tip`
                let starts_here = next.pts.first().is_some_and(|p| q(*p) == q(tip));
                if at_end {
                    if !starts_here {
                        next.pts.reverse();
                    }
                    cur.pts.extend(next.pts.into_iter().skip(1));
                } else {
                    if starts_here {
                        next.pts.reverse();
                    }
                    let mut pts = next.pts;
                    pts.pop();
                    pts.extend(cur.pts);
                    cur.pts = pts;
                }
                if cur.pts.len() > 2 && cur.pts.first().map(|p| q(*p)) == cur.pts.last().map(|p| q(*p)) {
                    cur.pts.pop();
                    cur.closed = true;
                    break;
                }
            }
            if cur.closed {
                break;
            }
        }
        out.push(cur);
    }
    out
}

/// Join text pieces that continue each other on one baseline (writers that place every
/// character, or every word, on its own): same pen, layer, style, height and angle, the next
/// starting where the previous ends; a gap of about a space's width becomes a space.
fn merge_texts(texts: Vec<TextOut>) -> Vec<TextOut> {
    let mut out: Vec<TextOut> = Vec::with_capacity(texts.len());
    for t in texts {
        if let Some(prev) = out.last_mut() {
            let same = prev.pen == t.pen
                && prev.layer == t.layer
                && prev.style == t.style
                && (prev.height - t.height).abs() <= prev.height * 0.02
                && (prev.rotation - t.rotation).abs() < 0.5
                && (prev.width_factor - t.width_factor).abs() < 0.02;
            if same {
                let r = prev.rotation.to_radians();
                let (ux, uy) = (r.cos(), r.sin());
                let (dx, dy) = (t.at.0 - prev.end.0, t.at.1 - prev.end.1);
                let along = dx * ux + dy * uy;
                let across = -dx * uy + dy * ux;
                let em = prev.height / 0.716;
                // a wider gap is a tab or a column: the pieces stay where they are
                if across.abs() < prev.height * 0.2 && along > -0.15 * em && along < 0.6 * em {
                    if along > 0.2 * em && !prev.value.ends_with(' ') {
                        prev.value.push(' ');
                    }
                    prev.value.push_str(&t.value);
                    prev.end = t.end;
                    // drawn when its last piece was: a mask painted between the pieces (behind
                    // the later one) must not cover the joined text
                    prev.order = prev.order.max(t.order);
                    continue;
                }
            }
        }
        out.push(t);
    }
    out
}

/// A closed loop that is round: its centre and radius (sheet points).
fn as_circle(s: &Stroke) -> Option<((f64, f64), f64)> {
    if !s.closed || s.pts.len() < 12 && !s.curve_loop {
        return None;
    }
    let n = s.pts.len() as f64;
    let cx = s.pts.iter().map(|p| p.0).sum::<f64>() / n;
    let cy = s.pts.iter().map(|p| p.1).sum::<f64>() / n;
    let ds: Vec<f64> = s.pts.iter().map(|p| (p.0 - cx).hypot(p.1 - cy)).collect();
    let r = ds.iter().sum::<f64>() / n;
    if r.is_nan() || r <= 0.05 {
        return None;
    }
    let worst = ds.iter().map(|d| (d - r).abs()).fold(0.0, f64::max);
    if worst > r * 0.015 + 0.02 {
        return None;
    }
    // Every corner on a circle isn't enough (a faceplate of two arcs and two short sides has
    // that): the outline must go all the way round — its length is the circumference and no
    // direction is skipped.
    let len: f64 = s
        .pts
        .windows(2)
        .map(|w| match w {
            [a, b] => (b.0 - a.0).hypot(b.1 - a.1),
            _ => 0.0,
        })
        .sum::<f64>()
        + s.pts.first().zip(s.pts.last()).map_or(0.0, |(a, b)| (b.0 - a.0).hypot(b.1 - a.1));
    let circumference = std::f64::consts::TAU * r;
    if (len - circumference).abs() > circumference * 0.03 {
        return None;
    }
    let mut angles: Vec<f64> = s.pts.iter().map(|p| (p.1 - cy).atan2(p.0 - cx)).collect();
    angles.sort_by(f64::total_cmp);
    let wrap = angles.first().zip(angles.last()).map_or(std::f64::consts::TAU, |(a, b)| a + std::f64::consts::TAU - b);
    let gap = angles
        .windows(2)
        .map(|w| match w {
            [a, b] => b - a,
            _ => 0.0,
        })
        .fold(wrap, f64::max);
    (gap <= std::f64::consts::FRAC_PI_4).then_some(((cx, cy), r))
}

// ---------------------------------------------------------------------------------------------
// Scale note
// ---------------------------------------------------------------------------------------------

/// Drawing units (inches) per sheet inch from a note like `1/8" = 1'-0"`, `3/16"=1'-0"`,
/// `1" = 20'`, `1:100`. A note whose "=" didn't come through (lettering read from its strokes or
/// outlines: the reader has no "=", two short strokes in a hatch would read as one) still reads
/// when it is a paper length followed by a real length in feet: `1/8" 1'-0"` (see
/// [`parse_scale_pair`]).
pub fn parse_scale(text: &str) -> Option<f64> {
    let t = scale_note_body(text);
    // architectural / engineering: <paper>" = <feet>'-<inches>"
    if let Some((lhs, rhs)) = t.split_once('=') {
        return paper_and_real(lhs, rhs).map(|(paper, real)| real / paper).filter(|k| k.is_finite() && (0.001..=1e6).contains(k));
    }
    if let Some(k) = implicit_pair(&t) {
        return Some(k);
    }
    // metric ratio 1:100 (drawing in the sheet's units: inches)
    let (a, b) = t.split_once(':')?;
    let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    (a > 0.0 && b > 0.0).then(|| b / a)
}

/// [`parse_scale`] for a note with no "=" and no "SCALE" before it: only the paper/real pair
/// (`1/8" 1'-0"`, `1/4"-1'-0"`, `1" 20'`), never a ratio (a time, a count) or a lone length.
pub fn parse_scale_pair(text: &str) -> Option<f64> {
    let t = scale_note_body(text);
    if t.contains('=') {
        return None;
    }
    implicit_pair(&t)
}

/// A scale note's value: quote marks made plain, upper case, the "SCALE" label and its colon
/// off; a value with no letter but O (what a reader of drawn lettering takes a 0 for) has its
/// Os as zeros.
fn scale_note_body(text: &str) -> String {
    let t = text.replace(['\u{2019}', '\u{2032}'], "'").replace(['\u{201D}', '\u{2033}'], "\"");
    let t = t.to_ascii_uppercase();
    let t = t.trim().trim_start_matches("SCALE").trim_start_matches(':').trim();
    if t.chars().any(|c| c.is_ascii_alphabetic() && c != 'O') { t.to_string() } else { t.replace('O', "0") }
}

/// The paper length (inches) and the real length (inches) of a scale note's two sides.
fn paper_and_real(lhs: &str, rhs: &str) -> Option<(f64, f64)> {
    let lhs = lhs.trim().trim_end_matches('"').trim();
    let paper = if let Some((a, b)) = lhs.split_once('/') {
        // a whole number before the fraction: `1 1/2`, `1-1/2`
        let (whole, num) = match a.trim().rsplit_once([' ', '-']) {
            Some((w, n)) => (w.trim().parse::<f64>().ok()?, n.trim().parse::<f64>().ok()?),
            None => (0.0, a.trim().parse::<f64>().ok()?),
        };
        whole + num / b.trim().parse::<f64>().ok()?
    } else {
        lhs.parse::<f64>().ok()?
    };
    let rhs = rhs.trim();
    let (ft, inch) = match rhs.split_once('\'') {
        Some((f, rest)) => {
            let i = rest.trim().trim_start_matches('-').trim().trim_end_matches('"').trim();
            (f.trim().parse::<f64>().ok()?, if i.is_empty() { 0.0 } else { i.parse::<f64>().ok()? })
        }
        None => (0.0, rhs.trim_end_matches('"').trim().parse::<f64>().ok()?),
    };
    let real = ft * 12.0 + inch;
    (paper.is_finite() && real.is_finite() && paper > 0.0 && real > 0.0).then_some((paper, real))
}

/// The largest paper length a scale note without its "=" may give (inches): full size is a foot
/// to the foot.
const IMPLICIT_SCALE_MAX_PAPER_IN: f64 = 12.0;

/// A paper length followed by a real length in feet, with no "=" between them (`1/8" 1'-0"`):
/// the paper side is marked as inches or is a fraction, the real side carries a foot mark and is
/// at least as long. Anything else (a lone length, two lengths in feet) is no scale.
fn implicit_pair(t: &str) -> Option<f64> {
    let feet = t.find('\'')?;
    // the real length's number runs back from its foot mark
    let head = t.get(..feet)?;
    let start = head.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').len();
    if start == head.len() {
        return None;
    }
    let (lhs, rhs) = (t.get(..start)?, t.get(start..)?);
    let lhs = lhs.trim_end().trim_end_matches(['-', ' ']).trim_end();
    if lhs.is_empty() || lhs.contains('\'') || !(lhs.ends_with('"') || lhs.contains('/')) {
        return None;
    }
    let (paper, real) = paper_and_real(lhs, rhs)?;
    (paper <= IMPLICIT_SCALE_MAX_PAPER_IN && real >= paper).then(|| real / paper).filter(|k| k.is_finite() && *k <= 1e6)
}

// ---------------------------------------------------------------------------------------------
// Fix 1: Enhanced scale detection — per-viewport/drawing-title scale notes
// ---------------------------------------------------------------------------------------------

/// Check whether the sheet carries a "DO NOT SCALE" / "NTS" / "refer to architectural" note.
/// Checks both visible and hidden text.
fn has_do_not_scale_note(texts: &[TextOut]) -> bool {
    for t in texts {
        let up = t.value.trim().to_ascii_uppercase();
        if up.contains("DO NOT SCALE")
            || up.contains("NOT TO SCALE")
            || up == "NTS"
            || up == "N.T.S."
            || (up.contains("REFER") && up.contains("ARCHITECTURAL") && (up.contains("SCALE") || up.contains("DIMENSION")))
            || up.contains("DO NOT SCALE THIS DRAWING")
        {
            return true;
        }
    }
    false
}

/// A text a scale note may be read from: the page's own text or lettering read from strokes
/// or outlines (sheet points).
#[derive(Clone, Debug)]
struct NoteText {
    value: String,
    at: (f64, f64),
    height: f64,
    /// degrees, counter-clockwise
    rotation: f64,
    layer: Option<String>,
}

impl NoteText {
    fn of_text(t: &TextOut) -> Self {
        Self { value: t.value.clone(), at: t.at, height: t.height, rotation: t.rotation, layer: t.layer.clone() }
    }
    fn of_reading(t: &RecoveredText) -> Self {
        Self { value: t.value.clone(), at: t.at, height: t.height, rotation: t.rotation, layer: t.layer.clone() }
    }
}

/// Texts looked at for a note split in two ([`join_split_scale_notes`]), each side: a page with
/// more is a page of notes, and its scale is in its first ones.
const MAX_SPLIT_NOTE_PIECES: usize = 2000;

/// A scale note whose "=" didn't come through reads as two texts on one line, the paper length
/// (`SCALE 1/8"`) and the real one (`1'-0"`) a gap apart: each such pair joined, where it reads
/// as a scale ([`parse_scale_pair`]) and neither piece does alone.
fn join_split_scale_notes(texts: &[NoteText]) -> Vec<(NoteText, [usize; 2])> {
    let paper_piece = |v: &str| {
        let v = v.trim();
        v.len() <= 24 && !v.contains('\'') && !v.contains('=') && (v.ends_with('"') || v.ends_with(|c: char| c.is_ascii_digit()) && v.contains('/'))
    };
    let real_piece = |v: &str| {
        let v = v.trim();
        v.len() <= 16 && v.contains('\'') && v.starts_with(|c: char| c.is_ascii_digit() || c == '=' || c == '-')
    };
    let papers: Vec<(usize, &NoteText)> = texts.iter().enumerate().filter(|(_, t)| paper_piece(&t.value)).take(MAX_SPLIT_NOTE_PIECES).collect();
    let reals: Vec<(usize, &NoteText)> = texts.iter().enumerate().filter(|(_, t)| real_piece(&t.value)).take(MAX_SPLIT_NOTE_PIECES).collect();
    let mut out = Vec::new();
    for (ia, a) in papers {
        if !(a.height.is_finite() && a.height > 0.0) || parse_scale(&a.value).is_some() {
            continue;
        }
        let r = a.rotation.to_radians();
        let (ux, uy) = (r.cos(), r.sin());
        // the gap an "=" and its spaces leave, past the paper piece's own letters
        let reach = (a.value.trim().chars().count() as f64 + 6.0) * a.height;
        let mut best: Option<(f64, usize, &NoteText)> = None;
        for &(ib, b) in &reals {
            let same_size = b.height >= a.height * 0.7 && b.height <= a.height * 1.4;
            let turn = (b.rotation - a.rotation).rem_euclid(360.0);
            if !same_size || turn.min(360.0 - turn) > 2.0 {
                continue;
            }
            let (dx, dy) = (b.at.0 - a.at.0, b.at.1 - a.at.1);
            let along = dx * ux + dy * uy;
            let across = -dx * uy + dy * ux;
            if across.abs() <= a.height * 0.35 && along > 0.0 && along <= reach && best.is_none_or(|(d, _, _)| along < d) {
                best = Some((along, ib, b));
            }
        }
        let Some((_, ib, b)) = best else { continue };
        let value = format!("{} {}", a.value.trim(), b.value.trim().trim_start_matches(['=', '-', ' ']));
        if parse_scale_pair(&value).is_some() && parse_scale(&b.value).is_none() {
            out.push((NoteText { value, ..a.clone() }, [ia, ib]));
        }
    }
    out
}

/// Whether a reading is a length in whole feet whose marks didn't read (`1 O`, `1-0`: feet, a
/// gap or a dash, a zero) — [`unmarked_real_lengths`] decides by where it stands.
fn bare_feet_length(v: &str) -> bool {
    let t: Vec<char> = v.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    let Some((zero, feet)) = t.split_last() else { return false };
    (1..=2).contains(&feet.len()) && feet.iter().all(char::is_ascii_digit) && matches!(zero, 'O' | '0' | 'o') && v.trim().contains([' ', '-'])
}

/// A scale note's real length read off strokes without its foot and inch marks (`1 O` for
/// `1'-0"`, the marks too small to read and the 0 read as O): where it stands on the baseline
/// right after a paper length (`1/4`), a gap short of an "=" and its spaces away, it is that
/// length in feet (Q6905). Only the OCR's readings: a page's own text `1 0` is as printed.
fn unmarked_real_lengths(readings: &mut [NoteText]) {
    let bare_feet = bare_feet_length;
    let paper = |v: &str| {
        let v = v.trim().trim_end_matches('"');
        v.split_once('/')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()))
    };
    let papers: Vec<NoteText> = readings.iter().filter(|t| paper(&t.value)).take(MAX_SPLIT_NOTE_PIECES).cloned().collect();
    for r in readings.iter_mut().filter(|t| bare_feet(&t.value)).take(MAX_SPLIT_NOTE_PIECES) {
        let follows = papers.iter().any(|a| {
            let (ux, uy) = (a.rotation.to_radians().cos(), a.rotation.to_radians().sin());
            let (dx, dy) = (r.at.0 - a.at.0, r.at.1 - a.at.1);
            let along = dx * ux + dy * uy;
            let across = -dx * uy + dy * ux;
            let same_size = r.height >= a.height * 0.7 && r.height <= a.height * 1.4;
            same_size && across.abs() <= a.height * 0.35 && along > 0.0 && along <= (a.value.trim().chars().count() as f64 + 6.0) * a.height
        });
        if follows {
            let feet: String = r.value.chars().take_while(char::is_ascii_digit).collect();
            r.value = format!("{feet}'-0\"");
        }
    }
}

/// Detect scale notes in text entities, with preference for those on TITLE/BORDER layers or
/// near the bottom/right of the sheet (the title block area). Returns the best scale factor and
/// the source text.
fn detect_scale_note(texts: &[TextOut], sheet: (f64, f64)) -> Option<(f64, String)> {
    let notes: Vec<NoteText> = texts.iter().map(NoteText::of_text).collect();
    detect_scale_note_in(&notes, &[], sheet)
}

/// [`detect_scale_note`] over any texts: a note with its "=" (or its "SCALE" label), a paper and
/// a real length with no "=" between them, or the two pieces of one split at its gap. `context`
/// is the sheet's other texts (never a note themselves): a view title or a SCALE label beside a
/// note may be among them.
///
/// A paper/real pair with no "=" is a note only when it is a standard scale
/// ([`standard_pair_scale`]) and stands as a note ([`stands_as_note`]): two dimension strings
/// set side by side (`8"` beside `16'-8"`) read the same way, and are neither (Q6395).
fn detect_scale_note_in(texts: &[NoteText], context: &[NoteText], sheet: (f64, f64)) -> Option<(f64, String)> {
    struct Candidate {
        scale: f64,
        text: String,
        count: usize,
        priority: u8, // 0 = best (title block layer), 1 = bottom-right, 2 = anywhere
        /// read as a paper/real pair with no "=" and no SCALE word: never outranks a note
        /// that has either (Q6466)
        inferred: bool,
    }
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let joined = join_split_scale_notes(texts);
    let singles = texts.iter().enumerate().map(|(i, t)| (t, [i, i]));
    for (t, own) in singles.chain(joined.iter().map(|(t, own)| (t, *own))) {
        let v = t.value.trim();
        let up = v.to_ascii_uppercase();
        let k = if up.contains('=') || up.starts_with("SCALE") {
            if !(up.contains('\'') || up.contains('"') || up.contains(':')) {
                continue;
            }
            parse_scale(v)
        } else if up.contains('\'') {
            parse_scale_pair(v)
        } else {
            None
        };
        let Some(k) = k else { continue };
        // a pair with no "=": a standard scale, standing as a note (never a lone pair among a
        // plan's dimension strings)
        let inferred = !up.contains('=') && up.contains('\'') && parse_scale_pair(v).is_some();
        let k = if inferred {
            match standard_pair_scale(v) {
                Some(k) if stands_as_note(t, own, texts, context) => k,
                _ => continue,
            }
        } else {
            k
        };
        let key = scale_note_body(v).trim_start_matches(|c: char| !c.is_ascii_digit()).to_string();
        let layer_up = t.layer.as_deref().unwrap_or("").to_ascii_uppercase();
        let on_title = layer_up.contains("TITLE") || layer_up.contains("BORDER") || layer_up.contains("TBLOCK");
        // sheet position: the title block is typically in the bottom-right quadrant
        let (sx, sy) = (t.at.0 / 72.0, t.at.1 / 72.0);
        let in_title_area = sx > sheet.0 * 0.6 && sy < sheet.1 * 0.3;
        let priority = if on_title {
            0
        } else if in_title_area {
            1
        } else {
            2
        };
        if let Some(idx) = seen.get(&key) {
            if let Some(c) = candidates.get_mut(*idx) {
                c.count += 1;
                if priority < c.priority {
                    c.priority = priority;
                }
                c.inferred &= inferred;
            }
        } else {
            seen.insert(key.clone(), candidates.len());
            candidates.push(Candidate { scale: k, text: key, count: 1, priority, inferred });
        }
    }
    // best = a note with its "=" or SCALE word before any inferred pair, then lowest priority,
    // then most occurrences
    candidates.sort_by(|a, b| a.inferred.cmp(&b.inferred).then(a.priority.cmp(&b.priority)).then(b.count.cmp(&a.count)));
    candidates.into_iter().next().map(|c| (c.scale, c.text))
}

/// Engineering scales (feet to the inch) of the standard list, beside the architectural
/// inch-to-foot ones of [`imperial_scales`].
const ENGINEERING_FEET_PER_INCH: [f64; 12] = [10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 80.0, 100.0, 200.0, 300.0, 400.0, 500.0];

/// The drawing's standard scales (drawing inches per sheet inch, name): [`imperial_scales`] and
/// the engineering inch-to-feet scales. `feet_only` keeps the scales a paper length and a real
/// length in feet give (no metric ratio).
fn standard_scales(feet_only: bool) -> Vec<(f64, String)> {
    let mut v: Vec<(f64, String)> = imperial_scales()
        .into_iter()
        .filter(|sc| sc.is_valid() && sc.paper_units > 0.0 && (!feet_only || sc.name.contains('\'')))
        .map(|sc| (sc.drawing_units / sc.paper_units, sc.name))
        .collect();
    v.extend(ENGINEERING_FEET_PER_INCH.iter().map(|ft| (ft * 12.0, format!("1\" = {ft}'-0\""))));
    v
}

/// How closely (relative) a note without its "=" must give a standard scale.
const PAIR_STANDARD_TOLERANCE: f64 = 0.005;

/// The scale of a paper/real pair with no "=" ([`parse_scale_pair`], or after a SCALE label)
/// when it is one of the standard scales ([`standard_scales`]): `1/8" 1'-0"` is 96, `1" 20'` is
/// 240; `8" 16'-8"` (25) is two dimension strings, no scale.
pub fn standard_pair_scale(text: &str) -> Option<f64> {
    let k = implicit_pair(&scale_note_body(text))?;
    standard_scales(true).into_iter().map(|(s, _)| s).find(|s| (k / s - 1.0).abs() <= PAIR_STANDARD_TOLERANCE)
}

/// Texts looked at around a scale note for its view title, SCALE label or dimension strings.
const MAX_NOTE_CONTEXT_TEXTS: usize = 20_000;

/// Whether a paper/real pair stands as a scale note (Q6395): after a SCALE word (its own, or a
/// SCALE label just before or over it), under or beside a view title (lettering of words at
/// least its size), or on a title-block layer — and, but for a SCALE word, not among dimension
/// strings (another one within a few text heights). Where it stands on the sheet is no
/// evidence (Q6466): two dimension strings in the bottom-right corner read the same way.
/// `own` are the indices in `texts` of the pieces the note was read from.
fn stands_as_note(note: &NoteText, own: [usize; 2], texts: &[NoteText], context: &[NoteText]) -> bool {
    let h = note.height;
    if !(h.is_finite() && h > 0.0) {
        return false;
    }
    let body = note.value.trim().to_ascii_uppercase();
    if body.starts_with("SCALE") {
        return true;
    }
    let r = note.rotation.to_radians();
    let (ux, uy) = (r.cos(), r.sin());
    // the note's length along its line: its pieces' extent
    let width_of = |t: &NoteText| t.value.trim().chars().count() as f64 * t.height * 0.8;
    let mut len = width_of(note);
    for i in own {
        if let Some(p) = texts.get(i) {
            let along = (p.at.0 - note.at.0) * ux + (p.at.1 - note.at.1) * uy;
            len = len.max(along + width_of(p));
        }
    }
    let layer_up = note.layer.as_deref().unwrap_or("").to_ascii_uppercase();
    let in_title_block = layer_up.contains("TITLE") || layer_up.contains("BORDER") || layer_up.contains("TBLOCK");
    let mut titled = false;
    let mut scale_label = false;
    let mut dimensions = 0usize;
    let others = texts.iter().enumerate().filter(|(i, _)| !own.contains(i)).map(|(_, t)| t).chain(context).take(MAX_NOTE_CONTEXT_TEXTS);
    for t in others {
        if !(t.height.is_finite() && t.height > 0.0) {
            continue;
        }
        let (dx, dy) = (t.at.0 - note.at.0, t.at.1 - note.at.1);
        let along = dx * ux + dy * uy;
        let up = -dx * uy + dy * ux;
        if along.abs() > len + 12.0 * h || up.abs() > 12.0 * h {
            continue;
        }
        let v = t.value.trim().to_ascii_uppercase();
        if dimension_length(&v).is_some() {
            if along > -6.0 * h && along < len + 6.0 * h && up.abs() <= 6.0 * h {
                dimensions += 1;
            }
            continue;
        }
        let turn = (t.rotation - note.rotation).rem_euclid(360.0);
        if turn.min(360.0 - turn) > 2.0 {
            continue;
        }
        let tw = width_of(t);
        let overlaps = along < len + 2.0 * h && along + tw > -2.0 * h;
        let on_line = up.abs() <= 0.6 * h.max(t.height);
        // over it (a title or a label a line or two up), or beside it on its line
        let over = up > 0.5 * h && up <= 4.0 * h.max(t.height) && overlaps;
        let beside = on_line && (along + tw > -6.0 * h && along + tw <= 0.5 * h || along >= len - 0.5 * h && along <= len + 6.0 * h);
        if !(over || beside) {
            continue;
        }
        if v.trim_end_matches(':').trim() == "SCALE" {
            scale_label = true;
        } else if t.height >= h * 0.8 && v.chars().filter(char::is_ascii_alphabetic).count() >= 3 && !v.contains('\'') && !v.contains('"') {
            titled = true;
        }
    }
    scale_label || ((titled || in_title_block) && dimensions == 0)
}

/// A dimension string's length in inches: feet with their mark, then inches (`12'-6"`,
/// `3' - 4 1/2"`, `25'`). A value with any other word, or no foot mark, is none.
fn dimension_length(v: &str) -> Option<f64> {
    let t = v.trim().to_ascii_uppercase().replace(['\u{2019}', '\u{2032}'], "'").replace(['\u{201D}', '\u{2033}'], "\"");
    let t = if t.chars().any(|c| c.is_ascii_alphabetic() && c != 'O') { return None } else { t.replace('O', "0") };
    if t.len() > 16 || !t.chars().all(|c| c.is_ascii_digit() || " '\"-/.".contains(c)) {
        return None;
    }
    let (ft, rest) = t.split_once('\'')?;
    let ft: f64 = ft.trim().parse().ok()?;
    let rest = rest.trim().trim_start_matches('-').trim();
    let inch = rest.strip_suffix('"').unwrap_or(rest).trim();
    let inches = if inch.is_empty() {
        0.0
    } else if let Some((a, b)) = inch.split_once('/') {
        let (whole, num) = match a.trim().rsplit_once([' ', '-']) {
            Some((w, n)) => (w.trim().parse::<f64>().ok()?, n.trim().parse::<f64>().ok()?),
            None => (0.0, a.trim().parse::<f64>().ok()?),
        };
        let den: f64 = b.trim().parse().ok()?;
        (den > 0.0).then(|| whole + num / den)?
    } else {
        inch.parse::<f64>().ok()?
    };
    let len = ft * 12.0 + inches;
    (len.is_finite() && len > 0.0 && inches < 12.0 && ft <= DIMENSION_MAX_FEET).then_some(len)
}

/// The longest dimension string read for a sheet's scale (feet).
const DIMENSION_MAX_FEET: f64 = 5000.0;
/// Dimension strings and line segments looked at for a sheet's scale: a page with more is
/// read from its first ones.
const MAX_DIMENSION_TEXTS: usize = 5000;
const MAX_DIMENSION_SEGMENTS: usize = 400_000;
/// Grid cells (points) the segments are filed in, and the most cells one segment files in.
const DIMENSION_CELL: f64 = 36.0;
const MAX_CELLS_PER_SEGMENT: usize = 256;
/// Dimension strings that must agree, and how closely (relative), for a sheet's scale.
const DIMENSION_MIN_AGREE: usize = 3;
const DIMENSION_AGREE: f64 = 0.03;

/// A sheet's scale measured from its dimension strings.
#[derive(Debug, Clone, PartialEq)]
struct DimensionScale {
    /// drawing inches per sheet inch
    scale: f64,
    /// the dimension strings that agree on it, of `measured`
    agree: usize,
    measured: usize,
    /// the scale of the drawing's standard list it is (`1/8" = 1'-0"`), when one is that close
    named: Option<String>,
}

/// The one standard of `list` within `tolerance` (relative) of the measured scale `k` (Q6468):
/// none when two different ratios are that close, since the measurement can't tell them apart
/// (the same ratio listed twice is one standard; the first name stands).
fn nearest_standard(k: f64, list: Vec<(f64, String)>, tolerance: f64) -> Option<(f64, String)> {
    let mut close = list.into_iter().filter(|(s, _)| (s / k - 1.0).abs() <= tolerance);
    let first = close.next()?;
    close.all(|(s, _)| same_factor(s, first.0)).then_some(first)
}

/// The scale a sheet's dimension strings give, for a sheet whose scale note can't be read: each
/// dimension string's length ([`dimension_length`]) over the length of the line it is written
/// along (a stroke segment parallel to it, its middle beside the text, within two text heights).
/// At least [`DIMENSION_MIN_AGREE`] (and a third) of them must agree within
/// [`DIMENSION_AGREE`]; their scale is the feet standard that close ([`nearest_standard`] of
/// [`standard_scales`] without the metric ratios: the strings are feet and inches), else their
/// median.
fn scale_from_dimensions(texts: &[NoteText], strokes: &[Stroke]) -> Option<DimensionScale> {
    // the segments, filed by grid cell
    let mut segs: Vec<((f64, f64), (f64, f64))> = Vec::new();
    'all: for s in strokes {
        let close = if s.closed { s.pts.first().zip(s.pts.last()).map(|(a, b)| (*b, *a)) } else { None };
        for seg in s
            .pts
            .windows(2)
            .filter_map(|w| match w {
                [a, b] => Some((*a, *b)),
                _ => None,
            })
            .chain(close)
        {
            if segs.len() >= MAX_DIMENSION_SEGMENTS {
                break 'all;
            }
            let len = (seg.1.0 - seg.0.0).hypot(seg.1.1 - seg.0.1);
            if len.is_finite() && len > 1.0 {
                segs.push(seg);
            }
        }
    }
    let cell = |x: f64, y: f64| ((x / DIMENSION_CELL).floor() as i64, (y / DIMENSION_CELL).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, (a, b)) in segs.iter().enumerate() {
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let steps = ((len / (DIMENSION_CELL / 2.0)).ceil() as usize).clamp(1, MAX_CELLS_PER_SEGMENT);
        let mut last = None;
        for k in 0..=steps {
            let f = k as f64 / steps as f64;
            let c = cell(a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            if last != Some(c) {
                grid.entry(c).or_default().push(i);
                last = Some(c);
            }
        }
    }
    let mut ks: Vec<f64> = Vec::new();
    for t in texts.iter().filter(|t| t.height.is_finite() && t.height > 0.0 && t.height < 1e4).take(MAX_DIMENSION_TEXTS) {
        let Some(real) = dimension_length(&t.value) else { continue };
        let r = t.rotation.to_radians();
        let (ux, uy) = (r.cos(), r.sin());
        let h = t.height;
        let w = t.value.trim().chars().count() as f64 * h * 0.75;
        // the text's middle
        let c = (t.at.0 + ux * w / 2.0 - uy * h / 2.0, t.at.1 + uy * w / 2.0 + ux * h / 2.0);
        let reach = 2.0 * h;
        let (lo, hi) = (cell(c.0 - reach, c.1 - reach), cell(c.0 + reach, c.1 + reach));
        if hi.0.saturating_sub(lo.0).saturating_mul(hi.1.saturating_sub(lo.1)) > 64 {
            continue;
        }
        let mut best: Option<(f64, f64)> = None;
        let mut looked: HashSet<usize> = HashSet::new();
        for gx in lo.0..=hi.0 {
            for gy in lo.1..=hi.1 {
                for &i in grid.get(&(gx, gy)).into_iter().flatten() {
                    if !looked.insert(i) {
                        continue;
                    }
                    let Some(&(a, b)) = segs.get(i) else { continue };
                    let len = (b.0 - a.0).hypot(b.1 - a.1);
                    let (dx, dy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                    // parallel to the text
                    if (ux * dy - uy * dx).abs() > 0.035 || len < w * 0.8 {
                        continue;
                    }
                    let (px, py) = (c.0 - a.0, c.1 - a.1);
                    let along = (px * dx + py * dy) / len;
                    let off = (px * dy - py * dx).abs();
                    if !(0.15..=0.85).contains(&along) || off > reach {
                        continue;
                    }
                    if best.is_none_or(|(o, _)| off < o) {
                        best = Some((off, len));
                    }
                }
            }
        }
        if let Some((_, len)) = best {
            let k = real / (len / 72.0);
            if k.is_finite() && (1.0..=1e5).contains(&k) {
                ks.push(k);
            }
        }
    }
    ks.sort_by(f64::total_cmp);
    let n = ks.len();
    // the largest group within the tolerance of its smallest
    let mut best: Option<(usize, usize)> = None;
    let mut j = 0;
    for i in 0..n {
        let Some(&lo) = ks.get(i) else { break };
        j = j.max(i);
        while ks.get(j + 1).is_some_and(|&k| k <= lo * (1.0 + 2.0 * DIMENSION_AGREE)) {
            j += 1;
        }
        if best.is_none_or(|(a, b)| j - i > b - a) {
            best = Some((i, j));
        }
    }
    let (i, j) = best?;
    let agree = j - i + 1;
    if agree < DIMENSION_MIN_AGREE || agree * 3 < n {
        return None;
    }
    let median = *ks.get(i + agree / 2)?;
    // the strings are feet and inches: only the feet scales are candidates, never a metric ratio
    let named = nearest_standard(median, standard_scales(true), DIMENSION_AGREE);
    Some(match named {
        Some((k, name)) => DimensionScale { scale: k, agree, measured: n, named: Some(name) },
        None => DimensionScale { scale: median, agree, measured: n, named: None },
    })
}

// ---------------------------------------------------------------------------------------------
// Fix 2: Content-class layer assignment
// ---------------------------------------------------------------------------------------------

/// Content class for a PDF entity, used to assign layers by content type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ContentClass {
    /// Gray dashed long lines — structural grid
    Grid,
    /// Wall linework (heavy black lines forming closed regions)
    Wall,
    /// Text entities
    Text,
    /// Symbols (repeated small clusters, devices, fixtures)
    Symbol,
    /// Title block elements (near sheet border, in title block area)
    TitleBlock,
    /// Solid fills / hatches
    Hatch,
    /// Annotation / dimensions / leaders
    Anno,
    /// Everything else
    Geometry,
}

/// Classify a stroke by its visual characteristics and position on the sheet.
///
/// `to_sheet`: page points to displayed sheet inches. A stroke's points are the page's, unrotated;
/// `sheet` is the sheet as displayed, so on a rotated page only the displayed points can be held
/// against it (the raw ones put a third of the drawing past the sheet's edge, in the title block).
fn classify_stroke(s: &Stroke, sheet: (f64, f64), grid_lines: &HashSet<usize>, to_sheet: &dyn Fn(f64, f64) -> (f64, f64)) -> ContentClass {
    if grid_lines.contains(&s.order) {
        return ContentClass::Grid;
    }
    let (sw, sh) = (sheet.0 * 72.0, sheet.1 * 72.0);
    // title block: near the border of the sheet
    let shown: Vec<(f64, f64)> = s
        .pts
        .iter()
        .map(|(x, y)| {
            let (dx, dy) = to_sheet(*x, *y);
            (dx * 72.0, dy * 72.0)
        })
        .collect();
    if let Some(b) = bbox(std::slice::from_ref(&shown)) {
        let near_right = b[2] > sw * 0.95;
        let near_bottom = b[1] < sh * 0.05;
        let near_border = near_right || near_bottom || b[0] < sw * 0.02 || b[3] > sh * 0.98;
        if near_border && (b[2] - b[0] < sw * 0.4 || b[3] - b[1] < sh * 0.4) {
            return ContentClass::TitleBlock;
        }
    }
    // heavy black lines are likely walls
    let is_black = s.pen.rgb.iter().all(|c| *c <= 38);
    if is_black && s.pen.lw >= 35 {
        return ContentClass::Wall;
    }
    // thin lines with arrowhead-like short segments: annotation (dims, leaders)
    if s.pen.lw <= 15 && s.pts.len() <= 4 {
        let total_len: f64 = s.pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
        if total_len < sw.min(sh) * 0.15 && total_len > 1.0 {
            return ContentClass::Anno;
        }
    }
    ContentClass::Geometry
}

/// Detect grid lines: long, same-color, evenly spaced horizontal or vertical lines that span
/// most of the sheet — typically the structural grid on construction documents.
fn detect_grid_lines(strokes: &[Stroke], sheet: (f64, f64)) -> HashSet<usize> {
    let mut grid_orders = HashSet::new();
    let (sw, sh) = (sheet.0 * 72.0, sheet.1 * 72.0);
    let min_span = sw.min(sh) * 0.5;
    // collect long horizontal and vertical lines
    struct GridCandidate {
        order: usize,
        horizontal: bool,
        pos: f64, // the fixed coordinate (y for horizontal, x for vertical)
        pen: Pen,
    }
    let mut candidates: Vec<GridCandidate> = Vec::new();
    for s in strokes {
        if s.pts.len() < 2 || s.closed {
            continue;
        }
        let b = match bbox(std::slice::from_ref(&s.pts)) {
            Some(b) => b,
            None => continue,
        };
        let dx = b[2] - b[0];
        let dy = b[3] - b[1];
        // horizontal: spans most of the sheet width, thin vertically
        if dx > min_span && dy < 2.0 {
            candidates.push(GridCandidate { order: s.order, horizontal: true, pos: (b[1] + b[3]) / 2.0, pen: s.pen });
        }
        // vertical: spans most of the sheet height, thin horizontally
        if dy > min_span && dx < 2.0 {
            candidates.push(GridCandidate { order: s.order, horizontal: false, pos: (b[0] + b[2]) / 2.0, pen: s.pen });
        }
    }
    // group by direction and pen: ≥4 same-pen lines in one direction = grid
    let mut groups: HashMap<(bool, Pen), Vec<&GridCandidate>> = HashMap::new();
    for c in &candidates {
        groups.entry((c.horizontal, c.pen)).or_default().push(c);
    }
    for ((_, _), members) in &groups {
        if members.len() >= 4 {
            // check roughly even spacing
            let mut positions: Vec<f64> = members.iter().map(|c| c.pos).collect();
            positions.sort_by(f64::total_cmp);
            let spacings: Vec<f64> = positions.windows(2).map(|w| w[1] - w[0]).collect();
            if !spacings.is_empty() {
                let mean = spacings.iter().sum::<f64>() / spacings.len() as f64;
                let even = spacings.iter().all(|s| (*s - mean).abs() < mean * 0.3 + 5.0);
                if even {
                    for m in members {
                        grid_orders.insert(m.order);
                    }
                }
            }
        }
    }
    grid_orders
}

/// The content-class layer name for the given class.
fn content_class_layer(class: ContentClass) -> &'static str {
    match class {
        ContentClass::Grid => "E-GRID",
        ContentClass::Wall => "A-WALL",
        ContentClass::Text => "TEXT",
        ContentClass::Symbol => "E-DEVICE",
        ContentClass::TitleBlock => "TITLEBLOCK",
        ContentClass::Hatch => "HATCH",
        ContentClass::Geometry => "PDF-GEOMETRY",
        ContentClass::Anno => "ANNO",
    }
}

// ---------------------------------------------------------------------------------------------
// Fix 3: SHX text recovery — use invisible text (rendering mode 3) as the ground truth for
// stroked lettering, then fall back to feature-based glyph matching for any remainders.
// AutoCAD draws SHX text twice: once as linework (strokes) and once as invisible searchable
// text at the same position.  Matching hidden text to stroke clusters gives perfect accuracy.
// ---------------------------------------------------------------------------------------------

/// A page with this many real text items or more has its lettering as text: no OCR without
/// hidden text (Revit and TrueType prints; stroke OCR there only reads symbol ticks) unless
/// stroked lettering clearly outnumbers it (see [`OCR_STROKES_PER_CHAR`]).
const OCR_REAL_TEXT_LIMIT: usize = 100;

/// Loose glyph-sized strokes (outside real text) per real-text character above which a page's
/// lettering is mostly strokes and the OCR runs anyway: a plotted sheet with a few hundred
/// real labels and thousands of words of SHX lettering.
const OCR_STROKES_PER_CHAR: usize = 4;

/// The longest stroke side the OCR takes for lettering, by sheet size (points).
fn ocr_max_seg(sheet: (f64, f64)) -> f64 {
    (sheet.0.min(sheet.1) * 72.0 * 0.025).clamp(2.0, 40.0)
}

/// Most points a glyph stroke has: a plotted round letter (an 8, an S drawn in one stroke
/// with its arcs flattened) runs to a few dozen.
const OCR_MAX_STROKE_POINTS: usize = 64;

/// Whether a stroke could be (part of) a stroked glyph: a few points, glyph-sized, open or a
/// loop (the importer closes a D's stem and bowl, or an O, into one).
fn ocr_candidate(s: &Stroke, max_seg: f64) -> Option<[f64; 4]> {
    if s.pts.len() > OCR_MAX_STROKE_POINTS || (s.closed && s.pts.len() < 4) {
        return None;
    }
    // one stroke can draw a whole letter (a G, an 8): several times the letter's size
    let seg_len: f64 = s.pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
    if seg_len > max_seg * 8.0 || seg_len < 0.05 {
        return None;
    }
    let b = bbox(std::slice::from_ref(&s.pts))?;
    ((b[2] - b[0]) <= max_seg * 2.0 && (b[3] - b[1]) <= max_seg * 2.0).then_some(b)
}

/// Copies of one shape standing at least this many in a row, one step apart, are a pattern (a
/// hatch, a CMU or brick course, a tile grid, insulation loops), not lettering: a word never
/// prints one letter six times over at an even pitch.
const PATTERN_RUN: usize = 6;
/// A pattern's step is at most this many times its shape's size: the copies pack against each
/// other. Lettering in a table column stands a row apart, further than its letters are tall.
const PATTERN_PACKED: f64 = 1.25;
/// On a page lettered in real text, the longest step of a pattern's run in lettering heights
/// (a CMU course's cores stand 16" apart: three or four letters at 1/4" scale).
const PATTERN_SPACED: f64 = 4.0;
/// The shortest step of such a spaced run, in times its shape's size: the copies stand apart
/// (a core, then the block's web). A stroked table's column of one value stands a row apart,
/// under twice its letters' height, and is left to the OCR.
const PATTERN_APART: f64 = 2.0;
/// How near (times the shape's size) a copy must lie to where the step puts it, and each of its
/// points to its match: the copies of a pattern are the same drawing moved.
const PATTERN_TOLERANCE: f64 = 0.02;
/// Most neighbours of one shape the pattern search compares it with (hostile input: thousands of
/// identical dots in one spot).
const PATTERN_MAX_NEIGHBOURS: usize = 32;

/// The glyph-sized strokes (`candidates`: index and box, as [`ocr_candidate`] gives them) that
/// are copies of one shape repeated in a row at a regular, packed step ([`PATTERN_RUN`],
/// [`PATTERN_PACKED`]): a pattern, weighed as a group, never read as letters. A run along a line
/// covers a band or a grid as well (each of its rows is one). The shapes drawn inside a
/// pattern's copies that repeat with them (a block's cores, a tile's inner line) are the pattern
/// too (closed shapes only): their step is the copies' pitch, though they are smaller.
///
/// `spaced`: on a page lettered in its text layer, the longest step a run of copies standing
/// apart ([`PATTERN_APART`]) may take ([`PATTERN_SPACED`] lettering heights): there stroked
/// lettering is the odd title or seal, never one shape six times at an even step, so a CMU
/// wall's cores (each well apart from the next) are a pattern too. On a page lettered in strokes a row of tags can
/// stand evenly spaced, so only packed copies count there (`0.0`).
fn pattern_strokes(strokes: &[Stroke], candidates: &[(usize, [f64; 4])], spaced: f64) -> HashSet<usize> {
    // the same drawing moved has the same points, openness and size (to a twentieth of a point)
    let mut groups: HashMap<(usize, bool, i64, i64), Vec<(usize, [f64; 4])>> = HashMap::new();
    for &(i, b) in candidates {
        let Some(s) = strokes.get(i) else { continue };
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        if !(w.is_finite() && h.is_finite()) || w.max(h) <= 0.0 || s.pts.first().is_none_or(|p| !p.0.is_finite() || !p.1.is_finite()) {
            continue;
        }
        groups.entry((s.pts.len(), s.closed, (w * 20.0).round() as i64, (h * 20.0).round() as i64)).or_default().push((i, b));
    }
    let size_of = |b: &[f64; 4]| (b[2] - b[0]).max(b[3] - b[1]);
    let mut out = HashSet::new();
    for members in groups.values() {
        let size = members.first().map_or(0.0, |(_, b)| size_of(b));
        out.extend(pattern_runs(strokes, members, size * 0.05, size * PATTERN_PACKED));
        // (not specks: they are no lettering anyway, and thousands crowd one spot)
        if spaced > size * PATTERN_APART && size >= OCR_TINY * spaced / PATTERN_SPACED {
            out.extend(pattern_runs(strokes, members, size * PATTERN_APART, spaced));
        }
    }
    if out.is_empty() {
        return out;
    }
    // The pattern's copies, by the cell of their middle (a cell as big as the biggest copy).
    let copies: Vec<[f64; 4]> = candidates.iter().filter(|(i, _)| out.contains(i)).map(|(_, b)| *b).collect();
    let cell = copies.iter().map(size_of).fold(0.0f64, f64::max).max(0.05);
    let cell_of = |x: f64, y: f64| ((x / cell).floor() as i64, (y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<[f64; 4]>> = HashMap::new();
    for b in &copies {
        grid.entry(cell_of((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)).or_default().push(*b);
    }
    // the biggest copy holding a box, if one does
    let holder = |b: &[f64; 4]| -> Option<f64> {
        let (cx, cy) = cell_of((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        (cx - 1..=cx + 1)
            .flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y)))
            .filter_map(|c| grid.get(&c))
            .flatten()
            .filter(|o| o[0] <= b[0] && o[1] <= b[1] && o[2] >= b[2] && o[3] >= b[3] && size_of(o) > size_of(b))
            .map(size_of)
            .reduce(f64::max)
    };
    let mut inner = HashSet::new();
    // closed shapes only: a plot font's letters are open strokes, so the lettering in a table's
    // boxed cells (the same 20 in every row) is never taken for a cell's inner shape
    for (_, members) in groups.iter().filter(|((_, closed, _, _), _)| *closed) {
        let held: Vec<(usize, [f64; 4], f64)> =
            members.iter().filter(|(i, _)| !out.contains(i)).filter_map(|&(i, b)| Some((i, b, holder(&b)?))).collect();
        if held.len() < PATTERN_RUN {
            continue;
        }
        let reach = held.iter().map(|h| h.2).fold(0.0f64, f64::max) * PATTERN_PACKED;
        let held: Vec<(usize, [f64; 4])> = held.into_iter().map(|(i, b, _)| (i, b)).collect();
        let size = held.first().map_or(0.0, |(_, b)| size_of(b));
        inner.extend(pattern_runs(strokes, &held, size * 0.05, reach));
    }
    out.extend(inner);
    out
}

/// The members of one group of same-sized shapes (index and box) that stand in runs of
/// [`PATTERN_RUN`] identical copies or more, each the same step from the one before, a step
/// from `shortest` to `reach` long.
fn pattern_runs(strokes: &[Stroke], members: &[(usize, [f64; 4])], shortest: f64, reach: f64) -> HashSet<usize> {
    let mut out = HashSet::new();
    let size = members.first().map_or(0.0, |(_, b)| (b[2] - b[0]).max(b[3] - b[1]));
    if members.len() < PATTERN_RUN || !(size > 0.0 && reach.is_finite() && reach > 0.0) {
        return out;
    }
    let tol = (size * PATTERN_TOLERANCE).max(0.01);
    let anchor = |i: usize| strokes.get(i).and_then(|s| s.pts.first().copied()).unwrap_or((f64::NAN, f64::NAN));
    let cell_of = |p: (f64, f64)| ((p.0 / reach).floor() as i64, (p.1 / reach).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for &(i, _) in members {
        grid.entry(cell_of(anchor(i))).or_default().push(i);
    }
    let around = |p: (f64, f64)| {
        let (cx, cy) = cell_of(p);
        (cx - 1..=cx + 1).flat_map(move |x| (cy - 1..=cy + 1).map(move |y| (x, y))).filter_map(|c| grid.get(&c)).flatten().copied()
    };
    let same = |a: usize, b: usize| match (strokes.get(a), strokes.get(b)) {
        (Some(sa), Some(sb)) => {
            let (pa, pb) = (anchor(a), anchor(b));
            let o = (pb.0 - pa.0, pb.1 - pa.1);
            sa.pts.len() == sb.pts.len() && sa.pts.iter().zip(&sb.pts).all(|(p, q)| (q.0 - p.0 - o.0).abs() <= tol && (q.1 - p.1 - o.1).abs() <= tol)
        }
        _ => false,
    };
    // the copy of `a` whose anchor lies at `at`
    let copy_at = |a: usize, at: (f64, f64)| -> Option<usize> {
        around(at).find(|&b| b != a && (anchor(b).0 - at.0).abs() <= tol && (anchor(b).1 - at.1).abs() <= tol && same(a, b))
    };
    for &(a, _) in members {
        let pa = anchor(a);
        let neighbours: Vec<usize> = around(pa).filter(|&b| b != a).take(PATTERN_MAX_NEIGHBOURS).collect();
        for b in neighbours {
            let pb = anchor(b);
            let d = (pb.0 - pa.0, pb.1 - pa.1);
            let len = d.0.hypot(d.1);
            // one direction of each step, a real step, within reach, and the same shape
            if !(d.0 > tol || (d.0.abs() <= tol && d.1 > tol)) || len > reach || len < shortest || !same(a, b) {
                continue;
            }
            // start runs at their first copy only
            if copy_at(a, (pa.0 - d.0, pa.1 - d.1)).is_some() {
                continue;
            }
            let mut run = vec![a, b];
            while run.len() <= members.len() {
                let k = run.len() as f64;
                match copy_at(a, (pa.0 + d.0 * k, pa.1 + d.1 * k)) {
                    Some(c) => run.push(c),
                    None => break,
                }
            }
            if run.len() >= PATTERN_RUN {
                out.extend(run);
            }
        }
    }
    out
}

/// The style a recovered text is written in: the OCR's when no hidden text confirms it, unsure
/// under [`OCR_CELL_LOW_CONFIDENCE`].
fn ocr_style(rt: &RecoveredText) -> &'static str {
    match (rt.unconfirmed, rt.confidence) {
        (false, _) => "Standard",
        (true, Some(c)) if c < OCR_CELL_LOW_CONFIDENCE => OCR_UNSURE_STYLE,
        (true, _) => OCR_TEXT_STYLE,
    }
}

/// The confidence (0..1, its weakest character's) under which an OCR reading isn't inserted: at
/// the template threshold it is as likely a tick, a corner or a symbol's bars as a letter.
const OCR_MIN_CONFIDENCE: f64 = 0.2;

/// An OCR reading this sure (or surer) on a page lettered in strokes alone anchors a symbol
/// search as a real text tag does.
const OCR_TAG_CONFIDENCE: f64 = 0.8;

/// The gap (in the line's character widths) past which two glyphs of a run are two words.
const OCR_WORD_GAP: f64 = 0.6;
/// The same between two figures, one of them narrow (see [`NARROW_GLYPH_HEIGHTS`]): its place in
/// its character's cell is known only roughly (a plotted `1` a little left of its middle), so
/// the gap beside it reads wider than the figures' spacing.
const OCR_FIGURE_GAP_BESIDE_NARROW: f64 = 1.0;
/// A glyph narrower than this many of its line's heights is narrow (a `1`, an `I`): its ink is a
/// stroke, not its character's width.
const NARROW_GLYPH_HEIGHTS: f64 = 0.4;

/// A page with at least this many characters of real (visible) text is lettered in text: its
/// tables aren't read off strokes cell by cell, nor its tags.
const OCR_CELLS_REAL_CHARS: usize = 500;

/// Loose glyph-sized strokes (outside real text) per real (visible) character from which a page's
/// tables are lettered in strokes whatever its real text, with [`PdfOptions::table_cells`]
/// (Q6949): a title block filled in as text on a sheet plotted with stroked lettering (its firms,
/// addresses and project name run past [`OCR_CELLS_REAL_CHARS`]) still has its schedules in
/// strokes, read cell by cell. A page lettered in text keeps a few strokes per character at most
/// (its symbols, ticks and hatching beside its words; a sheet of real-text schedules with stroked
/// notes measured 4).
const OCR_CELLS_STROKES_PER_CHAR: usize = 6;

/// Cells holding two letters or digits or more a grid of lines has at least, to be a table whose
/// cells are read entry by entry.
const OCR_TABLE_WORDS: usize = 3;

/// A table cell's reading under this confidence is no entry (its strokes are a mark, not a
/// letter); over it, a lone glyph in a cell is the cell's value.
const OCR_CELL_MIN_CONFIDENCE: f64 = 0.3;
/// A table cell's reading under this confidence is counted as unsure ([`OcrReport::cells_low`]):
/// a table with many is asked about rather than trusted.
pub const OCR_CELL_LOW_CONFIDENCE: f64 = 0.6;

/// The page's usual lettering height (the median of its texts'), when it is lettered in real
/// text ([`OCR_REAL_TEXT_LIMIT`] texts or more); else 0.
fn real_lettering_height(texts: &[TextOut]) -> f64 {
    let mut heights: Vec<f64> = texts.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
    heights.sort_by(f64::total_cmp);
    if heights.len() < OCR_REAL_TEXT_LIMIT { 0.0 } else { heights.get(heights.len() / 2).copied().unwrap_or(0.0) }
}

/// The OCR's readings settled against the page's hidden text. A reading inside a hidden
/// string's box (where the PDF says that string is written: its start to its end, a letter
/// high) is that string's lettering: when the string was recovered already its strokes join
/// that text; else the reading becomes the string, one per string (the PDF says what is written
/// there; the OCR read `H`, `6`, `O` for `Hello`). Of the rest, a lone `O` drawn as one round
/// closed loop is a circle, and on a page with hidden text (the OCR fills in round real text
/// there) a reading under [`OCR_MIN_CONFIDENCE`] is too weak: neither is inserted (their
/// strokes stay linework). A page lettered in strokes alone keeps its weak readings (in the
/// unconfirmed OCR style): its room numbers are read there, and the sheet's registration needs
/// them. On a page lettered in real text, a reading no hidden string confirms that stands far
/// taller than the page's lettering and reads like no word is kept for review (it is linework
/// misread), and one taller than [`OCR_OUTSIZED`] times the page's tallest real text is no
/// lettering at all: not inserted (its strokes stay linework).
fn settle_ocr(
    ocr: Vec<RecoveredText>,
    texts: &[TextOut],
    strokes: &[Stroke],
    patterned: &HashSet<usize>,
    recovered: &mut [RecoveredText],
) -> Settled {
    // Each hidden string's box, a third of a letter round.
    let hidden: Vec<(&TextOut, [f64; 4])> = texts
        .iter()
        .filter(|t| t.layer.as_deref() == Some(HIDDEN_TEXT_LAYER) && !t.value.trim().is_empty())
        .map(|t| {
            let b = text_box(t);
            let m = t.height.max(0.5) / 3.0;
            (t, [b[0] - m, b[1] - m, b[2] + m, b[3] + m])
        })
        .collect();
    let mut taken: Vec<Option<RecoveredText>> = (0..hidden.len()).map(|_| None).collect();
    let mut kept = Vec::new();
    // The lettering's height on a plan lettered in real text, from that text (not the OCR's
    // readings: most of them there are walls and furniture misread). A page with little text has
    // none to go by.
    let lettering_height = real_lettering_height(texts);
    let tall = |h: f64, times: f64| lettering_height > 0.0 && h > times * lettering_height;
    // The tallest real text of a page lettered in real text (a title, the sheet number).
    let tallest = if lettering_height > 0.0 { texts.iter().map(|t| t.height).filter(|h| h.is_finite()).fold(0.0f64, f64::max) } else { 0.0 };
    let (mut from_hidden, mut circles, mut weak, mut outsized, mut tiny, mut lone) = (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut patterned_readings = 0usize;
    // A page lettered in its text layer (no hidden copies, its notes and tags real text): there
    // the OCR reads only what looks like lettering. A lone glyph is a word only inside a tag
    // shape (a circle, a hexagon, a box) sized like the page's text.
    let visible_chars: usize = texts.iter().filter(|t| t.layer.as_deref() != Some(HIDDEN_TEXT_LAYER)).map(|t| t.value.trim().chars().count()).sum();
    let text_lettered = hidden.is_empty() && lettering_height > 0.0 && visible_chars >= OCR_CELLS_REAL_CHARS;
    let tag_shapes: Vec<[f64; 4]> = if text_lettered {
        strokes
            .iter()
            .enumerate()
            .filter(|(i, s)| !patterned.contains(i) && ((s.closed && s.pts.len() >= 4) || round_loop(s)))
            .filter_map(|(_, s)| bbox(std::slice::from_ref(&s.pts)))
            .filter(|b| (b[2] - b[0]).max(b[3] - b[1]) <= OCR_TAG_SHAPE_MAX * lettering_height)
            .collect()
    } else {
        Vec::new()
    };
    // a reading inside a tag shape: round it, centred on it, a few times its size (not a CMU
    // block's outline with a core at one end, nor a room round a mark)
    let in_tag_shape = |rt: &RecoveredText| {
        let own: Vec<Vec<(f64, f64)>> = rt.stroke_indices.iter().filter_map(|i| strokes.get(*i)).map(|s| s.pts.clone()).collect();
        let Some(g) = bbox(&own) else { return false };
        let g_size = (g[2] - g[0]).max(g[3] - g[1]);
        let (gx, gy) = ((g[0] + g[2]) / 2.0, (g[1] + g[3]) / 2.0);
        tag_shapes.iter().any(|b| {
            let (w, h) = (b[2] - b[0], b[3] - b[1]);
            b[0] < g[0]
                && b[1] < g[1]
                && b[2] > g[2]
                && b[3] > g[3]
                && w.min(h) >= OCR_TAG_SHAPE_MIN * g_size
                && w.max(h) <= OCR_TAG_SHAPE_TIMES * g_size
                && (gx - (b[0] + b[2]) / 2.0).abs() <= OCR_TAG_CENTRED * w
                && (gy - (b[1] + b[3]) / 2.0).abs() <= OCR_TAG_CENTRED * h
        })
    };
    // Readings of one value and size repeated at an even step, standing apart: a pattern's
    // copies (a CMU course's cores read as `J`, `KH`) on a page whose lettering is real text.
    let in_runs = if text_lettered { reading_runs(&ocr, PATTERN_SPACED * lettering_height) } else { HashSet::new() };
    for (idx, rt) in ocr.into_iter().enumerate() {
        let on = hidden.iter().position(|(_, b)| rt.at.0 >= b[0] && rt.at.0 <= b[2] && rt.at.1 >= b[1] && rt.at.1 <= b[3]);
        match on.and_then(|i| Some((i, hidden.get(i)?.0))) {
            Some((i, h)) => {
                // Recovered already: the reading's strokes are more of that text's lettering.
                let near = h.height.max(0.5);
                if let Some(done) =
                    recovered.iter_mut().find(|r| r.value.trim() == h.value.trim() && (r.at.0 - h.at.0).hypot(r.at.1 - h.at.1) <= near)
                {
                    from_hidden += 1;
                    done.stroke_indices.extend(rt.stroke_indices);
                    continue;
                }
                // Not recovered: a reading of the string's own words stays as it was read; one
                // that isn't (a misread: `6` for `e`) takes the string.
                if reads_like(&rt.value, &h.value) {
                    kept.push(rt);
                    continue;
                }
                from_hidden += 1;
                let Some(slot) = taken.get_mut(i) else { continue };
                match slot {
                    Some(t) => t.stroke_indices.extend(rt.stroke_indices),
                    None => {
                        *slot = Some(RecoveredText {
                            at: h.at,
                            height: h.height,
                            value: h.value.trim().to_string(),
                            stroke_indices: rt.stroke_indices,
                            pen: rt.pen,
                            layer: rt.layer,
                            unconfirmed: false,
                            confidence: None,
                            review: false,
                            strokes_stay: false,
                            rotation: h.rotation,
                            in_cell: false,
                            read_as: None,
                        })
                    }
                }
            }
            None if matches!(rt.value.trim(), "O" | "o" | "0") && rt.stroke_indices.iter().any(|i| strokes.get(*i).is_some_and(round_loop)) => {
                circles += 1
            }
            None if !hidden.is_empty() && rt.confidence.is_some_and(|c| c < OCR_MIN_CONFIDENCE) => weak += 1,
            // Far taller than any real text on the page: walls, hatch or a door swing read as
            // letters. Not lettering: its strokes stay linework.
            None if tallest > 0.0 && rt.height > OCR_OUTSIZED * tallest => outsized += 1,
            // Far smaller than the page's lettering: a stipple's dots and specks, too small to
            // print a legible letter. Not lettering either.
            None if lettering_height > 0.0 && !rt.in_cell && rt.height < OCR_TINY * lettering_height => tiny += 1,
            // One of a run of the same reading at an even step, in no tag shape: a pattern.
            None if in_runs.contains(&idx) && !in_tag_shape(&rt) => patterned_readings += 1,
            // A lone glyph on a page lettered in real text, in no tag shape: a corner, a tick or a
            // hatch piece read as a letter. For review only, never a tag.
            None if text_lettered && !rt.in_cell && !reads_as_word(&rt.value) && !in_tag_shape(&rt) => {
                lone += 1;
                kept.push(RecoveredText { review: true, ..rt });
            }
            // On a page whose lettering has hidden copies, a reading where none is that reads like
            // no word is kept for review, not as the sheet's text.
            None if !hidden.is_empty() && !reads_as_word(&rt.value) => {
                let strokes_stay = tall(rt.height, OCR_TALL_MARKS);
                kept.push(RecoveredText { review: true, strokes_stay, ..rt });
            }
            // The same on a page lettered in real text with no hidden copies, for one that stands
            // far taller than the page's lettering (its strokes stay linework there anyway).
            None if hidden.is_empty() && tall(rt.height, OCR_TALL_READING) && !reads_as_word(&rt.value) => {
                kept.push(RecoveredText { review: true, ..rt });
            }
            None => {
                let strokes_stay = !hidden.is_empty() && tall(rt.height, OCR_TALL_READING);
                kept.push(RecoveredText { strokes_stay, ..rt });
            }
        }
    }
    kept.extend(taken.into_iter().flatten());
    Settled { kept, from_hidden, circles, weak, outsized, tiny, lone, patterned: patterned_readings }
}

/// How many times the page's real (visible) text the OCR's readings must hold, in characters,
/// for a page that prints more than a few labels in text (a title block, a stamp, a schedule) to
/// be lettered in strokes all the same: its readings are matched to the set's words (Q6905).
const OCR_LEXICON_SHARE: usize = 4;

/// Each OCR reading matched to the words the set prints ([`crate::pdf_lexicon::Lexicon`],
/// Q6905): a reading whose words read as vocabulary words within the OCR's look-alikes takes
/// those words and keeps what it read in `read_as`. A reading the vocabulary confirms (each of its
/// words one of the set's now, or as read) stands at `floor` confidence at least: the words
/// confirm what the strokes alone read unsure. Readings of hidden text (no confidence) aren't
/// touched. Returns how many readings changed.
fn apply_lexicon(readings: &mut [RecoveredText], lex: &crate::pdf_lexicon::Lexicon, floor: f64) -> usize {
    let mut changed = 0;
    for rt in readings.iter_mut() {
        let Some(c) = rt.confidence else { continue };
        match lex.correct(&rt.value) {
            Some(fix) => {
                rt.read_as = Some(std::mem::replace(&mut rt.value, fix.value));
                if fix.confirmed {
                    rt.confidence = Some(c.max(floor));
                }
                changed += 1;
            }
            None if c < floor && lex.confirms(&rt.value) => rt.confidence = Some(floor),
            None => {}
        }
    }
    changed
}

/// How far apart (in text heights) two readings in one column may stand, line to line: a
/// schedule's rows. Farther, the readings are no neighbours.
const MARK_COLUMN_MAX_GAP: f64 = 6.0;

/// Most OCR readings on a page the mark-column check looks through (each against each).
const MARK_COLUMN_MAX_READINGS: usize = 40_000;

/// Readings stacked in a column whose nearest neighbours above and below are marks of one family
/// (a schedule's mark column: `L7`, `LB`, `L9`), read as that family's mark
/// ([`crate::pdf_lexicon::Lexicon::family_mark`], Q6954): ahead of the set's words, which may
/// print the token as a word. A column is the readings of one direction whose starts lie within a
/// text height of each other across it; a neighbour is the nearest such reading up or down the
/// column, within [`MARK_COLUMN_MAX_GAP`] heights. Keeps what the OCR read in `read_as`. Returns
/// how many readings changed.
fn apply_mark_columns(readings: &mut [RecoveredText], lex: &crate::pdf_lexicon::Lexicon) -> usize {
    if readings.len() > MARK_COLUMN_MAX_READINGS {
        return 0;
    }
    // the OCR's readings are the neighbours (a row of another kind between two marks is no
    // mark); short tokens among them (a mark's two to four characters) may change
    let read = |rt: &RecoveredText| rt.confidence.is_some() && !rt.review;
    let short = |rt: &RecoveredText| read(rt) && (2..=4).contains(&rt.value.trim().chars().count());
    let neighbours: Vec<usize> = (0..readings.len()).filter(|i| readings.get(*i).is_some_and(read)).collect();
    let candidates: Vec<usize> = (0..readings.len()).filter(|i| readings.get(*i).is_some_and(short)).collect();
    let mut fixes: Vec<(usize, String)> = Vec::new();
    for &i in &candidates {
        let Some(rt) = readings.get(i) else { continue };
        let h = rt.height;
        if !(h.is_finite() && h > 0.0) {
            continue;
        }
        let (sin, cos) = rt.rotation.to_radians().sin_cos();
        // where `other` lies in this reading's frame: across the column and up it
        let frame = |o: &RecoveredText| {
            let (dx, dy) = (o.at.0 - rt.at.0, o.at.1 - rt.at.1);
            (dx * cos + dy * sin, -dx * sin + dy * cos)
        };
        let mut up: Option<(f64, usize)> = None;
        let mut down: Option<(f64, usize)> = None;
        for &j in &neighbours {
            let Some(o) = readings.get(j) else { continue };
            if j == i || (o.rotation - rt.rotation).abs() > 1.0 || (o.height - h).abs() > 0.5 * h {
                continue;
            }
            let (across, along) = frame(o);
            if across.abs() > h || along.abs() > MARK_COLUMN_MAX_GAP * h || along.abs() < 0.5 * h {
                continue;
            }
            let slot = if along > 0.0 { &mut up } else { &mut down };
            if slot.is_none_or(|(d, _)| along.abs() < d) {
                *slot = Some((along.abs(), j));
            }
        }
        let (Some((_, a)), Some((_, b))) = (up, down) else { continue };
        let (Some(above), Some(below)) = (readings.get(a), readings.get(b)) else { continue };
        if let Some(mark) = lex.family_mark(&rt.value, above.value.trim(), below.value.trim()) {
            fixes.push((i, mark));
        }
    }
    let changed = fixes.len();
    for (i, mark) in fixes {
        if let Some(rt) = readings.get_mut(i) {
            let read = std::mem::replace(&mut rt.value, mark);
            rt.read_as.get_or_insert(read);
        }
    }
    changed
}

/// What [`settle_ocr`] made of the OCR's readings.
struct Settled {
    /// The readings kept (some for review).
    kept: Vec<RecoveredText>,
    /// Readings that took the hidden string they lie on.
    from_hidden: usize,
    /// Lone round loops read as `O`: circles.
    circles: usize,
    /// Readings under the confidence floor on a page with hidden text.
    weak: usize,
    /// Readings far taller than any real text on the page ([`OCR_OUTSIZED`]).
    outsized: usize,
    /// Readings far smaller than the page's lettering ([`OCR_TINY`]).
    tiny: usize,
    /// Lone glyphs on a page lettered in real text, in no tag shape: kept for review only.
    lone: usize,
    /// Readings repeated at an even step on a page lettered in real text: a pattern, not drawn.
    patterned: usize,
}

/// A fraction of the page's usual lettering height under which an OCR reading on a page
/// lettered in real text is no lettering: specks a fifth as tall as the notes print no letter.
const OCR_TINY: f64 = 0.2;
/// The largest tag shape (a circle, a hexagon, a box round a lone mark) on a page lettered in
/// real text, in times its lettering height: past it the outline is a room, a block or a fixture.
const OCR_TAG_SHAPE_MAX: f64 = 5.0;
/// The smallest tag shape round a lone mark, in times the mark's own size: a tag's outline
/// stands clear of its letter.
const OCR_TAG_SHAPE_MIN: f64 = 1.2;
/// The largest, in times the mark's own size: a tag circle or box is two or three letters
/// across.
const OCR_TAG_SHAPE_TIMES: f64 = 4.0;
/// How far off a tag shape's middle (in times its width or height) its mark's middle may lie.
const OCR_TAG_CENTRED: f64 = 0.2;
/// A run of the same OCR reading at least this long is a pattern's copies ([`reading_runs`]).
const OCR_PATTERN_READINGS: usize = 4;
/// Most readings of one value the run search looks through (hostile input).
const OCR_PATTERN_MAX_GROUP: usize = 100_000;

/// The readings (indices) that stand in a run of [`OCR_PATTERN_READINGS`] or more of the same
/// value (its letters and digits) and size, each one even step from the one before (one copy
/// may be missing), a step at least twice the reading's height ([`PATTERN_APART`]) and at most
/// `reach`: a pattern's copies read as letters, never a page's lettering.
fn reading_runs(readings: &[RecoveredText], reach: f64) -> HashSet<usize> {
    let mut out = HashSet::new();
    if !(reach.is_finite() && reach > 0.0) {
        return out;
    }
    let mut groups: HashMap<(String, i64), Vec<usize>> = HashMap::new();
    for (i, rt) in readings.iter().enumerate() {
        let letters: String = rt.value.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).collect();
        if letters.is_empty() || !(rt.height.is_finite() && rt.height > 0.0) || !(rt.at.0.is_finite() && rt.at.1.is_finite()) {
            continue;
        }
        groups.entry((letters, (rt.height * 20.0).round() as i64)).or_default().push(i);
    }
    for members in groups.values().filter(|m| m.len() >= OCR_PATTERN_READINGS && m.len() <= OCR_PATTERN_MAX_GROUP) {
        let at = |i: usize| readings.get(i).map_or((f64::NAN, f64::NAN), |r| r.at);
        let height = members.first().and_then(|&i| readings.get(i)).map_or(0.0, |r| r.height);
        let tol = (height * 0.15).max(0.05);
        // the members by cell, a cell `reach` wide: a step reaches only the cells round
        let cell_of = |p: (f64, f64)| ((p.0 / reach).floor() as i64, (p.1 / reach).floor() as i64);
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for &m in members {
            grid.entry(cell_of(at(m))).or_default().push(m);
        }
        let around = |p: (f64, f64)| {
            let (cx, cy) = cell_of(p);
            (cx - 1..=cx + 1).flat_map(move |x| (cy - 1..=cy + 1).map(move |y| (x, y))).filter_map(|c| grid.get(&c)).flatten().copied()
        };
        let find = |p: (f64, f64)| around(p).find(|&c| (at(c).0 - p.0).abs() <= tol && (at(c).1 - p.1).abs() <= tol);
        for &a in members {
            let pa = at(a);
            let near: Vec<usize> = around(pa).filter(|&b| b != a).take(PATTERN_MAX_NEIGHBOURS).collect();
            for b in near {
                let pb = at(b);
                let d = (pb.0 - pa.0, pb.1 - pa.1);
                let len = d.0.hypot(d.1);
                if !(d.0 > tol || (d.0.abs() <= tol && d.1 > tol)) || len > reach || len < PATTERN_APART * height {
                    continue;
                }
                // from the run's first copy only
                if find((pa.0 - d.0, pa.1 - d.1)).is_some() || find((pa.0 - 2.0 * d.0, pa.1 - 2.0 * d.1)).is_some() {
                    continue;
                }
                let (mut run, mut k, mut missed) = (vec![a], 1.0, 0);
                while missed <= 1 && run.len() <= members.len() {
                    match find((pa.0 + d.0 * k, pa.1 + d.1 * k)) {
                        Some(c) => {
                            run.push(c);
                            missed = 0;
                        }
                        None => missed += 1,
                    }
                    k += 1.0;
                }
                if run.len() >= OCR_PATTERN_READINGS {
                    out.extend(run);
                }
            }
        }
    }
    out
}

/// How many times the page's tallest real text an OCR reading may stand and still be lettering,
/// on a page lettered in real text: past it, the strokes read are a plan's linework (a reading
/// 10 ft high on a 1/4" plan is a wall run or a door swing, not a tag).
const OCR_OUTSIZED: f64 = 4.0;

/// How many times the page's usual lettering height an OCR reading no hidden string confirms may
/// stand and still be taken for lettering.
const OCR_TALL_READING: f64 = 2.5;
/// The same for one that reads like no word (a period or a parenthesis read alone stays lettering).
const OCR_TALL_MARKS: f64 = 1.5;

/// Whether an OCR reading reads like a word, a number or a mark a drawing prints (`151`, `A-1`,
/// `XA`, `#12`): two letters or digits at least, making up most of it (not `U`, not `M L#.'`).
fn reads_as_word(reading: &str) -> bool {
    let t = reading.trim();
    let alnum = t.chars().filter(|c| c.is_alphanumeric()).count();
    let other = t.chars().filter(|c| !c.is_alphanumeric() && !c.is_whitespace()).count();
    alnum >= 2 && alnum >= 2 * other
}

/// Whether an OCR reading reads a string: its letters and digits run in the string's order and
/// make up at least 60% of the string's (a whole word misread a little; not a fragment like
/// `H L` read off `Hello`), any case.
fn reads_like(reading: &str, string: &str) -> bool {
    let h: Vec<char> = string.chars().filter(|c| c.is_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    let r: Vec<char> = reading.chars().filter(|c| c.is_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    if r.is_empty() || h.is_empty() {
        return false;
    }
    let mut it = h.iter();
    let in_order = r.iter().all(|c| it.any(|x| x == c));
    in_order && 5 * r.len() >= 3 * h.len()
}

/// A stroke that is a circle: closed (or ending where it starts), every point the same distance
/// from its middle to within 12%. A plot font's `O` is taller than wide; a circle is round.
fn round_loop(s: &Stroke) -> bool {
    let (Some(first), Some(last)) = (s.pts.first(), s.pts.last()) else { return false };
    let n = s.pts.len();
    if n < 8 {
        return false;
    }
    let c = s.pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    let c = (c.0 / n as f64, c.1 / n as f64);
    let radii: Vec<f64> = s.pts.iter().map(|p| (p.0 - c.0).hypot(p.1 - c.1)).collect();
    let (lo, hi) = radii.iter().fold((f64::INFINITY, 0.0f64), |a, r| (a.0.min(*r), a.1.max(*r)));
    let closes = s.closed || (first.0 - last.0).hypot(first.1 - last.1) <= 0.1 * hi;
    closes && hi > 0.0 && lo / hi >= 0.88
}

/// The cells of the window `lo..=hi` (x, then y), a count that saturates instead of
/// overflowing (cells come from hostile coordinates, cast with saturation).
fn grid_window_cells(lo: (i64, i64), hi: (i64, i64)) -> i64 {
    let span = |a: i64, b: i64| b.saturating_sub(a).saturating_add(1).max(0);
    span(lo.0, hi.0).saturating_mul(span(lo.1, hi.1))
}

/// The occupied cells of a spatial grid inside the window `lo..=hi`, in the order a walk of the
/// window visits them (x, then y). The window comes from the file (a text height, a coordinate)
/// and is hostile: a text a billion points high asks for a window of billions of cells. When
/// the window holds more cells than the grid has occupied, the grid's own cells are tested
/// against it instead (sorted, so the order doesn't depend on the hash), so the cost is
/// bounded by the grid, never by the window.
fn grid_window<V>(grid: &HashMap<(i64, i64), V>, lo: (i64, i64), hi: (i64, i64)) -> Vec<&V> {
    let cells = grid_window_cells(lo, hi);
    if cells <= i64::try_from(grid.len()).unwrap_or(i64::MAX) {
        let mut found = Vec::new();
        for gx in lo.0..=hi.0 {
            for gy in lo.1..=hi.1 {
                if let Some(v) = grid.get(&(gx, gy)) {
                    found.push(v);
                }
            }
        }
        return found;
    }
    let mut found: Vec<(&(i64, i64), &V)> = grid.iter().filter(|((gx, gy), _)| (lo.0..=hi.0).contains(gx) && (lo.1..=hi.1).contains(gy)).collect();
    found.sort_unstable_by_key(|(k, _)| **k);
    found.into_iter().map(|(_, v)| v).collect()
}

/// Whether a text height read from the file is a damaged value on a sheet `sheet_pts` across
/// (points): not a number, or taller than the sheet. Such a text is no lettering on the sheet,
/// and its height is never a search box.
fn damaged_text_height(height: f64, sheet_pts: (f64, f64)) -> bool {
    !height.is_finite() || height > sheet_pts.0.max(sheet_pts.1).max(72.0)
}

/// The boxes of a page's visible real text items (or its hidden ones, [`TextCover::hidden`]), a
/// quarter letter round, for finding what lies on them.
struct TextCover {
    boxes: Vec<[f64; 4]>,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

impl TextCover {
    const CELL: f64 = 36.0;

    fn new(texts: &[TextOut]) -> TextCover {
        Self::of(texts, false)
    }

    /// The boxes of the hidden texts: the searchable copies of lettering drawn as strokes.
    fn hidden(texts: &[TextOut]) -> TextCover {
        Self::of(texts, true)
    }

    fn of(texts: &[TextOut], hidden: bool) -> TextCover {
        let mut boxes: Vec<[f64; 4]> = Vec::new();
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for t in texts.iter().filter(|t| !t.value.trim().is_empty() && (t.layer.as_deref() == Some(HIDDEN_TEXT_LAYER)) == hidden) {
            let h = t.height.max(0.5);
            let (dx, dy) = (t.end.0 - t.at.0, t.end.1 - t.at.1);
            let len = dx.hypot(dy);
            // the text's up direction (perpendicular to its baseline)
            let (ux, uy) = if len > 1e-9 { (-dy / len, dx / len) } else { (0.0, 1.0) };
            let corners = [t.at, t.end, (t.at.0 + ux * h, t.at.1 + uy * h), (t.end.0 + ux * h, t.end.1 + uy * h)];
            let pad = h * 0.25;
            let b =
                corners.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
            let b = [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad];
            let (gx0, gy0, gx1, gy1) = (
                (b[0] / Self::CELL).floor() as i64,
                (b[1] / Self::CELL).floor() as i64,
                (b[2] / Self::CELL).floor() as i64,
                (b[3] / Self::CELL).floor() as i64,
            );
            // a long note spans many cells; a hostile one is capped
            if grid_window_cells((gx0, gy0), (gx1, gy1)) > 2_000 {
                continue;
            }
            let bi = boxes.len();
            boxes.push(b);
            for gx in gx0..=gx1 {
                for gy in gy0..=gy1 {
                    grid.entry((gx, gy)).or_default().push(bi);
                }
            }
        }
        TextCover { boxes, grid }
    }

    /// Whether a point lies on one of the texts.
    fn covers(&self, x: f64, y: f64) -> bool {
        let Some(cands) = self.grid.get(&((x / Self::CELL).floor() as i64, (y / Self::CELL).floor() as i64)) else { return false };
        cands.iter().filter_map(|&bi| self.boxes.get(bi)).any(|t| x >= t[0] && x <= t[2] && y >= t[1] && y <= t[3])
    }
}

/// The strokes that lie on a visible real text item: a plotted copy of the text, which the
/// text already is.  The OCR leaves them alone.  (Strokes under hidden text are the lettering
/// the hidden text stands for; what its own recovery didn't claim, the OCR may read.)
fn strokes_under_text(strokes: &[Stroke], texts: &[TextOut]) -> HashSet<usize> {
    let cover = TextCover::new(texts);
    let mut under = HashSet::new();
    if cover.boxes.is_empty() {
        return under;
    }
    for (i, s) in strokes.iter().enumerate() {
        let Some(b) = bbox(std::slice::from_ref(&s.pts)) else { continue };
        if cover.covers((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0) {
            under.insert(i);
        }
    }
    under
}

/// Glyph-sized pieces of filled outlines one page's lettering reader looks at, at most.
const MAX_OUTLINE_GLYPHS: usize = 50_000;

/// The confidence (its weakest glyph's) under which a reading of outlined lettering that no
/// hidden string confirms is dropped. Measured on filled outlines of sans faces (regular,
/// condensed, bold, mono): their words read at 0.61 and up; filled pictograms beside plan
/// tags (an accessible-room wheelchair, a hearing-assistance ear) at about 0.5, a serif face's
/// misreadings at 0.46–0.60.
const OUTLINE_MIN_CONFIDENCE: f64 = 0.6;

/// Whether a glyph's centre lines are bars across and up the sheet only, a few of them (a
/// piece of wall poché, a corner, a box: or an E, F, H, I, L, T): lettering that has no curve
/// or slant can't be told from them.
fn bar_shape(lines: &[(Vec<(f64, f64)>, bool)]) -> bool {
    let mut segments = 0usize;
    for (pts, closed) in lines {
        let ring = if *closed { pts.first().copied() } else { None };
        for w in pts.windows(2).map(|w| (w[0], w[1])).chain(ring.and_then(|f| Some((*pts.last()?, f)))) {
            let ((x0, y0), (x1, y1)) = w;
            let (dx, dy) = ((x1 - x0).abs(), (y1 - y0).abs());
            let len = dx.hypot(dy);
            if len < 1e-9 {
                continue;
            }
            if dx > len * 0.15 && dy > len * 0.15 {
                return false;
            }
            segments += 1;
        }
    }
    segments <= 6
}

/// Loops one fill may have for its glyphs to be read (a word converted to outlines has two or
/// three per letter; a merged dot pattern has thousands).
const MAX_OUTLINE_LOOPS: usize = 2_000;

/// What the outlined-lettering reader found on a page.
#[derive(Default)]
struct OutlineRead {
    texts: Vec<RecoveredText>,
    /// Fills whose lettering a hidden string confirmed (they move to [`SHX_SOURCE_LAYER`]).
    fills: HashSet<usize>,
    /// Glyph shapes it read: filled glyphs thinned to their centre lines, and glyph strokes.
    shapes: usize,
    /// Readings under [`OUTLINE_MIN_CONFIDENCE`], dropped.
    weak: usize,
    /// Unconfirmed readings that read as no word (one letter or digit, marks spaced like
    /// letters, punctuation), or of shapes made of straight bars only (wall poché, door
    /// frames: they read as I, L, J, T), dropped.
    plain: usize,
    /// More glyph-sized outline pieces than [`MAX_OUTLINE_GLYPHS`]: the rest weren't read.
    capped: bool,
    /// Readings the lexicon matched to the set's words ([`apply_lexicon`]).
    lexicon: usize,
}

/// The glyphs of a filled outline: its loops grouped by overlapping boxes (a letter's outline
/// with the holes inside it, a dot beside its stem as its own), each with its box.
fn outline_glyphs(f: &Fill) -> Vec<(Vec<usize>, [f64; 4])> {
    let boxes: Vec<(usize, [f64; 4])> =
        f.loops.iter().enumerate().filter(|(_, l)| l.len() >= 3).filter_map(|(i, l)| Some((i, bbox(std::slice::from_ref(l))?))).collect();
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (boxes.get(a).map_or(0.0, |b| b.1[0]), boxes.get(b).map_or(0.0, |b| b.1[0]));
        x.total_cmp(&y)
    });
    // union-find over the loops whose boxes overlap (swept left to right)
    let mut parent: Vec<usize> = (0..boxes.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        for _ in 0..64 {
            let p = parent.get(i).copied().unwrap_or(i);
            if p == i {
                break;
            }
            let gp = parent.get(p).copied().unwrap_or(p);
            if let Some(slot) = parent.get_mut(i) {
                *slot = gp;
            }
            i = gp;
        }
        i
    }
    for (k, &a) in order.iter().enumerate() {
        let Some(&(_, ba)) = boxes.get(a) else { continue };
        for &b in order.iter().skip(k + 1) {
            let Some(&(_, bb)) = boxes.get(b) else { continue };
            if bb[0] > ba[2] {
                break;
            }
            if bb[1] <= ba[3] && bb[3] >= ba[1] {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                if ra != rb
                    && let Some(slot) = parent.get_mut(ra.max(rb))
                {
                    *slot = ra.min(rb);
                }
            }
        }
    }
    let mut groups: BTreeMap<usize, (Vec<usize>, [f64; 4])> = BTreeMap::new();
    for (k, &(li, b)) in boxes.iter().enumerate() {
        let r = root(&mut parent, k);
        let e = groups.entry(r).or_insert_with(|| (Vec::new(), b));
        e.0.push(li);
        e.1 = [e.1[0].min(b[0]), e.1[1].min(b[1]), e.1[2].max(b[2]), e.1[3].max(b[3])];
    }
    groups.into_values().collect()
}

/// One filled glyph: its pieces (a fill and the loops of it that belong to the glyph) and its box.
struct OutlineGlyph {
    pieces: Vec<(usize, Vec<usize>)>,
    bbox: [f64; 4],
}

/// How far a piece's box must overlap another's, as a share of the smaller one's width and of
/// its height, for the two to be one glyph: the stem and flag of a 1, the strokes of an A or
/// an E overlap most of the smaller piece; two letters a font kerns together a sliver.
const PIECE_OVERLAP: f64 = 0.3;
/// The biggest a filled speck read as a period may be, as a share of the page's glyph size
/// ([`ocr_max_seg`]): a period of the largest title-block lettering, not a column mark.
const SPECK_SIZE: f64 = 0.25;

/// Pairs of pieces side by side across the page [`outline_glyph_pieces`] compares at most (a
/// column of lettering puts every piece beside every other; past this the rest stay apart).
const MAX_PIECE_PAIRS: usize = 20_000_000;

/// How much bigger than its biggest piece a glyph joined from pieces may be (its longer side):
/// pieces of one glyph stay inside its box; a neighbouring letter would widen it.
const PIECE_GROWTH: f64 = 1.3;

/// The smallest glyph the outlined-lettering reader reads (its longer side, points): smaller is
/// a speck of a stipple or a sand hatch.
const MIN_OUTLINE_GLYPH: f64 = 1.5;

/// Grid cells (twice the page's glyph size each way) a counted piece's reach or a piece spans
/// at most: a reach is 3.6 times a piece no bigger than two cells.
const MAX_REACH_CELLS: i64 = 64;

/// The filled glyphs of a page: each fill's glyphs ([`outline_glyphs`]), and a glyph some pages
/// fill in several pieces (one fill per stroke: an A's two legs, a 1's stem and flag, a C's arc
/// and its ends) joined into one, so its holes and centre lines are the whole glyph's. Pieces
/// join when they have the same pen, their boxes overlap most of the smaller one, and the
/// joined box stays the size of its biggest piece.
///
/// The cheap filters run before a piece counts toward the cap, so the cap bounds the work, not
/// the input seen: a piece bigger than a glyph is left out; one too small to make a glyph even
/// joined ([`MIN_OUTLINE_GLYPH`] over [`PIECE_GROWTH`]) or under visible real text (that text's
/// copy) counts for nothing and is kept only where a glyph joined round a counted piece could
/// reach it. More than [`MAX_OUTLINE_GLYPHS`] counted pieces (or as many kept beside them, or
/// [`MAX_PIECE_PAIRS`] pairs) sets `capped` and the rest are left out (left apart).
fn outline_glyph_pieces(
    fills: &[Fill],
    taken_fills: &HashSet<usize>,
    max_seg: f64,
    cover: &TextCover,
    glyph_orders: &HashSet<usize>,
    capped: &mut bool,
) -> Vec<OutlineGlyph> {
    // whether a piece is in at all (Some), and whether it counts (true): a glyph's own piece
    let class = |b: &[f64; 4], drawn_as_glyph: bool| -> Option<bool> {
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        if w > max_seg * 2.0 || h > max_seg * 2.0 {
            return None;
        }
        let covered = !drawn_as_glyph && cover.covers((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        Some(w.max(h) >= MIN_OUTLINE_GLYPH / PIECE_GROWTH && !covered)
    };
    // (fill, its glyph's place in the fill, loops, box): in the fill's order, as drawn
    let mut found: Vec<(usize, usize, Vec<usize>, [f64; 4])> = Vec::new();
    let mut other_fills: Vec<usize> = Vec::new();
    'fills: for (fi, f) in fills.iter().enumerate() {
        if taken_fills.contains(&fi) || f.loops.len() > MAX_OUTLINE_LOOPS {
            continue;
        }
        let drawn_as_glyph = glyph_orders.contains(&f.order);
        let mut others = false;
        for (k, (loops, b)) in outline_glyphs(f).into_iter().enumerate() {
            match class(&b, drawn_as_glyph) {
                None => {}
                Some(false) => others = true,
                Some(true) => {
                    if found.len() >= MAX_OUTLINE_GLYPHS {
                        *capped = true;
                        break 'fills;
                    }
                    found.push((fi, k, loops, b));
                }
            }
        }
        if others {
            other_fills.push(fi);
        }
    }
    // where a glyph joined round each counted piece can reach: its box grown by its longer side
    // times PIECE_GROWTH every way (a joined glyph stays inside that)
    let cell = max_seg.max(1.0) * 2.0;
    let key = |x: f64, y: f64| ((x / cell).floor() as i64, (y / cell).floor() as i64);
    let reach: Vec<[f64; 4]> = found
        .iter()
        .map(|p| {
            let b = p.3;
            let g = (b[2] - b[0]).max(b[3] - b[1]) * PIECE_GROWTH;
            [b[0] - g, b[1] - g, b[2] + g, b[3] + g]
        })
        .collect();
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (ri, r) in reach.iter().enumerate() {
        let (lo, hi) = (key(r[0], r[1]), key(r[2], r[3]));
        // a reach spans a few cells (a box that isn't finite would span them all)
        if grid_window_cells(lo, hi) > MAX_REACH_CELLS {
            continue;
        }
        for gx in lo.0..=hi.0 {
            for gy in lo.1..=hi.1 {
                grid.entry((gx, gy)).or_default().push(ri);
            }
        }
    }
    let reached = |b: &[f64; 4]| {
        let (lo, hi) = (key(b[0], b[1]), key(b[2], b[3]));
        grid_window_cells(lo, hi) <= MAX_REACH_CELLS
            && (lo.0..=hi.0).any(|gx| {
                (lo.1..=hi.1).any(|gy| {
                    grid.get(&(gx, gy)).is_some_and(|rs| {
                        rs.iter().filter_map(|&ri| reach.get(ri)).any(|r| b[0] <= r[2] && b[2] >= r[0] && b[1] <= r[3] && b[3] >= r[1])
                    })
                })
            })
    };
    let mut kept = 0usize;
    'others: for fi in other_fills {
        let Some(f) = fills.get(fi) else { continue };
        let drawn_as_glyph = glyph_orders.contains(&f.order);
        for (k, (loops, b)) in outline_glyphs(f).into_iter().enumerate() {
            if class(&b, drawn_as_glyph) != Some(false) || !reached(&b) {
                continue;
            }
            if kept >= MAX_OUTLINE_GLYPHS {
                *capped = true;
                break 'others;
            }
            kept += 1;
            found.push((fi, k, loops, b));
        }
    }
    found.sort_by_key(|p| (p.0, p.1));
    let pieces: Vec<(usize, Vec<usize>, [f64; 4])> = found.into_iter().map(|(fi, _, loops, b)| (fi, loops, b)).collect();
    let n = pieces.len();
    let mut parent: Vec<usize> = (0..n).collect();
    let mut boxes: Vec<[f64; 4]> = pieces.iter().map(|p| p.2).collect();
    let mut longest: Vec<f64> = pieces.iter().map(|p| (p.2[2] - p.2[0]).max(p.2[3] - p.2[1])).collect();
    fn root(parent: &[usize], mut i: usize) -> usize {
        for _ in 0..parent.len() {
            match parent.get(i) {
                Some(&p) if p != i => i = p,
                _ => break,
            }
        }
        i
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let (x, y) = (pieces.get(a).map_or(0.0, |p| p.2[0]), pieces.get(b).map_or(0.0, |p| p.2[0]));
        x.total_cmp(&y)
    });
    let mut pairs = 0usize;
    'pairs: for (k, &a) in order.iter().enumerate() {
        let Some((fa, _, ba)) = pieces.get(a) else { continue };
        let Some(pa) = fills.get(*fa).map(|f| f.pen) else { continue };
        for &b in order.iter().skip(k + 1) {
            let Some((fb, _, bb)) = pieces.get(b) else { continue };
            if bb[0] > ba[2] {
                break;
            }
            pairs += 1;
            if pairs > MAX_PIECE_PAIRS {
                *capped = true;
                break 'pairs;
            }
            if fa == fb || fills.get(*fb).map(|f| f.pen) != Some(pa) {
                continue;
            }
            let ox = ba[2].min(bb[2]) - ba[0].max(bb[0]);
            let oy = ba[3].min(bb[3]) - ba[1].max(bb[1]);
            let (mw, mh) = ((ba[2] - ba[0]).min(bb[2] - bb[0]), (ba[3] - ba[1]).min(bb[3] - bb[1]));
            if ox < mw * PIECE_OVERLAP || oy < mh * PIECE_OVERLAP || ox <= 0.0 || oy <= 0.0 {
                continue;
            }
            let (ra, rb) = (root(&parent, a), root(&parent, b));
            if ra == rb {
                continue;
            }
            let (Some(&ja), Some(&jb)) = (boxes.get(ra), boxes.get(rb)) else { continue };
            let joined = [ja[0].min(jb[0]), ja[1].min(jb[1]), ja[2].max(jb[2]), ja[3].max(jb[3])];
            let big = longest.get(ra).copied().unwrap_or(0.0).max(longest.get(rb).copied().unwrap_or(0.0));
            if (joined[2] - joined[0]).max(joined[3] - joined[1]) > big * PIECE_GROWTH {
                continue;
            }
            let (keep, gone) = (ra.min(rb), ra.max(rb));
            if let Some(slot) = parent.get_mut(gone) {
                *slot = keep;
            }
            if let Some(slot) = boxes.get_mut(keep) {
                *slot = joined;
            }
            if let Some(slot) = longest.get_mut(keep) {
                *slot = big;
            }
        }
    }
    let mut glyphs: BTreeMap<usize, OutlineGlyph> = BTreeMap::new();
    for (i, (fi, loops, _)) in pieces.into_iter().enumerate() {
        let r = root(&parent, i);
        let bbox = boxes.get(r).copied().unwrap_or([0.0; 4]);
        glyphs.entry(r).or_insert_with(|| OutlineGlyph { pieces: Vec::new(), bbox }).pieces.push((fi, loops));
    }
    glyphs.into_values().collect()
}

/// Read lettering the page draws as shapes: filled glyph outlines (text converted to outlines,
/// a Type3 glyph that fills its shape) and the strokes Type3 glyph procedures drew
/// (`glyph_orders`). Each filled glyph is thinned to its centre lines
/// ([`crate::pdf_glyphs::skeleton`]), and those and the glyph strokes go through the stroke
/// lettering OCR ([`recover_shx_ocr`]), which joins them into glyphs, words and lines in every
/// direction a plan uses. A solid blob (a square, a dot, an arrowhead fills most of its box) is
/// no glyph; a filled outline under visible real text is that text's copy. A reading inside a
/// hidden string's box takes the string (and its fills go to [`SHX_SOURCE_LAYER`]); one no
/// hidden string confirms is kept unconfirmed (its shapes stay drawn) when it is sure enough
/// ([`OUTLINE_MIN_CONFIDENCE`]) and reads as a word, for review only on a page whose lettering
/// has hidden copies.
fn recover_outlined_lettering(
    strokes: &[Stroke],
    fills: &[Fill],
    texts: &[TextOut],
    sheet: (f64, f64),
    glyph_orders: &HashSet<usize>,
    taken_strokes: &HashSet<usize>,
    taken_fills: &HashSet<usize>,
    recovered: &[RecoveredText],
    lexicon: Option<&crate::pdf_lexicon::Lexicon>,
) -> OutlineRead {
    let mut read = OutlineRead::default();
    let max_seg = ocr_max_seg(sheet);
    let cover = TextCover::new(texts);
    // the shapes to read, and where each came from (a filled glyph: the fills it is made of)
    enum From {
        Glyph(usize),
        Stroke(usize),
    }
    let mut shapes: Vec<Stroke> = Vec::new();
    let mut from: Vec<From> = Vec::new();
    let mut glyph_fills: Vec<Vec<usize>> = Vec::new();
    // each centre line's glyph (numbered as read) and its holes; whether each glyph is bars only
    let mut outline_of: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut bars: Vec<bool> = Vec::new();
    for glyph in outline_glyph_pieces(fills, taken_fills, max_seg, &cover, glyph_orders, &mut read.capped) {
        let b = glyph.bbox;
        let (w, h) = (b[2] - b[0], b[3] - b[1]);
        if w.max(h) < MIN_OUTLINE_GLYPH || w > max_seg * 2.0 || h > max_seg * 2.0 {
            continue;
        }
        let drawn_as_glyph = glyph.pieces.iter().any(|&(fi, _)| fills.get(fi).is_some_and(|f| glyph_orders.contains(&f.order)));
        if !drawn_as_glyph && cover.covers((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0) {
            continue;
        }
        let Some(f) = glyph.pieces.first().and_then(|&(fi, _)| fills.get(fi)) else { continue };
        {
            // each piece's rings, filled by its own fill's rule
            let rings: Vec<(Vec<&[(f64, f64)]>, bool)> = glyph
                .pieces
                .iter()
                .filter_map(|(fi, loops)| {
                    let pf = fills.get(*fi)?;
                    Some((loops.iter().filter_map(|&li| pf.loops.get(li).map(Vec::as_slice)).collect(), pf.even_odd))
                })
                .collect();
            let parts: Vec<(&[&[(f64, f64)]], bool)> = rings.iter().map(|(r, eo)| (r.as_slice(), *eo)).collect();
            let Some(sk) = crate::pdf_glyphs::skeleton_parts(&parts) else { continue };
            // lettering is drawn in strokes thin beside the glyph; a square, a dot, an
            // arrowhead is about as thick as it is big
            let aspect = w / h.max(1e-9);
            let solid = sk.width > 0.3 || (sk.ink > 0.8 && (0.4..=2.5).contains(&aspect));
            if sk.ink < 0.04 || solid {
                // A solid speck the size of a period is a dot when it stands on a line of
                // letters (the OCR reads it by the letters round it; alone it is dropped): it
                // goes in as a small diamond, its holes saying nothing.
                if solid && sk.ink >= 0.04 && w.max(h) <= max_seg * SPECK_SIZE && (0.4..=2.5).contains(&aspect) {
                    let (cx, cy) = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
                    let gi = glyph_fills.len();
                    glyph_fills.push(glyph.pieces.iter().map(|&(fi, _)| fi).collect());
                    bars.push(false);
                    shapes.push(Stroke {
                        pts: vec![(cx, b[1]), (b[2], cy), (cx, b[3]), (b[0], cy)],
                        closed: true,
                        pen: f.pen,
                        layer: f.layer.clone(),
                        curve_loop: false,
                        curved_loop: false,
                        order: f.order,
                    });
                    from.push(From::Glyph(gi));
                    read.shapes += 1;
                }
                continue;
            }
            // The centre lines stand half a stroke inside the outline on every side; stretched
            // to its box they space and size like the lettering the page shows (the matching
            // normalises each glyph to its box anyway).
            let Some(sb) = bbox(&sk.lines.iter().map(|l| l.0.clone()).collect::<Vec<_>>()) else { continue };
            bars.push(bar_shape(&sk.lines));
            let stretch =
                |v: f64, s0: f64, s1: f64, o0: f64, o1: f64| if s1 - s0 > 1e-9 { o0 + (v - s0) / (s1 - s0) * (o1 - o0) } else { (o0 + o1) / 2.0 };
            let gi = glyph_fills.len();
            glyph_fills.push(glyph.pieces.iter().map(|&(fi, _)| fi).collect());
            for (mut pts, closed) in sk.lines {
                if closed && pts.len() > 1 {
                    pts.pop();
                }
                for p in &mut pts {
                    *p = (stretch(p.0, sb[0], sb[2], b[0], b[2]), stretch(p.1, sb[1], sb[3], b[1], b[3]));
                }
                outline_of.insert(shapes.len(), (read.shapes, sk.holes));
                shapes.push(Stroke { pts, closed, pen: f.pen, layer: f.layer.clone(), curve_loop: false, curved_loop: false, order: f.order });
                from.push(From::Glyph(gi));
            }
            read.shapes += 1;
        }
    }
    for (si, s) in strokes.iter().enumerate() {
        if glyph_orders.contains(&s.order) && !taken_strokes.contains(&si) {
            shapes.push(Stroke {
                pts: s.pts.clone(),
                closed: s.closed,
                pen: s.pen,
                layer: s.layer.clone(),
                curve_loop: s.curve_loop,
                curved_loop: s.curved_loop,
                order: s.order,
            });
            from.push(From::Stroke(si));
            read.shapes += 1;
        }
    }
    if shapes.is_empty() {
        return read;
    }
    let (readings, _) = recover_shx_ocr(&shapes, sheet, &HashSet::new(), &outline_of, false);
    // each hidden string's box, a third of a letter round (as `settle_ocr`)
    let hidden: Vec<(&TextOut, [f64; 4])> = texts
        .iter()
        .filter(|t| t.layer.as_deref() == Some(HIDDEN_TEXT_LAYER) && !t.value.trim().is_empty())
        .map(|t| {
            let b = text_box(t);
            let m = t.height.max(0.5) / 3.0;
            (t, [b[0] - m, b[1] - m, b[2] + m, b[3] + m])
        })
        .collect();
    let mut taken: Vec<Option<usize>> = vec![None; hidden.len()];
    for mut rt in readings {
        let (mut own_fills, mut own_strokes) = (HashSet::new(), HashSet::new());
        for i in &rt.stroke_indices {
            match from.get(*i) {
                Some(From::Glyph(gi)) => {
                    own_fills.extend(glyph_fills.get(*gi).into_iter().flatten().copied());
                }
                Some(From::Stroke(si)) => {
                    own_strokes.insert(*si);
                }
                None => {}
            }
        }
        let on = hidden.iter().position(|(_, b)| rt.at.0 >= b[0] && rt.at.0 <= b[2] && rt.at.1 >= b[1] && rt.at.1 <= b[3]);
        if let Some((i, h)) = on.and_then(|i| Some((i, hidden.get(i)?.0))) {
            // read already (from the strokes under the same string)
            let near = h.height.max(0.5);
            if recovered.iter().any(|r| r.value.trim() == h.value.trim() && (r.at.0 - h.at.0).hypot(r.at.1 - h.at.1) <= near) {
                continue;
            }
            read.fills.extend(own_fills);
            match taken.get(i).copied().flatten().and_then(|k| read.texts.get_mut(k)) {
                Some(t) => t.stroke_indices.extend(own_strokes),
                None => {
                    if let Some(slot) = taken.get_mut(i) {
                        *slot = Some(read.texts.len());
                    }
                    read.texts.push(RecoveredText {
                        at: h.at,
                        height: h.height,
                        value: h.value.trim().to_string(),
                        stroke_indices: own_strokes,
                        pen: rt.pen,
                        layer: rt.layer,
                        unconfirmed: false,
                        confidence: None,
                        review: false,
                        strokes_stay: false,
                        rotation: h.rotation,
                        in_cell: false,
                        read_as: None,
                    });
                }
            }
            continue;
        }
        // The words the set prints first, the confidence floor after (Q6905): a bold view title
        // in another font reads weakly, letter by letter, and is still its words.
        if let Some(lex) = lexicon
            && hidden.is_empty()
        {
            read.lexicon += apply_lexicon(std::slice::from_mut(&mut rt), lex, OUTLINE_MIN_CONFIDENCE);
        }
        if rt.confidence.is_none_or(|c| c < OUTLINE_MIN_CONFIDENCE) {
            read.weak += 1;
            continue;
        }
        // A plan's filled pieces (wall poché, door frames, boxes, a row of grilles) read as lone
        // letters, as words of I, J, L and T, and as marks spaced like letters ("6 6 6"):
        // without a hidden string, a reading must read as a word with a word of two letters or
        // digits in it, and one glyph with a curve or a slant (every digit has one).
        let glyphs: HashSet<usize> = rt.stroke_indices.iter().filter_map(|i| outline_of.get(i).map(|o| o.0)).collect();
        let all_bars = own_strokes.is_empty() && !glyphs.is_empty() && glyphs.iter().all(|g| bars.get(*g).copied().unwrap_or(false));
        let has_word = rt.value.split_whitespace().any(|w| w.chars().filter(char::is_ascii_alphanumeric).count() >= 2);
        if !reads_as_word(&rt.value) || !has_word || all_bars {
            // (a scale note's real length whose marks didn't read, `1 O`, is kept for review: the
            // scale reader may join it to the paper length before it, Q6905)
            if lexicon.is_some() && bare_feet_length(&rt.value) && !all_bars {
                read.texts.push(RecoveredText { stroke_indices: HashSet::new(), unconfirmed: true, review: true, ..rt });
                continue;
            }
            read.plain += 1;
            continue;
        }
        // A page that gives its lettering hidden copies gives them all: a reading with none
        // is kept for review only.
        let review = !hidden.is_empty();
        read.texts.push(RecoveredText { stroke_indices: HashSet::new(), unconfirmed: true, review, ..rt });
    }
    read
}

/// A text entity recovered from SHX stroke clusters.
struct RecoveredText {
    at: (f64, f64),
    height: f64,
    value: String,
    stroke_indices: HashSet<usize>,
    pen: Pen,
    layer: Option<String>,
    /// Read by the OCR with no hidden text to confirm it (drawn in [`OCR_TEXT_STYLE`]).
    unconfirmed: bool,
    /// The OCR's confidence in the reading (0..1); `None` when the value came from real text.
    confidence: Option<f64>,
    /// An OCR reading for review only ([`OCR_REVIEW_LAYER`]).
    review: bool,
    /// An OCR reading no hidden string confirms, on a page with hidden text, standing far taller
    /// than the page's lettering: its strokes stay linework (a misread wall corner or jamb must
    /// not leave the plan).
    strokes_stay: bool,
    /// The lettering's direction in degrees, counter-clockwise (90: reading up the sheet).
    rotation: f64,
    /// Read inside a ruled table cell ([`crate::pdf_cells`]): one cell's entry, kept however
    /// short (a `1`, a `-`).
    in_cell: bool,
    /// What the OCR read, when the lexicon ([`crate::pdf_lexicon`]) matched it to the words the
    /// set prints and `value` is that match (Q6905).
    read_as: Option<String>,
}

/// Recover SHX-stroked text by matching invisible (hidden) text entities to nearby stroke
/// clusters.  Each hidden text entity that sits near a group of short strokes at the same
/// position and height is adopted: the strokes are consumed and the hidden text's value is
/// used.  Returns the recovered texts and the set of consumed stroke indices.
fn recover_shx_from_hidden(strokes: &[Stroke], texts: &[TextOut], sheet: (f64, f64)) -> Vec<RecoveredText> {
    // separate hidden from visible texts
    let hidden: Vec<&TextOut> = texts.iter().filter(|t| t.layer.as_deref() == Some(HIDDEN_TEXT_LAYER)).collect();
    if hidden.is_empty() {
        return Vec::new();
    }

    let (sw, sh) = (sheet.0 * 72.0, sheet.1 * 72.0);
    // SHX strokes are short segments (2% of sheet) around each hidden text position
    let max_seg = (sw.min(sh) * 0.025).clamp(2.0, 40.0);

    // build a spatial grid of short strokes
    let cell = max_seg * 4.0;
    struct SI {
        idx: usize,
        cx: f64,
        cy: f64,
    }
    let mut short: Vec<SI> = Vec::new();
    for (i, s) in strokes.iter().enumerate() {
        if s.pts.len() > 8 {
            continue;
        }
        let seg_len: f64 = s.pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
        if seg_len > max_seg || seg_len < 0.05 {
            continue;
        }
        if let Some(b) = bbox(std::slice::from_ref(&s.pts)) {
            short.push(SI { idx: i, cx: (b[0] + b[2]) / 2.0, cy: (b[1] + b[3]) / 2.0 });
        }
    }
    let mut sgrid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (si, s) in short.iter().enumerate() {
        let gx = (s.cx / cell).floor() as i64;
        let gy = (s.cy / cell).floor() as i64;
        sgrid.entry((gx, gy)).or_default().push(si);
    }

    let mut used: HashSet<usize> = HashSet::new();
    let mut result: Vec<RecoveredText> = Vec::new();

    for ht in &hidden {
        // a text taller than the sheet is a damaged value, not lettering to look for
        if ht.value.trim().is_empty() || damaged_text_height(ht.height, (sw, sh)) {
            continue;
        }
        let h = ht.height.max(1.0);
        // approximate the text's bounding box from its position, height and character count
        let est_w = h * 0.6 * ht.value.len().max(1) as f64;
        let (tx0, ty0) = (ht.at.0 - h * 0.2, ht.at.1 - h * 0.3);
        let (tx1, ty1) = (ht.at.0 + est_w + h * 0.2, ht.at.1 + h * 1.3);
        // find short strokes inside this box (a long string's box is bounded by the grid)
        let at_cell = |v: f64| (v / cell).floor() as i64;
        let lo = (at_cell(tx0).saturating_sub(1), at_cell(ty0).saturating_sub(1));
        let hi = (at_cell(tx1).saturating_add(1), at_cell(ty1).saturating_add(1));
        let mut matched: Vec<usize> = Vec::new();
        for members in grid_window(&sgrid, lo, hi) {
            for &si in members {
                let Some(s) = short.get(si) else { continue };
                if used.contains(&s.idx) {
                    continue;
                }
                if s.cx >= tx0 && s.cx <= tx1 && s.cy >= ty0 && s.cy <= ty1 {
                    matched.push(s.idx);
                }
            }
        }
        // need at least 1 stroke per character (SHX glyphs typically have 2-6 strokes each)
        if matched.len() < ht.value.len().max(1) {
            continue;
        }
        for &si in &matched {
            used.insert(si);
        }
        let pen = strokes.get(matched[0]).map(|s| s.pen).unwrap_or(Pen { rgb: [0, 0, 0], lw: 0, transp: 0 });
        let layer = strokes.get(matched[0]).and_then(|s| s.layer.clone());
        result.push(RecoveredText {
            at: ht.at,
            height: ht.height,
            value: ht.value.clone(),
            stroke_indices: matched.into_iter().collect(),
            pen,
            layer,
            unconfirmed: false,
            confidence: None,
            review: false,
            strokes_stay: false,
            rotation: 0.0,
            in_cell: false,
            read_as: None,
        });
    }
    result
}

/// Fallback SHX text recovery: when no hidden text is available, find visible texts whose own
/// lettering is also plotted as short strokes over them.  This is less accurate than hidden-text
/// matching but recovers more text than leaving it as linework.
///
/// The strokes a visible text adopts are those of one pen inside its box (half a letter round):
/// at least one per character, standing a letter high ([`FALLBACK_GLYPH_HEIGHT`] of the text's
/// height), running along the text from its start (half its length at least), and clear of other
/// short strokes of that pen for a letter round. Lettering stands apart; a tag inside hatch,
/// beside dimension ticks or in a door swing's pieces doesn't, and those strokes are no lettering
/// of it: they stay linework. The recovered text stands as high as the strokes it replaces (their
/// cap height), never the height of the linework round it.
fn recover_shx_fallback(strokes: &[Stroke], texts: &[TextOut], sheet: (f64, f64)) -> Vec<RecoveredText> {
    let (sw, sh) = (sheet.0 * 72.0, sheet.1 * 72.0);
    let max_seg = (sw.min(sh) * 0.02).clamp(2.0, 25.0);
    let cell = max_seg;

    // short strokes (SHX candidates), on a grid by their middle
    struct SI {
        idx: usize,
        bb: [f64; 4],
        pen: Pen,
    }
    let mut short: Vec<SI> = Vec::new();
    for (i, s) in strokes.iter().enumerate() {
        if s.closed || s.pts.len() > 6 {
            continue;
        }
        let seg_len: f64 = s.pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
        if seg_len > max_seg || seg_len < 0.1 {
            continue;
        }
        if let Some(b) = bbox(std::slice::from_ref(&s.pts)) {
            short.push(SI { idx: i, bb: b, pen: s.pen });
        }
    }
    if short.is_empty() {
        return Vec::new();
    }
    let at_cell = |v: f64| (v / cell).floor() as i64;
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (si, s) in short.iter().enumerate() {
        grid.entry((at_cell((s.bb[0] + s.bb[2]) / 2.0), at_cell((s.bb[1] + s.bb[3]) / 2.0))).or_default().push(si);
    }
    let inside = |b: &[f64; 4], r: &[f64; 4]| b[0] >= r[0] && b[2] <= r[2] && b[1] >= r[1] && b[3] <= r[3];
    let touches = |b: &[f64; 4], r: &[f64; 4]| b[0] <= r[2] && b[2] >= r[0] && b[1] <= r[3] && b[3] >= r[1];

    let mut used: HashSet<usize> = HashSet::new();
    let mut result: Vec<RecoveredText> = Vec::new();
    for t in texts {
        let th = t.height;
        let chars = t.value.chars().filter(|c| !c.is_whitespace()).count();
        // an upright text a letter high (a turned one's box isn't known here)
        if t.layer.as_deref() == Some(HIDDEN_TEXT_LAYER)
            || chars == 0
            || !th.is_finite()
            || th <= 0.0
            || th > max_seg * 12.0
            || t.rotation.abs() > 0.5
        {
            continue;
        }
        let tb = text_box(t);
        let (m, round) = (th * 0.5, th * 1.5);
        let inner = [tb[0] - m, tb[1] - m, tb[2] + m, tb[3] + m];
        let outer = [tb[0] - round, tb[1] - round, tb[2] + round, tb[3] + round];
        // a stroke's middle lies within half a stroke of the box it touches
        let (gx0, gx1) = (at_cell(outer[0] - max_seg), at_cell(outer[2] + max_seg));
        let (gy0, gy1) = (at_cell(outer[1] - max_seg), at_cell(outer[3] + max_seg));
        // (hostile coordinates: the span saturates, never overflows)
        let span = |a: i64, b: i64| b.saturating_sub(a).saturating_add(1);
        if span(gx0, gx1).saturating_mul(span(gy0, gy1)) > MAX_FALLBACK_CELLS {
            continue;
        }
        let mut near: Vec<usize> = Vec::new();
        for gx in gx0..=gx1 {
            for gy in gy0..=gy1 {
                if let Some(members) = grid.get(&(gx, gy)) {
                    near.extend(
                        members.iter().copied().filter(|&si| short.get(si).is_some_and(|s| !used.contains(&s.idx) && touches(&s.bb, &outer))),
                    );
                }
            }
        }
        // the lettering's pen: the one most strokes inside the box have
        let mut pens: Vec<(Pen, usize)> = Vec::new();
        for s in near.iter().filter_map(|&si| short.get(si)).filter(|s| inside(&s.bb, &inner)) {
            match pens.iter_mut().find(|(p, _)| *p == s.pen) {
                Some((_, n)) => *n += 1,
                None => pens.push((s.pen, 1)),
            }
        }
        let Some(&(pen, _)) = pens.iter().max_by_key(|(_, n)| *n) else { continue };
        let of_pen: Vec<&SI> = near.iter().filter_map(|&si| short.get(si)).filter(|s| s.pen == pen).collect();
        // crowded: more short strokes of that pen round the box (hatch, ticks)
        if of_pen.iter().any(|s| !inside(&s.bb, &inner)) {
            continue;
        }
        if of_pen.len() < chars {
            continue;
        }
        let Some(glyphs) = of_pen.iter().map(|s| s.bb).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]) else {
            continue;
        };
        let height = glyphs[3] - glyphs[1];
        if !FALLBACK_GLYPH_HEIGHT.contains(&(height / th)) {
            continue;
        }
        // lettering runs along its text, from where it starts: a mark inside a tag (a cross, a
        // dot) doesn't
        if (glyphs[0] - tb[0]).abs() > th || glyphs[2] - glyphs[0] < 0.5 * (tb[2] - tb[0]) {
            continue;
        }
        used.extend(of_pen.iter().map(|s| s.idx));
        result.push(RecoveredText {
            at: (glyphs[0], glyphs[1]),
            height,
            value: t.value.clone(),
            stroke_indices: of_pen.iter().map(|s| s.idx).collect(),
            pen,
            layer: t.layer.clone(),
            unconfirmed: false,
            confidence: None,
            review: false,
            strokes_stay: false,
            rotation: 0.0,
            in_cell: false,
            read_as: None,
        });
    }
    result
}

/// How high a text's plotted lettering may stand, as a share of the text's height (its
/// capital's): about one capital high; plotted a whole font size high (1.4 capitals), a little
/// more with a descender or a parenthesis.
const FALLBACK_GLYPH_HEIGHT: std::ops::RangeInclusive<f64> = 0.5..=1.6;

/// Most grid cells one text's surroundings are searched in for its plotted lettering.
const MAX_FALLBACK_CELLS: i64 = 4096;

// ---------------------------------------------------------------------------------------------
// SHX OCR: recognise stroked (SHX-style) lettering by matching individual glyph clusters
// against stroke templates.  Used when no hidden text covers the strokes.
//
// Source: CADaddy's own single-stroke font definitions (crates/fonts/src/stroke.rs), which are
// original (CC0).  Each glyph is normalised to its own box, so matching tolerates size and
// width factor; a slanted (oblique) glyph is also tried straightened.
//
// Algorithm:
//   1. Find all short open strokes that could be SHX glyph strokes.
//   2. Join strokes that touch (same pen, within a tenth of their size) into glyph clusters:
//      single-stroke lettering draws each character as connected strokes, with a gap to the
//      next character.
//   3. Match each glyph cluster against the templates by chamfer distance (upright, and with
//      its slant removed); the distance gives the match's confidence.
//   4. Assemble matched glyphs into lines by baseline and height, then into texts by spacing.
//   5. Drop lone glyphs that plain linework also makes (a single straight stroke, punctuation)
//      and emit TEXT entities for the rest.
// ---------------------------------------------------------------------------------------------

/// Normalised stroke template for one character: sampled points along the template strokes,
/// each in the [0,1]×[0,1] unit cell (bottom-left origin).
struct ShxTemplate {
    ch: char,
    /// Evenly sampled points along all strokes, normalised to [0,1]².
    samples: Vec<(f64, f64)>,
    /// Width/height aspect ratio of this character's bounding box in the source font.
    aspect: f64,
    /// Expected number of strokes.
    n_strokes: usize,
}

/// The gap (as a share of the larger stroke's size, up to twice the smaller's) under which two
/// strokes join one glyph.
const OCR_JOIN_TOLERANCE: f64 = 0.05;

/// Sample points per glyph, spread along its strokes by length (so a glyph the PDF drew as
/// one joined polyline samples like the same glyph drawn as separate strokes).
const GLYPH_SAMPLES: usize = 32;

/// The characters the OCR reads.
const OCR_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-./'\"()#&,";

/// Other common shapes of single-stroke plot lettering, in the stroke font's notation
/// (`crates/fonts/src/stroke.rs`: x digit, y letter with `c` the baseline, `i` the cap
/// line, strokes split by spaces).  Plot fonts differ from ours mostly here: an M whose
/// middle reaches the baseline, a W whose middle reaches the cap line, a 1 without a foot,
/// a plain I and a 5 with a round bowl.
const OCR_VARIANTS: [(char, &str); 5] = [('M', "0c0i2c4i4c"), ('W', "0i1c2i3c4i"), ('1', "1h2i2c"), ('I', "0i0c"), ('5', "4i1i0f1g3g4f4d3c1c0d")];

/// Build the template library from our stroke font for the characters the OCR reads, plus
/// the [`OCR_VARIANTS`].
fn shx_templates() -> Vec<ShxTemplate> {
    let font = OCR_CHARS.chars().filter_map(|ch| cadaddy_fonts::stroke::glyph(ch).map(|(_, spec)| (ch, spec)));
    let mut templates = Vec::new();
    for (ch, spec) in font.chain(OCR_VARIANTS) {
        let raw_strokes = cadaddy_fonts::stroke::strokes(spec);
        let refs: Vec<&[(f64, f64)]> = raw_strokes.iter().map(Vec::as_slice).filter(|s| !s.is_empty()).collect();
        let Some((samples, aspect)) = glyph_samples(&refs, 0.0) else { continue };
        templates.push(ShxTemplate { ch, samples, aspect, n_strokes: refs.len() });
    }
    templates
}

/// The frame a glyph is normalised to: its bounding box, except that a side much thinner than
/// the other (an I, a 1, a dash) is widened to the other's size around its centre, so pen
/// jitter across a thin stroke doesn't fill the whole unit cell.  Returns `(x0, y0, w, h)`.
fn norm_frame(b: [f64; 4]) -> (f64, f64, f64, f64) {
    let (mut x0, mut y0) = (b[0], b[1]);
    let (mut w, mut h) = (b[2] - b[0], b[3] - b[1]);
    let big = w.max(h).max(1e-6);
    if w < big * 0.15 {
        x0 = (b[0] + b[2]) / 2.0 - big / 2.0;
        w = big;
    }
    if h < big * 0.15 {
        y0 = (b[1] + b[3]) / 2.0 - big / 2.0;
        h = big;
    }
    (x0, y0, w, h)
}

/// Sample a glyph's strokes, sheared by `slant` (x -= slant·y: 0 keeps it as drawn) and
/// normalised to its frame.  Returns the samples and the box's aspect (width / height, kept
/// within 0.1..10 so thin glyphs compare).
fn glyph_samples(strokes: &[&[(f64, f64)]], slant: f64) -> Option<(Vec<(f64, f64)>, f64)> {
    let sheared: Vec<Vec<(f64, f64)>> = strokes.iter().map(|s| s.iter().map(|&(x, y)| (x - slant * y, y)).collect()).collect();
    let b = bbox(&sheared)?;
    let (x0, y0, w, h) = norm_frame(b);
    let length = |s: &[(f64, f64)]| s.windows(2).map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1)).sum::<f64>();
    let total: f64 = sheared.iter().map(|s| length(s)).sum::<f64>().max(1e-9);
    let mut samples = Vec::new();
    for s in &sheared {
        let n = ((GLYPH_SAMPLES as f64 * length(s) / total).round() as usize).max(2);
        sample_polyline_norm(s, x0, y0, w, h, n, &mut samples);
    }
    let aspect = ((b[2] - b[0]) / (b[3] - b[1]).max(1e-6)).clamp(0.1, 10.0);
    Some((samples, aspect))
}

/// Sample a polyline into `n` evenly spaced points, normalised by the given bbox.
fn sample_polyline_norm(pts: &[(f64, f64)], x0: f64, y0: f64, w: f64, h: f64, n: usize, out: &mut Vec<(f64, f64)>) {
    if pts.len() < 2 {
        if let Some(&(x, y)) = pts.first() {
            out.push(((x - x0) / w, (y - y0) / h));
        }
        return;
    }
    let total: f64 = pts.windows(2).map(|s| (s[1].0 - s[0].0).hypot(s[1].1 - s[0].1)).sum();
    if total < 1e-9 {
        if let Some(&(x, y)) = pts.first() {
            out.push(((x - x0) / w, (y - y0) / h));
        }
        return;
    }
    let n = n.max(2);
    for si in 0..n {
        let target = total * si as f64 / (n - 1) as f64;
        let mut acc = 0.0;
        let mut found = false;
        for seg in pts.windows(2) {
            let sl = (seg[1].0 - seg[0].0).hypot(seg[1].1 - seg[0].1);
            if acc + sl >= target - 1e-12 {
                let t = if sl > 1e-12 { (target - acc) / sl } else { 0.0 };
                let px = seg[0].0 + t * (seg[1].0 - seg[0].0);
                let py = seg[0].1 + t * (seg[1].1 - seg[0].1);
                out.push(((px - x0) / w, (py - y0) / h));
                found = true;
                break;
            }
            acc += sl;
        }
        if !found && let Some(&(x, y)) = pts.last() {
            out.push(((x - x0) / w, (y - y0) / h));
        }
    }
}

/// The directed chamfer distance from `a` to `b` (mean distance of `a`'s points to the nearest
/// of `b`'s), or `None` as soon as it must exceed `bound`.
fn chamfer(a: &[(f64, f64)], b: &[(f64, f64)], bound: f64) -> Option<f64> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let limit = bound * a.len() as f64;
    let mut sum = 0.0;
    for &(ax, ay) in a {
        let d2 = b.iter().map(|&(bx, by)| (ax - bx) * (ax - bx) + (ay - by) * (ay - by)).fold(f64::MAX, f64::min);
        sum += d2.sqrt();
        if sum > limit {
            return None;
        }
    }
    Some(sum / a.len() as f64)
}

/// The symmetric chamfer distance (the larger of both directions), `None` above `bound`.
fn chamfer_sym(a: &[(f64, f64)], b: &[(f64, f64)], bound: f64) -> Option<f64> {
    let ab = chamfer(a, b, bound)?;
    let ba = chamfer(b, a, bound)?;
    Some(ab.max(ba))
}

/// Max chamfer distance for a template match to be accepted.
const MATCH_THRESHOLD: f64 = 0.25;

/// A match's confidence from its chamfer distance: 1 for an exact fit, 0 at the threshold.
fn match_confidence(dist: f64) -> f64 {
    (1.0 - dist / MATCH_THRESHOLD).clamp(0.0, 1.0)
}

/// A glyph's reading: the best character, its chamfer distance, and the runner-up character
/// when it is a look-alike that fits about as well (an O for a 0, a B for an 8).
#[derive(Clone, Copy, Debug, PartialEq)]
struct GlyphRead {
    ch: char,
    dist: f64,
    alt: Option<char>,
}

/// Letter/digit look-alikes the stroke shapes can't tell apart; the word around them decides.
const LOOK_ALIKES: [(char, char); 6] = [('O', '0'), ('B', '8'), ('S', '5'), ('I', '1'), ('Z', '2'), ('G', '6')];

fn look_alike(a: char, b: char) -> bool {
    LOOK_ALIKES.iter().any(|&(l, d)| (a, b) == (l, d) || (a, b) == (d, l))
}

/// Match a candidate glyph against all templates.
/// `holes`: the glyph's holes when its shape is known (a filled outline): only the characters
/// with as many take part ([`crate::pdf_glyphs::holes_fit`]), whatever their stroke count.
fn match_glyph(
    candidate: &[(f64, f64)],
    candidate_aspect: f64,
    candidate_n_strokes: usize,
    templates: &[ShxTemplate],
    holes: Option<usize>,
) -> Option<GlyphRead> {
    if candidate.is_empty() {
        return None;
    }
    let mut fits: Vec<(char, f64)> = Vec::new();
    for tpl in templates {
        if holes.is_some_and(|h| !crate::pdf_glyphs::holes_fit(tpl.ch, h)) {
            continue;
        }
        // loose aspect ratio filter (width factors from about 0.4 to 2.5 pass)
        let ar = candidate_aspect / tpl.aspect;
        if !(0.25..=4.0).contains(&ar) {
            continue;
        }
        // loose stroke count filter: PDF output joins and splits strokes (a filled glyph's
        // centre lines split at every junction instead: its holes tell more)
        let (lo, hi) = (tpl.n_strokes / 2, tpl.n_strokes * 2 + 2);
        if holes.is_none() && (candidate_n_strokes < lo || candidate_n_strokes > hi) {
            continue;
        }
        // only fits that could still be the best or its look-alike runner-up matter
        let best = fits.iter().map(|f| f.1).fold(MATCH_THRESHOLD, f64::min);
        if let Some(dist) = chamfer_sym(candidate, &tpl.samples, (best * 1.5 + 0.02).min(MATCH_THRESHOLD)) {
            fits.push((tpl.ch, dist));
        }
    }
    // the closest fit; equal fits keep the template order (letters before digits)
    fits.sort_by(|a, b| a.1.total_cmp(&b.1));
    let &(ch, dist) = fits.first()?;
    let alt = fits.iter().skip(1).find(|&&(c, d)| look_alike(ch, c) && d <= dist * 1.2 + 0.01).map(|&(c, _)| c);
    Some(GlyphRead { ch, dist, alt })
}

/// A row slant from which the row counts as oblique lettering (about 8.5°).
const OBLIQUE_ROW: f64 = 0.15;

/// Largest slant the OCR straightens (horizontal shift per unit of height, about 31°).
const MAX_SLANT: f64 = 0.6;

/// The slant of a glyph: the length-weighted mean lean (dx per dy) of its near-vertical
/// full-height segments (within 35° of vertical).  About 0 for upright lettering (the legs of an A or a V
/// lean both ways and cancel); an oblique style leans all its verticals the same way.  One
/// glyph's lean is rough (a 7, a slanted A); the row's median is what the OCR uses.  `None`
/// for a glyph without long near-vertical segments (an O, a dash): it says nothing of the slant.
fn glyph_slant(strokes: &[&[(f64, f64)]]) -> Option<f64> {
    // only the strokes about the glyph's full height (a stem, a side): a curve's short corner
    // segments lean anyhow, and so does an R's or a K's leg
    let (lo, hi) = strokes.iter().flat_map(|s| s.iter()).fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(p.1), hi.max(p.1)));
    let min_dy = (hi - lo) * 0.7;
    let (mut sum, mut weight) = (0.0, 0.0);
    for s in strokes {
        for w in s.windows(2) {
            let (mut dx, mut dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            if dy < 0.0 {
                dx = -dx;
                dy = -dy;
            }
            let len = dx.hypot(dy);
            if len < 1e-9 || dy < min_dy || dx.abs() > dy * 0.7 {
                continue;
            }
            sum += dx / dy * len;
            weight += len;
        }
    }
    (weight >= 1e-9).then(|| (sum / weight).clamp(-MAX_SLANT, MAX_SLANT))
}

/// Best match for a glyph's strokes, given the slant of its row (straightened at it and a
/// tenth either side, as the estimate is rough).  On a row that leans clearly (oblique
/// lettering) the straightened reading wins unless the upright one fits clearly better (by a
/// fifth); on one that barely leans it is the other way round, so an upright 7 or / stays
/// itself.
fn read_glyph(strokes: &[&[(f64, f64)]], slant: f64, templates: &[ShxTemplate], holes: Option<usize>) -> Option<GlyphRead> {
    let n = strokes.len();
    let upright = glyph_samples(strokes, 0.0).and_then(|(s, a)| match_glyph(&s, a, n, templates, holes));
    if slant.abs() < 0.05 {
        return upright;
    }
    let straightened = [slant - 0.1, slant, slant + 0.1]
        .into_iter()
        .filter(|s| s.abs() >= 0.05 && s.abs() <= MAX_SLANT)
        .filter_map(|s| glyph_samples(strokes, s).and_then(|(smp, a)| match_glyph(&smp, a, n, templates, holes)))
        .min_by(|a, b| a.dist.total_cmp(&b.dist));
    match (upright, straightened) {
        (Some(u), Some(s)) if slant.abs() >= OBLIQUE_ROW => Some(if u.dist < s.dist * 0.8 { u } else { s }),
        (Some(u), Some(s)) if s.dist < u.dist * 0.8 => Some(s),
        (None, s) => s,
        (u, _) => u,
    }
}

/// Distance between two polylines (0 when they cross or touch).
fn polyline_gap(a: &[(f64, f64)], b: &[(f64, f64)]) -> f64 {
    let seg = |s: &[(f64, f64)]| -> Vec<((f64, f64), (f64, f64))> {
        if s.len() == 1 { s.first().map(|&p| vec![(p, p)]).unwrap_or_default() } else { s.windows(2).map(|w| (w[0], w[1])).collect() }
    };
    let mut best = f64::MAX;
    for (p0, p1) in seg(a) {
        for (q0, q1) in seg(b) {
            best = best.min(segment_gap(p0, p1, q0, q1));
            if best <= 0.0 {
                return 0.0;
            }
        }
    }
    best
}

fn point_segment_gap(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-18 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

fn segment_gap(p0: (f64, f64), p1: (f64, f64), q0: (f64, f64), q1: (f64, f64)) -> f64 {
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let (d1, d2) = (cross(q0, q1, p0), cross(q0, q1, p1));
    let (d3, d4) = (cross(p0, p1, q0), cross(p0, p1, q1));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return 0.0;
    }
    point_segment_gap(p0, q0, q1).min(point_segment_gap(p1, q0, q1)).min(point_segment_gap(q0, p0, p1)).min(point_segment_gap(q1, p0, p1))
}

/// What the OCR pass found on a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OcrReport {
    /// Glyph-sized stroke clusters the OCR tried to read.
    pub clusters: usize,
    /// Clusters that matched a character above the threshold.
    pub glyphs: usize,
    /// Lone matches dropped as linework noise (a single straight stroke, punctuation alone).
    pub noise_dropped: usize,
    /// Texts read in lettering that runs up or down the sheet.
    pub turned: usize,
    /// Entries read in ruled table cells, and how many of them read under
    /// [`OCR_CELL_LOW_CONFIDENCE`].
    pub cells: usize,
    pub cells_low: usize,
    /// Characters of the page's lettering: printed as text (the page's visible text), and drawn
    /// as strokes and read back (from hidden text or by the OCR), of them read by the OCR alone.
    pub text_chars: usize,
    pub stroke_chars: usize,
    pub unconfirmed_chars: usize,
    /// The texts it recovered, with their confidence.
    pub words: Vec<OcrWord>,
    /// Readings matched to the words the set prints ([`crate::pdf_lexicon`], Q6905): each such
    /// word keeps what the OCR read in [`OcrWord::read_as`].
    pub lexicon: usize,
}

impl OcrReport {
    /// The share of the page's lettering drawn as strokes (0 when it has none).
    pub fn stroke_share(&self) -> f64 {
        let all = self.text_chars + self.stroke_chars;
        if all == 0 { 0.0 } else { self.stroke_chars as f64 / all as f64 }
    }

    /// The mean confidence of the recovered texts (0 when there are none).
    pub fn mean_confidence(&self) -> f64 {
        if self.words.is_empty() { 0.0 } else { self.words.iter().map(|w| w.confidence).sum::<f64>() / self.words.len() as f64 }
    }
}

/// One text the OCR recovered.
#[derive(Clone, Debug, PartialEq)]
pub struct OcrWord {
    pub value: String,
    /// Insertion point in drawing units.
    pub at: (f64, f64),
    /// Its weakest character's confidence, 0..1 (1: an exact template fit; 0: at the threshold).
    pub confidence: f64,
    /// What the OCR read, when the lexicon matched it to a word the set prints (Q6905).
    pub read_as: Option<String>,
}

/// A matched glyph.
#[derive(Clone)]
struct MatchedGlyph {
    ch: char,
    /// A look-alike the shapes fit as well (see [`LOOK_ALIKES`]).
    alt: Option<char>,
    /// Its box, the x extent upright (an oblique row's slant taken out).
    bb: [f64; 4],
    indices: Vec<usize>,
    pen: Pen,
    confidence: f64,
    /// One straight stroke (an I, a 1, a dash or a slash): plain linework looks the same.
    straight: bool,
    /// A single closed loop (an O, a D): alone it is as likely a small circle or box.  Also a
    /// glyph with a curve-drawn loop in it (`Stroke::curved_loop`): alone it is a symbol (a
    /// circle with a bar through it reads as a 6).
    ring: bool,
    /// The slant of its row.
    slant: f64,
}

/// Characters that don't set a line's height or baseline: dashes, dots, commas and quotes sit
/// inside the letter band, and parentheses, slashes and number signs often reach past it.
fn small_glyph(ch: char) -> bool {
    matches!(ch, '-' | '.' | ',' | '\'' | '"') || tall_glyph(ch)
}

/// Characters plot fonts often draw taller than a capital (see [`small_glyph`]).
fn tall_glyph(ch: char) -> bool {
    matches!(ch, '(' | ')' | '/' | '#')
}

/// Drop the dots and ticks that end a run when two of them stand one above the other: the
/// letters of a line of lettering running up the sheet beside it, read upright as specks
/// ("XA12.1'..". beside a turned issue note). Punctuation that ends a line runs along
/// it (a period then a quote, an ellipsis); stacked specks are no part of it.
fn drop_stacked_specks(run: &mut Vec<&MatchedGlyph>) {
    let speck = |g: &MatchedGlyph| matches!(g.ch, '.' | ',' | '\'' | '"');
    let start = run.iter().rposition(|g| !speck(g)).map_or(0, |i| i + 1);
    let Some(tail) = run.get(start..) else { return };
    let stacked = tail.iter().enumerate().any(|(i, a)| {
        tail.iter().skip(i + 1).any(|b| {
            let over = a.bb[2].min(b.bb[2]) - a.bb[0].max(b.bb[0]);
            let narrow = (a.bb[2] - a.bb[0]).min(b.bb[2] - b.bb[0]);
            over > narrow * 0.5 && (a.bb[1] - b.bb[1]).abs() > (a.bb[3] - a.bb[1]).max(b.bb[3] - b.bb[1])
        })
    });
    if start > 0 && tail.len() >= 2 && stacked {
        run.truncate(start);
    }
}

/// The character of a mark [`join_stacked_marks`] joined into the one over it: no character.
const STACKED: char = '\u{0}';

/// Marks drawn one over the other are one character: two dashes an equals sign
/// (`LEVEL 2 = EL 14'-0"`), two specks a colon (`SCALE:`). The lower mark keeps the character,
/// the upper one becomes [`STACKED`] (its strokes stay the text's).
fn join_stacked_marks(word: &mut [(&MatchedGlyph, char)]) {
    let speck = |c: char| matches!(c, '.' | ',' | '\'');
    for i in 1..word.len() {
        let (Some(&(a, ca)), Some(&(b, cb))) = (word.get(i - 1), word.get(i)) else { continue };
        // one over the other: a gap between them, their middles in line (a dot is a tick as
        // wide as nothing: in line within a quarter of the pair's height)
        let apart = a.bb[1].max(b.bb[1]) - a.bb[3].min(b.bb[3]);
        let span = a.bb[3].max(b.bb[3]) - a.bb[1].min(b.bb[1]);
        let wide = (a.bb[2] - a.bb[0]).max(b.bb[2] - b.bb[0]);
        let dx = ((a.bb[0] + a.bb[2]) - (b.bb[0] + b.bb[2])).abs() / 2.0;
        if apart <= 0.0 || dx > (0.25 * span).max(0.25 * wide) {
            continue;
        }
        let joined = match (ca, cb) {
            ('-', '-') => '=',
            (x, y) if speck(x) && speck(y) => ':',
            _ => continue,
        };
        if let Some(first) = word.get_mut(i - 1) {
            first.1 = joined;
        }
        if let Some(second) = word.get_mut(i) {
            second.1 = STACKED;
        }
    }
}

/// Settle the look-alikes of a word (O/0, B/8, I/1, ...): each takes the kind (letter or
/// digit) most of the sure characters of its part of the word are (the parts split at
/// punctuation: "LP" and "1A" in "LP-1A"); a part that doesn't say takes its nearest
/// neighbour part's kind (the 6 in "2,4,6"), else the whole word's.  A word of look-alikes
/// only is a number if any of them reads as a digit first (a 5 and a ring: "50").
fn settle_look_alikes(word: &mut [(&MatchedGlyph, char)]) {
    // the kind most sure characters of `part` are: Some(true) for digits
    let kind = |part: &[(&MatchedGlyph, char)]| -> Option<bool> {
        let (letters, digits) = part
            .iter()
            .filter(|(g, _)| g.alt.is_none())
            .fold((0, 0), |(l, d), (_, c)| (l + usize::from(c.is_ascii_alphabetic()), d + usize::from(c.is_ascii_digit())));
        (letters != digits).then_some(digits > letters)
    };
    let all_alike = word.iter().all(|(g, c)| g.alt.is_some() || !c.is_ascii_alphanumeric());
    let whole = kind(word).or_else(|| (all_alike && word.iter().any(|(_, c)| c.is_ascii_digit())).then_some(true));
    // the parts: runs of letters and digits
    let mut parts: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (i, (_, c)) in word.iter().enumerate() {
        match (c.is_ascii_alphanumeric(), start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                parts.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        parts.push((s, word.len()));
    }
    let kinds: Vec<Option<bool>> = parts.iter().map(|&(a, b)| word.get(a..b).and_then(kind)).collect();
    for (pi, &(a, b)) in parts.iter().enumerate() {
        let near = || {
            let before = kinds.get(..pi).and_then(|k| k.iter().rev().flatten().next().copied());
            before.or_else(|| kinds.get(pi + 1..).and_then(|k| k.iter().flatten().next().copied()))
        };
        if let Some(want_digit) = kinds.get(pi).copied().flatten().or_else(near).or(whole) {
            for (g, ch) in word.get_mut(a..b).into_iter().flatten() {
                if let Some(alt) = g.alt
                    && alt.is_ascii_digit() == want_digit
                {
                    *ch = alt;
                }
            }
        }
        if let Some(part) = word.get_mut(a..b) {
            digit_tail(part);
            number_lead(part);
        }
    }
}

/// A part that starts with a sure digit is a number with its unit after it (`40W`, `2000A`,
/// `60A`): the rings that follow its digits, up to its first sure letter, are zeros. (Only the
/// ring: a number's ordinal or unit can start with an S or an I, `1ST`.)
fn number_lead(part: &mut [(&MatchedGlyph, char)]) {
    if !part.first().is_some_and(|(g, c)| g.alt.is_none() && c.is_ascii_digit()) {
        return;
    }
    for (g, ch) in part.iter_mut().skip(1) {
        if ch.is_ascii_digit() {
            continue;
        }
        if *ch == 'O' && g.alt == Some('0') {
            *ch = '0';
            continue;
        }
        break;
    }
}

/// A part's look-alikes after its last sure letter are digits when there are two or more and
/// one of them reads as a digit other than 0 first: the number of a sheet or a tag ("XA101",
/// "E2O1"), whose letters would otherwise turn its 0 into an O. A word's own O, I, S stay
/// letters (a ring reads as 0 or O alike, so a 0 alone says nothing; "TOO" stays a word).
fn digit_tail(part: &mut [(&MatchedGlyph, char)]) {
    let Some(last) = part.iter().rposition(|(g, _)| g.alt.is_none() && g.ch.is_ascii_alphabetic()) else { return };
    let Some(tail) = part.get_mut(last + 1..) else { return };
    let numeral = tail.len() >= 2
        && tail.iter().all(|(g, _)| g.alt.is_some() || g.ch.is_ascii_digit())
        && tail.iter().any(|(g, _)| g.ch.is_ascii_digit() && g.ch != '0');
    if !numeral {
        return;
    }
    for (g, ch) in tail.iter_mut() {
        *ch = if g.ch.is_ascii_digit() { g.ch } else { g.alt.filter(char::is_ascii_digit).unwrap_or(*ch) };
    }
}

/// Recover SHX-stroked text by OCR: cluster short strokes into individual glyph-sized groups,
/// match each against stroke templates, and assemble matched glyphs into TEXT entities.
/// Strokes in `excluded` (already read or part of a symbol) are left alone.
/// Read stroked lettering in the three directions a plan uses: across the sheet, and up or down
/// along a vertical wall.  The upright reading goes first; its words (two or more letters or
/// digits) stand.  Each turned direction then reads a turned copy of the strokes those words
/// left, mapped back.  A turned word read upright falls apart into stray single glyphs, so a
/// turned reading (of two or more letters or digits: a lone turned glyph is as often a tick)
/// replaces the stray glyphs it shares strokes with.  Where the two turns read the same
/// strokes (a word read upside down too), the reading with more letters wins, then the surer.
///
/// `shapes`: for strokes that are a filled glyph's centre lines, (which glyph, its holes) — the
/// holes narrow the characters it can be. `cells`: read the lettering in the page's ruled table
/// cells cell by cell ([`crate::pdf_cells`]); a cell's entry stands like a word, however short.
fn recover_shx_ocr(
    strokes: &[Stroke],
    sheet: (f64, f64),
    excluded: &HashSet<usize>,
    shapes: &HashMap<usize, (usize, usize)>,
    cells: bool,
) -> (Vec<RecoveredText>, OcrReport) {
    let (upright, mut report) = recover_shx_ocr_upright(strokes, sheet, excluded, shapes, cells);
    let alnum = |rt: &RecoveredText| rt.value.chars().filter(char::is_ascii_alphanumeric).count();
    let (mut result, stray): (Vec<RecoveredText>, Vec<RecoveredText>) = upright.into_iter().partition(|rt| alnum(rt) >= 2 || rt.in_cell);
    let mut taken: HashSet<usize> = excluded.clone();
    for rt in &result {
        taken.extend(&rt.stroke_indices);
    }
    let mut turned_readings: Vec<RecoveredText> = Vec::new();
    // (the turn that lays the lettering flat, the turn back, the lettering's direction)
    let turns: [(fn((f64, f64)) -> (f64, f64), fn((f64, f64)) -> (f64, f64), f64); 2] =
        [(|(x, y)| (y, -x), |(u, v)| (-v, u), 90.0), (|(x, y)| (-y, x), |(u, v)| (v, -u), 270.0)];
    for (flat, back, rotation) in turns {
        let turned: Vec<Stroke> = strokes
            .iter()
            .map(|s| Stroke {
                pts: s.pts.iter().map(|&p| flat(p)).collect(),
                closed: s.closed,
                pen: s.pen,
                layer: s.layer.clone(),
                curve_loop: s.curve_loop,
                curved_loop: s.curved_loop,
                order: s.order,
            })
            .collect();
        let (texts, _) = recover_shx_ocr_upright(&turned, (sheet.1, sheet.0), &taken, shapes, false);
        for mut rt in texts.into_iter().filter(|rt| alnum(rt) >= 2) {
            rt.at = back(rt.at);
            rt.rotation = rotation;
            turned_readings.push(rt);
        }
    }
    // most letters first, then the surer reading (a word read upside down fits its letters worse)
    turned_readings.sort_by(|a, b| alnum(b).cmp(&alnum(a)).then(b.confidence.unwrap_or(0.0).total_cmp(&a.confidence.unwrap_or(0.0))));
    for rt in turned_readings {
        if rt.stroke_indices.iter().any(|s| taken.contains(s)) {
            continue;
        }
        taken.extend(&rt.stroke_indices);
        report.turned += 1;
        result.push(rt);
    }
    result.extend(stray.into_iter().filter(|rt| !rt.stroke_indices.iter().any(|s| taken.contains(s))));
    (result, report)
}

/// Read the lettering that runs across the sheet (left to right, upright or slanted); with
/// `cells`, the lettering in ruled table cells cell by cell.
fn recover_shx_ocr_upright(
    strokes: &[Stroke],
    sheet: (f64, f64),
    excluded: &HashSet<usize>,
    shapes: &HashMap<usize, (usize, usize)>,
    cells: bool,
) -> (Vec<RecoveredText>, OcrReport) {
    let mut report = OcrReport::default();
    let templates = shx_templates();
    if templates.is_empty() {
        return (Vec::new(), report);
    }

    let max_seg = ocr_max_seg(sheet);
    // The page's table rules: never letters themselves (a column drawn a piece per row reads
    // like an `I`), and the cells they close are read entry by entry.
    let rules =
        if cells { crate::pdf_cells::Cells::of(strokes.iter().map(|s| (s.pts.as_slice(), s.closed))) } else { crate::pdf_cells::Cells::default() };

    // ---- phase 1: find candidate SHX strokes ----
    struct Cand {
        idx: usize,
        bb: [f64; 4],
        pen: Pen,
    }
    let mut cands: Vec<Cand> = Vec::new();
    for (i, s) in strokes.iter().enumerate() {
        if excluded.contains(&i) || rules.rule_strokes.contains(&i) {
            continue;
        }
        if let Some(b) = ocr_candidate(s, max_seg) {
            cands.push(Cand { idx: i, bb: b, pen: s.pen });
        }
    }
    if cands.is_empty() {
        return (Vec::new(), report);
    }

    // ---- phase 2: join touching strokes into glyphs ----
    // Two strokes of the same pen belong to one glyph when they touch: their gap is under a
    // twentieth of the larger one's size (at least 0.3 pt, for rounded coordinates).  Plot
    // fonts set their letters close (two letters' feet can be a tenth of the height apart), so
    // the tolerance stays well under that.  The larger size counts up to twice the smaller: a
    // box drawn round a tag (one big loop) must not reach the lettering inside it.
    let cell = max_seg;
    let mut grid: HashMap<(i64, i64, Pen), Vec<usize>> = HashMap::new();
    for (ci, c) in cands.iter().enumerate() {
        let gx = (((c.bb[0] + c.bb[2]) / 2.0) / cell).floor() as i64;
        let gy = (((c.bb[1] + c.bb[3]) / 2.0) / cell).floor() as i64;
        grid.entry((gx, gy, c.pen)).or_default().push(ci);
    }
    let size = |b: &[f64; 4]| (b[2] - b[0]).max(b[3] - b[1]);
    let mut visited = vec![false; cands.len()];
    // each glyph: its strokes (indices into `strokes`), box and pen
    let mut glyphs: Vec<(Vec<usize>, [f64; 4], Pen)> = Vec::new();
    for (ci, first) in cands.iter().enumerate() {
        match visited.get_mut(ci) {
            Some(v) if !*v => *v = true,
            _ => continue,
        }
        let mut members = vec![first.idx];
        let mut queue = vec![ci];
        let mut gbb = first.bb;
        while let Some(cur) = queue.pop() {
            let Some(cc) = cands.get(cur) else { continue };
            let gx = (((cc.bb[0] + cc.bb[2]) / 2.0) / cell).floor() as i64;
            let gy = (((cc.bb[1] + cc.bb[3]) / 2.0) / cell).floor() as i64;
            for dx in -1_i64..=1 {
                for dy in -1_i64..=1 {
                    let Some(ns) = grid.get(&(gx + dx, gy + dy, cc.pen)) else { continue };
                    for &ni in ns {
                        if visited.get(ni).is_none_or(|&v| v) || members.len() > 16 {
                            continue;
                        }
                        let Some(n) = cands.get(ni) else { continue };
                        let (small, large) = (size(&cc.bb).min(size(&n.bb)), size(&cc.bb).max(size(&n.bb)));
                        let tol = (large.min(small * 2.0) * OCR_JOIN_TOLERANCE).max(0.3);
                        if n.bb[0] > cc.bb[2] + tol || n.bb[2] < cc.bb[0] - tol || n.bb[1] > cc.bb[3] + tol || n.bb[3] < cc.bb[1] - tol {
                            continue;
                        }
                        let (Some(a), Some(b)) = (strokes.get(cc.idx), strokes.get(n.idx)) else { continue };
                        // the pieces of one filled glyph (a 0 with a dot in it) are one glyph
                        let one_outline = shapes.get(&cc.idx).zip(shapes.get(&n.idx)).is_some_and(|(x, y)| x.0 == y.0);
                        if one_outline || polyline_gap(&a.pts, &b.pts) <= tol {
                            if let Some(v) = visited.get_mut(ni) {
                                *v = true;
                            }
                            members.push(n.idx);
                            queue.push(ni);
                            gbb = [gbb[0].min(n.bb[0]), gbb[1].min(n.bb[1]), gbb[2].max(n.bb[2]), gbb[3].max(n.bb[3])];
                        }
                    }
                }
            }
        }
        let (w, h) = (gbb[2] - gbb[0], gbb[3] - gbb[1]);
        // glyph-sized: not a speck, not taller than lettering gets, a handful of strokes
        if w.max(h) > 0.25 && h < max_seg * 4.0 && w < max_seg * 4.0 && members.len() <= 12 {
            glyphs.push((members, gbb, first.pen));
        }
    }
    report.clusters = glyphs.len();

    // ---- phase 3: match each glyph cluster against templates ----
    // a loop is sampled all the way round (the importer drops its repeated closing point)
    let loops: HashMap<usize, Vec<(f64, f64)>> = glyphs
        .iter()
        .flat_map(|(members, _, _)| members.iter())
        .filter_map(|&i| strokes.get(i).filter(|s| s.closed).map(|s| (i, s.pts.iter().chain(s.pts.first()).copied().collect())))
        .collect();
    let glyph_pts: Vec<Vec<&[(f64, f64)]>> = glyphs
        .iter()
        .map(|(members, _, _)| {
            members.iter().filter_map(|&i| loops.get(&i).map(Vec::as_slice).or_else(|| strokes.get(i).map(|s| s.pts.as_slice()))).collect()
        })
        .collect();
    // the slant of each glyph's row: the median lean of the glyphs of its height beside it
    let leans: Vec<Option<f64>> = glyph_pts.iter().map(|p| glyph_slant(p)).collect();
    let mut by_cell: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (gi, (_, bb, _)) in glyphs.iter().enumerate() {
        by_cell.entry((((bb[0] + bb[2]) / 2.0 / cell).floor() as i64, ((bb[1] + bb[3]) / 2.0 / cell).floor() as i64)).or_default().push(gi);
    }
    // a glyph of one straight stroke (an I, a 1, a slash): whether it leans with its row or by
    // design is what the row's slant is wanted for, so it can't say that slant itself
    let lone_stroke: Vec<bool> = glyph_pts.iter().map(|p| p.len() == 1 && p.first().is_some_and(|s| s.len() <= 2)).collect();
    let row_slant = |gi: usize| -> f64 {
        let Some((_, bb, pen)) = glyphs.get(gi) else { return 0.0 };
        let (cx, cy, h) = ((bb[0] + bb[2]) / 2.0, (bb[1] + bb[3]) / 2.0, (bb[3] - bb[1]).max(0.5));
        let reach = ((h * 4.0 / cell).ceil() as i64).clamp(1, 4);
        let (gx, gy) = ((cx / cell).floor() as i64, (cy / cell).floor() as i64);
        // (height, lean, lone stroke, itself) of the glyphs beside it and its own
        let mut near: Vec<(f64, Option<f64>, bool, bool)> = Vec::new();
        for dx in -reach..=reach {
            for dy in -1..=1 {
                for &gj in by_cell.get(&(gx + dx, gy + dy)).map(Vec::as_slice).unwrap_or_default() {
                    let Some((_, b2, p2)) = glyphs.get(gj) else { continue };
                    let h2 = b2[3] - b2[1];
                    if p2 == pen
                        && ((b2[1] + b2[3]) / 2.0 - cy).abs() <= h * 0.5
                        && ((b2[0] + b2[2]) / 2.0 - cx).abs() <= h * 4.0
                        && (0.6..=1.6).contains(&(h2 / h))
                    {
                        near.push((h2, leans.get(gj).copied().flatten(), lone_stroke.get(gj).copied().unwrap_or(false), gj == gi));
                    }
                }
            }
        }
        // only the glyphs of the row's letter height vote: a slash or a number sign drawn
        // taller than the letters leans by design
        let mut heights: Vec<f64> = near.iter().map(|n| n.0).collect();
        heights.sort_by(f64::total_cmp);
        let Some(&hm) = heights.get(heights.len() / 2) else { return 0.0 };
        let voters: Vec<&(f64, Option<f64>, bool, bool)> = near.iter().filter(|n| (hm * 0.85..=hm * 1.15).contains(&n.0)).collect();
        // the glyphs with a stem (an L, a 4, a serifed I) say the slant; their median
        let mut votes: Vec<f64> = voters.iter().filter(|n| !n.2).filter_map(|n| n.1).collect();
        votes.sort_by(f64::total_cmp);
        if let Some(&k) = votes.get(votes.len() / 2) {
            return k;
        }
        // else the lone strokes: only beside another one (alone its lean is its own: in `3/32"`
        // the slash is the only straight stroke, and would read as an oblique I), and of two
        // middle votes the more upright (in `1/8"` drawn with a lone-stroke 1, the slash leans
        // by design)
        if !voters.iter().any(|n| n.2 && !n.3 && n.1.is_some()) {
            return 0.0;
        }
        let mut votes: Vec<f64> = voters.iter().filter(|n| n.2).filter_map(|n| n.1).collect();
        votes.sort_by(f64::total_cmp);
        let n = votes.len();
        let upper = votes.get(n / 2).copied();
        let lower = if n.is_multiple_of(2) { (n / 2).checked_sub(1).and_then(|i| votes.get(i)).copied() } else { None };
        match (lower, upper) {
            (Some(a), Some(b)) if a.abs() < b.abs() => a,
            (_, b) => b.unwrap_or(0.0),
        }
    };
    // the letter height of each glyph's row: the median height of the taller glyphs beside it
    // whose letter band holds its centre (none for a glyph standing alone)
    let row_height = |gi: usize| -> Option<f64> {
        let (_, bb, pen) = glyphs.get(gi)?;
        let (cx, cy, h) = ((bb[0] + bb[2]) / 2.0, (bb[1] + bb[3]) / 2.0, bb[3] - bb[1]);
        let (gx, gy) = ((cx / cell).floor() as i64, (cy / cell).floor() as i64);
        let mut near: Vec<f64> = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                for &gj in by_cell.get(&(gx + dx, gy + dy)).map(Vec::as_slice).unwrap_or_default() {
                    let Some((_, b2, p2)) = glyphs.get(gj) else { continue };
                    let h2 = b2[3] - b2[1];
                    // (a lone straight stroke beside it may be a leader or a wall end, not a letter)
                    let line = glyph_pts.get(gj).is_some_and(|p| p.len() == 1 && p.first().is_some_and(|s| s.len() <= 2));
                    if gj != gi
                        && !line
                        && p2 == pen
                        && h2 >= h * 0.6
                        && h2 > 0.5
                        && cy >= b2[1] - h2 * 0.25
                        && cy <= b2[3] + h2 * 0.25
                        && ((b2[0] + b2[2]) / 2.0 - cx).abs() <= h2 * 3.0
                    {
                        near.push(h2);
                    }
                }
            }
        }
        near.sort_by(f64::total_cmp);
        near.get(near.len() / 2).copied()
    };
    // each glyph's row slant and its reading against the templates, on all cores (the reading
    // is most of the OCR's time on a dense sheet)
    let reads = crate::par_map(&glyph_pts.iter().enumerate().collect::<Vec<_>>(), |&(gi, pts)| {
        let slant = row_slant(gi);
        // a filled glyph's holes: the sum over the outlines its strokes came from
        let mut outlines: HashMap<usize, usize> = HashMap::new();
        for m in glyphs.get(gi).map(|g| g.0.as_slice()).unwrap_or_default() {
            if let Some(&(shape, h)) = shapes.get(m) {
                outlines.insert(shape, h);
            }
        }
        let holes = (!outlines.is_empty()).then(|| outlines.values().sum());
        (slant, read_glyph(pts, slant, &templates, holes))
    });
    let mut matched: Vec<MatchedGlyph> = Vec::new();
    for (gi, (((members, bb, pen), pts), (slant, read))) in glyphs.iter().zip(&glyph_pts).zip(reads).enumerate() {
        if let Some(GlyphRead { mut ch, dist, mut alt }) = read {
            let mut by_size = false;
            let straight = pts.len() == 1 && pts.first().is_some_and(|p| p.len() <= 2);
            let ring = (members.len() == 1 && members.first().and_then(|&i| strokes.get(i)).is_some_and(|s| s.closed))
                || members.iter().any(|&i| strokes.get(i).is_some_and(|s| s.curved_loop));
            // a lone upright stroke is an I (or a 1) at full letter height and a dot or an
            // apostrophe below it; a speck a fraction of the letters' height is a dot whatever
            // its shape (plot fonts draw a period as a tiny ring or diamond)
            let (w, h) = (bb[2] - bb[0], bb[3] - bb[1]);
            // upright, or leaning with its row (an oblique I reads as a slash)
            let lean = pts.first().and_then(|p| Some((p.first()?, p.last()?))).map_or(f64::MAX, |(a, b)| {
                let dy = b.1 - a.1;
                if dy.abs() < 1e-9 { f64::MAX } else { (b.0 - a.0) / dy }
            });
            let along_row = straight && (lean - slant).abs() <= 0.1;
            let row = row_height(gi);
            if row.is_none() && straight && lean.abs() <= 0.1 && matches!(ch, '.' | '\'' | '/' | 'I') {
                // alone, an upright stroke is a 1 (a circuit number) if it is anything (a mark's
                // letter height and clear space decide, see `keep_lone_marks`); a lone stroke's
                // "row" slant is its own lean, so a leader would pass as an oblique 1
                (ch, alt) = ('1', Some('I'));
            }
            if let Some(row_h) = row {
                if along_row && matches!(ch, '.' | '\'' | 'I' | '1' | '/') {
                    (ch, alt) = if h >= row_h * 0.75 { ('I', Some('1')) } else { ('.', None) };
                } else if w.max(h) <= row_h * 0.3 && ch != '-' {
                    // a speck with a tail (taller than wide, not one straight tick) is a comma
                    (ch, alt) = (if !straight && h > w * 1.8 { ',' } else { '.' }, None);
                    // read by its size, not its shape: how well its shape fits a letter says
                    // nothing of the line
                    by_size = true;
                }
            }
            // spacing is measured upright: x with the row's slant taken out about the glyph's
            // bottom (where an oblique letter stands)
            let mut bb = *bb;
            if slant.abs() >= 0.05 {
                let xs = pts.iter().flat_map(|p| p.iter()).map(|&(x, y)| x - slant * (y - bb[1]));
                let (x0, x1) = xs.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
                if x0 <= x1 {
                    bb[0] = x0;
                    bb[2] = x1;
                }
            }
            matched.push(MatchedGlyph {
                ch,
                alt,
                bb,
                indices: members.clone(),
                pen: *pen,
                confidence: if by_size { 1.0 } else { match_confidence(dist) },
                straight,
                ring,
                slant,
            });
        }
    }
    report.glyphs = matched.len();
    if matched.is_empty() {
        return (Vec::new(), report);
    }

    // ---- phase 4: lines by baseline and height, then texts by spacing ----
    // the page's letter height: its letters' median (a lone dash's line has none)
    let letter_h = {
        let mut hs: Vec<f64> = matched.iter().filter(|g| !small_glyph(g.ch)).map(|g| g.bb[3] - g.bb[1]).filter(|h| h.is_finite()).collect();
        hs.sort_by(f64::total_cmp);
        hs.get(hs.len() / 2).copied().unwrap_or(0.0)
    };
    let lines = ocr_lines(&mut matched);
    // Each glyph's ruled table cell, by the height of its line (a dash alone on its line by the
    // page's letter height). A grid of lines is a table when its cells hold words, more of them
    // than cells holding straight strokes only: plan linework ruled like one (a roof's trusses,
    // a dashed line across them, a label between) holds dashes and ticks mostly.
    let cell_h =
        |line: &TextLine| if line.members.iter().filter_map(|&m| matched.get(m)).all(|g| small_glyph(g.ch)) { letter_h } else { line.height };
    // per cell: its table, its letters and digits, its glyphs, whether they are all straight
    let mut in_cells: HashMap<[i64; 4], ((i64, i64), usize, usize, bool)> = HashMap::new();
    for line in &lines {
        let h = cell_h(line);
        for g in line.members.iter().filter_map(|&m| matched.get(m)) {
            if let Some((c, table)) = rules.cell_of(g.bb, h) {
                let e = in_cells.entry(c.map(|v| (v * 8.0).round() as i64)).or_insert((table, 0, 0, true));
                e.1 += usize::from(g.ch.is_ascii_alphanumeric());
                e.2 += 1;
                e.3 &= g.straight;
            }
        }
    }
    // per table: (cells holding words, cells holding straight strokes only)
    let mut table_cells: HashMap<(i64, i64), (usize, usize)> = HashMap::new();
    for (table, letters, glyphs, straight) in in_cells.values() {
        let e = table_cells.entry(*table).or_default();
        // (two dashes of two dashed lines side by side are no word)
        e.0 += usize::from(*letters >= 2 && !*straight);
        e.1 += usize::from(*glyphs >= 1 && *straight);
    }
    let worded: HashMap<(i64, i64), usize> =
        table_cells.into_iter().filter(|(_, (words, sticks))| words >= sticks).map(|(t, (words, _))| (t, words)).collect();

    let mut result: Vec<RecoveredText> = Vec::new();
    let mut marks: Vec<RecoveredText> = Vec::new();
    // the texts read in each table cell so far: (cell, index in `result`)
    let mut cell_texts: Vec<([i64; 4], usize)> = Vec::new();
    for mut line in lines {
        line.members.sort_by(|&a, &b| {
            let (ax, bx) = (matched.get(a).map_or(0.0, |g| g.bb[0]), matched.get(b).map_or(0.0, |g| g.bb[0]));
            ax.total_cmp(&bx)
        });
        let h = line.height;
        // the line's character width (its median letter), for a width factor's wider spacing
        let mut widths: Vec<f64> = line.members.iter().filter_map(|&m| matched.get(m)).map(|g| g.bb[2] - g.bb[0]).filter(|&w| w >= h * 0.4).collect();
        widths.sort_by(f64::total_cmp);
        let cw = widths.get(widths.len() / 2).copied().unwrap_or(h * 0.67);
        // spacing is measured on nominal boxes: a narrow glyph (an I, a 1, a dot) is given
        // a normal letter's width around its centre
        let span = |g: &MatchedGlyph| -> (f64, f64) {
            // a dot, a comma or a quote sits in a narrow cell of its own
            let nominal = if matches!(g.ch, '.' | ',' | '\'') { cw * 0.3 } else { cw * 0.9 };
            let (cx, w) = ((g.bb[0] + g.bb[2]) / 2.0, (g.bb[2] - g.bb[0]).max(nominal));
            (cx - w / 2.0, cx + w / 2.0)
        };
        // each glyph's ruled table cell (its corners in eighths of a point; none off the tables)
        let line_h = cell_h(&line);
        let cell_of = |g: &MatchedGlyph| {
            rules
                .cell_of(g.bb, line_h)
                .filter(|(_, table)| worded.get(table).is_some_and(|n| *n >= OCR_TABLE_WORDS))
                .map(|(c, _)| c.map(|v| (v * 8.0).round() as i64))
        };
        // split the line into texts at wide gaps (about two spaces); a narrower gap is a space.
        // A cell's lettering is one text whatever its gaps, and no text runs on past its cell.
        let mut runs: Vec<(Option<[i64; 4]>, Vec<&MatchedGlyph>)> = Vec::new();
        let mut prev_end = f64::MIN;
        for g in line.members.iter().filter_map(|&m| matched.get(m)) {
            let (x0, x1) = span(g);
            let cell = cell_of(g);
            match runs.last_mut() {
                Some((in_cell, run)) if *in_cell == cell && (cell.is_some() || x0 - prev_end <= cw * 1.8) => run.push(g),
                _ => runs.push((cell, vec![g])),
            }
            prev_end = prev_end.max(x1);
        }
        for (cell, mut run) in runs {
            let in_cell = cell.is_some();
            drop_stacked_specks(&mut run);
            // words (split at spaces), each glyph with the character it reads as
            let mut words: Vec<Vec<(&MatchedGlyph, char)>> = Vec::new();
            let mut prev_end = f64::MIN;
            let mut prev_narrow = false;
            let mut prev_figure = false;
            for &g in &run {
                let (x0, x1) = span(g);
                // A narrow figure (a `1`) stands anywhere in its character's cell (a plotted `1`
                // a little left of its middle, by its flag), so the gap between it and the next
                // figure reads wider than the figures' spacing: `13` read as `1 3` (Q6949).
                // Between figures, beside a narrow one, a space is wider. (Beside a letter the
                // spacing stays: a tight font's word space before a `1` is no wider.)
                let narrow = !small_glyph(g.ch) && g.bb[2] - g.bb[0] < h * NARROW_GLYPH_HEIGHTS;
                let figure = g.ch.is_ascii_digit();
                let gap = if (narrow || prev_narrow) && figure && prev_figure { cw * OCR_FIGURE_GAP_BESIDE_NARROW } else { cw * OCR_WORD_GAP };
                // a tick in the upper half of the letter band is an apostrophe, low a dot (or
                // a comma, read by its tail)
                let ch = match g.ch {
                    '.' | '\'' | ',' if (g.bb[1] + g.bb[3]) / 2.0 > line.bottom + h * 0.5 => '\'',
                    '.' | '\'' => '.',
                    c => c,
                };
                match words.last_mut() {
                    Some(word) if x0 - prev_end <= gap => word.push((g, ch)),
                    _ => words.push(vec![(g, ch)]),
                }
                prev_end = prev_end.max(x1);
                prev_narrow = narrow;
                prev_figure = figure;
            }
            // a word of dots and ticks alone at either end of a run is no part of the text: the
            // specks of linework, or of lettering turned beside the line, read upright
            let specks = |w: &Vec<(&MatchedGlyph, char)>| w.iter().all(|(_, c)| matches!(c, '.' | ',' | '\'' | '"'));
            while words.len() > 1 && words.first().is_some_and(specks) {
                words.remove(0);
            }
            while words.len() > 1 && words.last().is_some_and(specks) {
                words.pop();
            }
            let run: Vec<&MatchedGlyph> = words.iter().flatten().map(|(g, _)| *g).collect();
            let mut value = String::new();
            for word in &mut words {
                join_stacked_marks(word);
                settle_look_alikes(word);
                if !value.is_empty() {
                    value.push(' ');
                }
                value.extend(word.iter().map(|(_, c)| *c).filter(|c| *c != STACKED));
            }
            // two ticks side by side are a double quote
            let value = value.replace("''", "\"");
            let alnum = value.chars().filter(char::is_ascii_alphanumeric).count();
            let lone = run.len() == 1;
            let confidence = run.iter().map(|g| g.confidence).fold(1.0, f64::min);
            // linework reads as lone glyphs and runs of straight strokes (hatching: "////"); a
            // lone loop is a small circle or box as often as an O, and a row of nothing but
            // loops is a row of circles or boxes ("OOO", or "DDD" for boxes read turned)
            // In a table cell the entry is all there is: a lone `1`, a `-` for none, an `O` are
            // its values (only specks and a reading under the cell floor are not).
            let noise = if in_cell {
                value.chars().all(|c| matches!(c, '.' | ',' | '\'' | ' ')) || confidence < OCR_CELL_MIN_CONFIDENCE
            } else {
                alnum == 0 || run.iter().all(|g| g.straight) || run.iter().all(|g| g.ring) || (lone && run.iter().any(|g| g.confidence < 0.7))
            };
            // a lone letter or digit can still be a mark (a circuit number, a fixture type):
            // it is judged once the page's words give its letter heights
            let mark = !in_cell && noise && lone && alnum == 1 && run.first().is_some_and(|g| lone_mark_shape(g, strokes));
            if noise && !mark {
                report.noise_dropped += 1;
                continue;
            }
            let Some(first) = run.first() else { continue };
            let x0 = run.iter().map(|g| g.bb[0]).fold(f64::MAX, f64::min);
            let y0 = run.iter().filter(|g| !small_glyph(g.ch)).map(|g| g.bb[1]).fold(f64::MAX, f64::min);
            // A cell's lone dash stands as its row's lettering does: on the baseline (half a
            // letter under it), a letter high.
            let (y0, height) = match y0 {
                y if y < f64::MAX => (y, h),
                _ if in_cell && letter_h > 0.0 => (first.bb[1] - 0.5 * letter_h, letter_h),
                _ => (first.bb[1], h),
            };
            let stroke_indices: HashSet<usize> = run.iter().flat_map(|g| g.indices.iter().copied()).collect();
            let layer = first.indices.first().and_then(|&i| strokes.get(i)).and_then(|s| s.layer.clone());
            let text = RecoveredText {
                at: (x0, y0),
                height,
                value,
                stroke_indices,
                pen: line.pen,
                layer,
                unconfirmed: false,
                confidence: Some(confidence),
                review: false,
                strokes_stay: false,
                rotation: 0.0,
                in_cell,
                read_as: None,
            };
            if mark {
                marks.push(text);
                continue;
            }
            // A cell's pieces on one baseline (a line the spacing split) are one entry.
            if let Some(key) = cell {
                let near = |t: &RecoveredText| (t.at.1 - text.at.1).abs() <= t.height.max(text.height) * 0.3 && t.pen == text.pen;
                let same = cell_texts.iter().find(|(k, _)| *k == key).map(|(_, i)| *i).filter(|&i| result.get(i).is_some_and(near));
                if let Some(t) = same.and_then(|i| result.get_mut(i)) {
                    let (first, second) = if t.at.0 <= text.at.0 { (t.value.clone(), text.value) } else { (text.value, t.value.clone()) };
                    t.value = format!("{first} {second}");
                    t.at = (t.at.0.min(text.at.0), t.at.1.min(text.at.1));
                    t.stroke_indices.extend(text.stroke_indices);
                    t.confidence = t.confidence.zip(text.confidence).map(|(a, b)| a.min(b));
                    continue;
                }
                cell_texts.push((key, result.len()));
            }
            result.push(text);
        }
    }
    report.cells = result.iter().filter(|t| t.in_cell).count();
    report.cells_low = result.iter().filter(|t| t.in_cell && t.confidence.unwrap_or(1.0) < OCR_CELL_LOW_CONFIDENCE).count();
    let kept = keep_lone_marks(marks, &result, strokes, max_seg);
    report.noise_dropped += kept.1;
    result.extend(kept.0);
    (result, report)
}

/// A line of OCR glyphs: its pen, baseline, letter height, right end and slant, and its glyphs
/// (indices into the matched glyphs).
struct TextLine {
    pen: Pen,
    bottom: f64,
    height: f64,
    x1: f64,
    slant: f64,
    members: Vec<usize>,
}

/// The lines built so far by baseline, in bands of letter height (a power of two each): a glyph
/// asks only for the lines whose baseline lies near enough to take it, not for every line on
/// the page.  A dense sheet reads tens of thousands of glyphs into as many lines, and asking
/// every line for every glyph took most of the page's read.
#[derive(Default)]
struct LineIndex {
    /// Per band: its tallest line, and its lines by baseline (in [`order_key`] order).
    bands: BTreeMap<i32, (f64, BTreeMap<i64, Vec<usize>>)>,
}

impl LineIndex {
    fn insert(&mut self, line: usize, bottom: f64, height: f64) {
        // (a height that isn't a number goes in band 0: no test of height accepts its line)
        let band = self.bands.entry(height.max(1e-12).log2().floor() as i32).or_insert((0.0, BTreeMap::new()));
        band.0 = band.0.max(height);
        band.1.entry(order_key(bottom)).or_default().push(line);
    }

    /// The lines, in the order they were added, whose baseline lies in `reach(height)` for the
    /// tallest line of their band: every line whose baseline lies in `reach` of its own height
    /// (`reach` widens with the height), and a few more for the caller's own test to drop.
    fn near(&self, reach: impl Fn(f64) -> (f64, f64)) -> Vec<usize> {
        let mut out = Vec::new();
        for (tallest, by_bottom) in self.bands.values() {
            let (lo, hi) = reach(*tallest);
            // widened a hair, so rounding can't lose a line at the very edge
            let slack = 1e-9 * (lo.abs() + hi.abs()) + 1e-9;
            let (lo, hi) = (lo - slack, hi + slack);
            if lo <= hi {
                out.extend(by_bottom.range(order_key(lo)..=order_key(hi)).flat_map(|(_, lines)| lines));
            } else {
                // a bound that isn't a number: every line of the band
                out.extend(by_bottom.values().flatten());
            }
        }
        out.sort_unstable();
        out
    }
}

/// `x`'s place in [`f64::total_cmp`] order, as an integer.
fn order_key(x: f64) -> i64 {
    let bits = x.to_bits() as i64;
    bits ^ (((bits >> 63) as u64) >> 1) as i64
}

/// The glyphs' lines (the glyphs sorted left to right first).  Letters and digits (full-height
/// glyphs) build the lines, left to right; dashes, dots and quotes join the line whose letter
/// band holds them; then lines the punctuation bridges join.
fn ocr_lines(matched: &mut [MatchedGlyph]) -> Vec<TextLine> {
    matched.sort_by(|a, b| a.bb[0].total_cmp(&b.bb[0]));
    let mut lines: Vec<TextLine> = Vec::new();
    let mut index = LineIndex::default();
    let mut small: Vec<usize> = Vec::new();
    for (gi, g) in matched.iter().enumerate() {
        if small_glyph(g.ch) {
            small.push(gi);
            continue;
        }
        let h = g.bb[3] - g.bb[1];
        let best = index
            .near(|lh| (g.bb[1] - lh * 0.3, g.bb[1] + lh * 0.3))
            .into_iter()
            .filter_map(|li| lines.get(li).map(|l| (li, l)))
            .filter(|(_, l)| {
                let gap = g.bb[0] - l.x1;
                l.pen == g.pen
                    && (g.bb[1] - l.bottom).abs() <= l.height * 0.3
                    && (0.7..=1.45).contains(&(h / l.height.max(1e-6)))
                    // room for a dash or a dot between (they join the line afterwards)
                    && gap <= l.height * 2.0
                    && gap >= -l.height * 0.3
            })
            .min_by(|a, b| (g.bb[0] - a.1.x1).total_cmp(&(g.bb[0] - b.1.x1)))
            .map(|(li, _)| li);
        match best.and_then(|li| lines.get_mut(li)) {
            Some(l) => {
                l.x1 = l.x1.max(g.bb[2]);
                l.members.push(gi);
            }
            None => {
                index.insert(lines.len(), g.bb[1], h);
                lines.push(TextLine { pen: g.pen, bottom: g.bb[1], height: h, x1: g.bb[2], slant: g.slant, members: vec![gi] });
            }
        }
    }
    for gi in small {
        let Some(g) = matched.get(gi) else { continue };
        // a dash or a quote stands above the baseline: on an oblique row it shifts with the slant
        let on_oblique_line = |l: &TextLine| {
            let x0 = l.members.first().and_then(|&m| matched.get(m)).map_or(f64::MAX, |m| m.bb[0]);
            let rise = g.bb[1] - l.bottom;
            l.pen == g.pen
                && l.slant.abs() >= 0.05
                && (0.0..=l.height * 1.25).contains(&rise)
                && g.bb[0] - l.slant * rise >= x0 - l.height * 1.2
                && g.bb[2] - l.slant * rise <= l.x1 + l.height * 1.2
        };
        let shift = index
            .near(|lh| (g.bb[1] - lh * 1.25, g.bb[1]))
            .into_iter()
            .filter_map(|li| lines.get(li))
            .find(|l| on_oblique_line(l))
            .map(|l| l.slant * (g.bb[1] - l.bottom));
        if let Some(shift) = shift
            && let Some(g) = matched.get_mut(gi)
        {
            g.bb[0] -= shift;
            g.bb[2] -= shift;
        }
        let Some(g) = matched.get(gi) else { continue };
        let cy = (g.bb[1] + g.bb[3]) / 2.0;
        let line = index.near(|lh| (cy - lh * 1.25, cy + lh * 0.25)).into_iter().find(|&li| {
            lines.get(li).is_some_and(|l| {
                let x0 = l.members.first().and_then(|&m| matched.get(m)).map_or(f64::MAX, |m| m.bb[0]);
                l.pen == g.pen
                    && cy >= l.bottom - l.height * 0.25
                    && cy <= l.bottom + l.height * 1.25
                    && (g.bb[3] - g.bb[1]) <= l.height * if tall_glyph(g.ch) { 1.7 } else { 1.1 }
                    && g.bb[0] >= x0 - l.height * 1.2
                    && g.bb[2] <= l.x1 + l.height * 1.2
            })
        });
        match line.and_then(|li| lines.get_mut(li)) {
            Some(l) => {
                l.x1 = l.x1.max(g.bb[2]);
                l.members.push(gi);
            }
            None => {
                let height = (g.bb[3] - g.bb[1]).max(0.5);
                index.insert(lines.len(), g.bb[1], height);
                lines.push(TextLine { pen: g.pen, bottom: g.bb[1], height, x1: g.bb[2], slant: 0.0, members: vec![gi] });
            }
        }
    }

    // lines the punctuation now bridges join: in "(A) #12" the parenthesis and the number sign
    // left a gap between the A and the 12 that only they fill
    let matched: &[MatchedGlyph] = matched;
    let line_x0 = |l: &TextLine| l.members.iter().filter_map(|&m| matched.get(m)).map(|g| g.bb[0]).fold(f64::MAX, f64::min);
    lines.sort_by(|a, b| line_x0(a).total_cmp(&line_x0(b)));
    let mut joined: Vec<TextLine> = Vec::with_capacity(lines.len());
    let mut joined_index = LineIndex::default();
    for l in lines {
        let x0 = line_x0(&l);
        // the latest line it continues
        let into = joined_index.near(|mh| (l.bottom - mh * 0.3, l.bottom + mh * 0.3)).into_iter().rev().find(|&mi| {
            joined.get(mi).is_some_and(|m| {
                let gap = x0 - m.x1;
                m.pen == l.pen
                    && (l.bottom - m.bottom).abs() <= m.height * 0.3
                    && (0.7..=1.45).contains(&(l.height / m.height.max(1e-6)))
                    && gap <= m.height * 2.0
                    && gap >= -m.height * 0.3
            })
        });
        match into.and_then(|mi| joined.get_mut(mi)) {
            Some(m) => {
                m.x1 = m.x1.max(l.x1);
                m.members.extend(l.members);
            }
            None => {
                joined_index.insert(joined.len(), l.bottom, l.height);
                joined.push(l);
            }
        }
    }
    joined
}

/// A lone glyph that may be a mark rather than linework: a letter or digit of a letter's shape
/// (not a drawn circle, a box as wide as it is tall, or a stroke leaning off the upright).
fn lone_mark_shape(g: &MatchedGlyph, strokes: &[Stroke]) -> bool {
    let (w, h) = (g.bb[2] - g.bb[0], g.bb[3] - g.bb[1]);
    if !g.ch.is_ascii_alphanumeric() || h <= 0.5 || g.confidence < 0.45 {
        return false;
    }
    if g.indices.iter().any(|&i| strokes.get(i).is_some_and(|s| s.curved_loop)) {
        return false;
    }
    // a lettering loop (O, D, 0) is narrower than it is tall; a circle or a box is not
    if g.ring && w > h * 0.8 {
        return false;
    }
    // a lone straight stroke must stand upright (an I or a 1)
    if g.straight && w > h * 0.12 {
        return false;
    }
    true
}

/// Which lone marks are lettering (see [`lone_mark_shape`]): one standing at the letter height
/// of the page's words (in its pen), clear of every other stroke.  A door jamb, a duct tick
/// or a wall end reads like an I but touches the lines it ends; a circuit number or a fixture
/// type stands free.  Returns the kept marks and how many were dropped.
fn keep_lone_marks(marks: Vec<RecoveredText>, words: &[RecoveredText], strokes: &[Stroke], cell: f64) -> (Vec<RecoveredText>, usize) {
    if marks.is_empty() {
        return (marks, 0);
    }
    let heights: Vec<(Pen, f64)> =
        words.iter().filter(|w| w.value.chars().filter(char::is_ascii_alphanumeric).count() >= 2).map(|w| (w.pen, w.height)).collect();
    // the segments of the page near a mark, by grid cell
    let cell = cell.max(1.0);
    let key = |x: f64, y: f64| ((x / cell).floor() as i64, (y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<(usize, (f64, f64), (f64, f64))>> = HashMap::new();
    for m in &marks {
        let (k0, k1) = (key(m.at.0 - m.height, m.at.1 - m.height), key(m.at.0 + m.height * 2.0, m.at.1 + m.height * 2.0));
        for gx in k0.0..=k1.0.min(k0.0.saturating_add(8)) {
            for gy in k0.1..=k1.1.min(k0.1.saturating_add(8)) {
                grid.entry((gx, gy)).or_default();
            }
        }
    }
    for (si, s) in strokes.iter().enumerate() {
        let closing = if s.closed && s.pts.len() > 2 { s.pts.last().zip(s.pts.first()) } else { None };
        for (&a, &b) in s.pts.iter().zip(s.pts.iter().skip(1)).chain(closing) {
            let (k0, k1) = (key(a.0.min(b.0), a.1.min(b.1)), key(a.0.max(b.0), a.1.max(b.1)));
            if grid_window_cells(k0, k1) > 400 {
                // a long diagonal: only the cells it passes near a mark
                for (&(gx, gy), segs) in grid.iter_mut() {
                    let (x0, y0) = (gx as f64 * cell, gy as f64 * cell);
                    let centre = (x0 + cell / 2.0, y0 + cell / 2.0);
                    if point_segment_gap(centre, a, b) <= cell {
                        segs.push((si, a, b));
                    }
                }
                continue;
            }
            for gx in k0.0..=k1.0 {
                for gy in k0.1..=k1.1 {
                    if let Some(segs) = grid.get_mut(&(gx, gy)) {
                        segs.push((si, a, b));
                    }
                }
            }
        }
    }
    let mut kept = Vec::new();
    let mut dropped = 0;
    for m in marks {
        let at_letter_height = heights.iter().any(|&(pen, h)| pen == m.pen && (m.height / h.max(1e-6) - 1.0).abs() <= 0.15);
        let clear = (m.height * 0.15).max(0.3);
        let free = at_letter_height
            && m.stroke_indices.iter().filter_map(|&i| strokes.get(i)).all(|s| {
                s.pts.iter().zip(s.pts.iter().skip(1)).all(|(&p, &q)| {
                    let (k0, k1) = (key(p.0.min(q.0) - clear, p.1.min(q.1) - clear), key(p.0.max(q.0) + clear, p.1.max(q.1) + clear));
                    // (a mark's height comes from the file: the walk is bounded by the grid)
                    grid_window(&grid, k0, k1)
                        .into_iter()
                        .all(|segs| segs.iter().all(|&(si, a, b)| m.stroke_indices.contains(&si) || polyline_gap(&[p, q], &[a, b]) > clear))
                })
            });
        if free {
            kept.push(m);
        } else {
            dropped += 1;
        }
    }
    (kept, dropped)
}

// ---------------------------------------------------------------------------------------------
// Fix 4: Filter opaque fills that the PDF render doesn't show
// ---------------------------------------------------------------------------------------------

/// Check if a fill is likely a false opaque fill (artifact) rather than real content visible
/// in the PDF. False fills are typically:
/// - Large solid fills covering significant portions of the sheet (yellow/white boxes)
/// - Fills whose color doesn't match nearby content (e.g., bright yellow on a line drawing)
/// - Fills behind text that are not wipeouts
fn is_artifact_fill(f: &Fill, sheet: (f64, f64), texts: &[TextOut], strokes: &[Stroke]) -> bool {
    let b = match bbox(&f.loops) {
        Some(b) => b,
        None => return false,
    };
    let (sw, sh) = (sheet.0 * 72.0, sheet.1 * 72.0);
    let fill_area = (b[2] - b[0]) * (b[3] - b[1]);
    let sheet_area = sw * sh;
    if sheet_area < 1.0 {
        return false;
    }
    // fills covering >50% of the sheet are almost certainly artifacts
    if fill_area > sheet_area * 0.5 {
        return true;
    }
    // bright yellow, orange, or other non-standard fills on construction docs that cover large areas
    // are typically "highlighted" artifacts from PDF redline tools, not original drawing content
    let [r, g, _b] = f.pen.rgb;
    let is_bright_yellow = r > 200 && g > 200 && _b < 100;
    let is_bright_orange = r > 200 && g > 100 && g < 200 && _b < 100;
    let is_artifact_color = is_bright_yellow || is_bright_orange;
    if is_artifact_color && fill_area > sheet_area * 0.01 {
        // large bright colored fills without nearby matching-color content are artifacts
        let has_matching_content = strokes.iter().any(|s| s.pen.rgb == f.pen.rgb) || texts.iter().any(|t| t.pen.rgb == f.pen.rgb);
        if !has_matching_content {
            return true;
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// Mask reduction: merge overlapping/adjacent wipeouts, drop those that mask nothing visible
// ---------------------------------------------------------------------------------------------

/// Most grid cells one mask is entered in when masks are grouped. A mask covering more of the
/// page (a white fill far bigger than a tag) is compared with every other mask instead, so no
/// mask adds more grid entries than this however big the file says it is.
const MAX_MASK_CELLS: i64 = 64;

/// Most mask pairs compared when grouping masks (a dense plan page compares about 5 million).
/// Past it the masks not yet grouped stay as drawn: an unmerged mask hides exactly what the page
/// hides, only as more wipeouts.
const MAX_MASK_PAIRS: usize = 50_000_000;

/// Reduce the mask count by merging spatially overlapping masks into combined bounding-box
/// masks, and by dropping masks that do not overlap any visible non-white content. Compares at
/// most `max_pairs` mask pairs (normally [`MAX_MASK_PAIRS`]) and says whether it stopped there.
#[allow(clippy::too_many_arguments)]
fn reduce_masks(
    masks: Vec<Fill>,
    strokes: &[Stroke],
    fills: &[Fill],
    texts: &[TextOut],
    images: &[ImageOut],
    sheet: (f64, f64),
    page_box: [f64; 4],
    max_pairs: usize,
) -> (Vec<Fill>, bool) {
    if masks.is_empty() {
        return (masks, false);
    }
    let (sw, sh) = (sheet.0 * 72.0, sheet.1 * 72.0);

    // compute a bounding box for each mask
    let mut infos: Vec<MaskInfo> = Vec::new();
    for (mi, m) in masks.iter().enumerate() {
        if let Some(bb) = bbox(&m.loops) {
            infos.push(MaskInfo { bb, order: m.order, mask: mi, is_box: fills_its_box(&m.loops, bb) });
        }
    }
    if infos.is_empty() {
        return (Vec::new(), false);
    }

    // grid-based spatial grouping: merge masks whose bounding boxes overlap or are close
    let cell_size = sw.min(sh) * 0.05; // 5% of sheet for grouping
    let cell_size = cell_size.max(20.0);
    let cell = |v: f64| (v / cell_size).floor() as i64;
    // Every mask reaches into the page (the caller drops the rest), so a mask's cells are clamped
    // to the page's: two masks that shared a cell still share one, and a fill millions of points
    // across covers the page's few hundred cells, not millions.
    let (px, py) = ((cell(page_box[0]), cell(page_box[2])), (cell(page_box[1]), cell(page_box[3])));
    let clamp = |v: i64, (lo, hi): (i64, i64)| v.max(lo).min(hi);
    let mut grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    // masks covering more than MAX_MASK_CELLS cells of the page, compared with every mask
    let mut oversized: Vec<usize> = Vec::new();
    let mut spans: Vec<[i64; 4]> = Vec::with_capacity(infos.len());
    for (i, info) in infos.iter().enumerate() {
        let (gx0, gx1) = (clamp(cell(info.bb[0]), px), clamp(cell(info.bb[2]), px));
        let (gy0, gy1) = (clamp(cell(info.bb[1]), py), clamp(cell(info.bb[3]), py));
        spans.push([gx0, gy0, gx1, gy1]);
        let cells = gx1.saturating_sub(gx0).saturating_add(1).saturating_mul(gy1.saturating_sub(gy0).saturating_add(1));
        if cells > MAX_MASK_CELLS {
            oversized.push(i);
            continue;
        }
        for gx in gx0..=gx1 {
            for gy in gy0..=gy1 {
                grid.entry((gx, gy)).or_default().push(i);
            }
        }
    }

    // union-find to group overlapping masks
    let mut parent: Vec<usize> = (0..infos.len()).collect();
    let find = |parent: &mut [usize], mut x: usize| -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    };
    let pad = cell_size * 0.5; // generous tolerance for adjacency (masks behind nearby tags)
    // overlapping or adjacent (with padding)
    let near = |a: usize, b: usize| match (infos.get(a), infos.get(b)) {
        (Some(ia), Some(ib)) => {
            let (ba, bb_) = (&ia.bb, &ib.bb);
            ba[0] <= bb_[2] + pad && ba[2] >= bb_[0] - pad && ba[1] <= bb_[3] + pad && ba[3] >= bb_[1] - pad
        }
        _ => false,
    };
    // in a common grid cell, as the masks the grid pairs are
    let share_cell = |a: usize, b: usize| match (spans.get(a), spans.get(b)) {
        (Some(sa), Some(sb)) => sa[0] <= sb[2] && sb[0] <= sa[2] && sa[1] <= sb[3] && sb[1] <= sa[3],
        _ => false,
    };
    let mut pairs_left = max_pairs;
    let mut capped = false;
    let pairs = grid
        .values()
        .flat_map(|members| {
            members.iter().enumerate().flat_map(move |(mi, &a)| members.get(mi + 1..).unwrap_or_default().iter().map(move |&b| (a, b)))
        })
        .chain(oversized.iter().flat_map(|&a| (0..infos.len()).map(move |b| (a, b))));
    for (a, b) in pairs {
        if pairs_left == 0 {
            capped = true;
            break;
        }
        pairs_left -= 1;
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb && share_cell(a, b) && near(a, b) {
            parent[rb] = ra;
        }
    }

    // collect the groups; each merges into as few boxes as hide nothing more than its masks
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..infos.len() {
        groups.entry(find(&mut parent, i)).or_default().push(i);
    }

    // What the page paints that a merged mask may hide, by grid cell and by painting order.
    let mut index = PaintIndex::new(strokes, fills, texts, images, cell_size, page_box);

    // generous proximity check: a mask near visible content is worth keeping (it may mask
    // behind text or tags that are adjacent, not exactly overlapping)
    let content_pad = sw.min(sh) * 0.05; // 5% of sheet size
    let overlaps_content = |index: &PaintIndex, bb: &[f64; 4]| -> bool {
        let expanded = [bb[0] - content_pad, bb[1] - content_pad, bb[2] + content_pad, bb[3] + content_pad];
        index.pieces.iter().any(|p| p.bb[0] < expanded[2] && p.bb[2] > expanded[0] && p.bb[1] < expanded[3] && p.bb[3] > expanded[1])
    };

    let mut originals: Vec<Option<Fill>> = masks.into_iter().map(Some).collect();
    let mut result: Vec<Fill> = Vec::new();
    let mut groups: Vec<Vec<usize>> = groups.into_values().collect();
    groups.sort_unstable_by_key(|g| g.first().copied().unwrap_or(0));
    for members in groups {
        let Some(first) = members.first().and_then(|&m| infos.get(m)) else { continue };
        let mut merged_bb = first.bb;
        for b in members.iter().skip(1).filter_map(|&m| infos.get(m)) {
            merged_bb = [merged_bb[0].min(b.bb[0]), merged_bb[1].min(b.bb[1]), merged_bb[2].max(b.bb[2]), merged_bb[3].max(b.bb[3])];
        }

        // drop only large merged groups of masks that don't overlap any visible content:
        // a cluster of 10+ tiny masks far from anything useful is an artefact.
        // Singleton or small groups are kept (a single white fill behind a tag is legitimate).
        if members.len() >= 10 && !overlaps_content(&index, &merged_bb) {
            continue;
        }

        for cluster in merge_masks(&members, &infos, &mut index, pad) {
            if let [only] = cluster.members.as_slice() {
                // a mask merged with none stays as drawn, in its own place in the painting order
                if let Some(f) = infos.get(*only).and_then(|i| originals.get_mut(i.mask)).and_then(Option::take) {
                    result.push(f);
                }
                continue;
            }
            let b = cluster.bb;
            result.push(Fill {
                loops: vec![vec![(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])]],
                pen: Pen { rgb: [255, 255, 255], lw: 0, transp: 0 },
                order: cluster.top,
                layer: None,
                even_odd: false,
                under: false,
            });
        }
    }
    (result, capped)
}

/// A white fill turned mask, as [`reduce_masks`] groups them.
struct MaskInfo {
    bb: [f64; 4],
    order: usize,
    /// Index in the page's masks.
    mask: usize,
    /// The mask is one loop that fills its box: what lies in the box is under it.
    is_box: bool,
}

/// Masks merged into one box, painted when the last of them is.
struct MaskCluster {
    bb: [f64; 4],
    top: usize,
    /// Indices in the masks' infos.
    members: Vec<usize>,
}

/// Most clusters a mask tries to join (the latest first) before it starts its own.
const MAX_CLUSTER_TRIES: usize = 4;

/// Most clusters near a mask looked at (the latest) for the ones it tries to join.
const MAX_NEAR_CLUSTERS: usize = 256;

/// Merges one group of nearby masks into as few boxes as hide nothing the page shows.
/// The masks are taken in painting order; each joins the latest cluster near it whose box,
/// grown by the mask and painted when the mask is, still hides only what the masks hid
/// ([`PaintIndex::hides_nothing_more`]), else starts a cluster of its own.
fn merge_masks(members: &[usize], infos: &[MaskInfo], index: &mut PaintIndex, pad: f64) -> Vec<MaskCluster> {
    let mut order: Vec<usize> = members.iter().copied().filter(|&m| infos.get(m).is_some()).collect();
    order.sort_by_key(|&m| infos.get(m).map_or(0, |i| i.order));
    let mut clusters: Vec<MaskCluster> = Vec::new();
    // the clusters by the grid cells their boxes cover; the ones over too many cells apart
    let mut by_cell: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    let mut wide: Vec<usize> = Vec::new();
    let register = |by_cell: &mut HashMap<(i64, i64), Vec<usize>>, wide: &mut Vec<usize>, span: [i64; 4], old: Option<[i64; 4]>, ci: usize| {
        if span_cells(span) > MAX_MASK_CELLS * MAX_MASK_CELLS {
            if !wide.contains(&ci) {
                wide.push(ci);
            }
            return;
        }
        for gx in span[0]..=span[2] {
            for gy in span[1]..=span[3] {
                if old.is_some_and(|o| gx >= o[0] && gx <= o[2] && gy >= o[1] && gy <= o[3]) {
                    continue;
                }
                by_cell.entry((gx, gy)).or_default().push(ci);
            }
        }
    };
    let near = |a: &[f64; 4], b: &[f64; 4]| a[0] <= b[2] + pad && a[2] >= b[0] - pad && a[1] <= b[3] + pad && a[3] >= b[1] - pad;
    for m in order {
        let Some(info) = infos.get(m) else { continue };
        // the clusters near the mask, the latest first
        let reach = index.span([info.bb[0] - pad, info.bb[1] - pad, info.bb[2] + pad, info.bb[3] + pad]);
        let mut near_ones: Vec<usize> = wide.clone();
        if span_cells(reach) <= MAX_MASK_CELLS * 4 {
            for gx in reach[0]..=reach[2] {
                for gy in reach[1]..=reach[3] {
                    near_ones.extend(by_cell.get(&(gx, gy)).map(|v| v.as_slice()).unwrap_or_default());
                }
            }
        } else {
            near_ones.extend(0..clusters.len());
        }
        if near_ones.len() > MAX_NEAR_CLUSTERS {
            near_ones.select_nth_unstable_by(MAX_NEAR_CLUSTERS - 1, |a, b| b.cmp(a));
            near_ones.truncate(MAX_NEAR_CLUSTERS);
        }
        near_ones.sort_unstable_by(|a, b| b.cmp(a));
        near_ones.dedup();
        let tried: Vec<usize> =
            near_ones.into_iter().filter(|&ci| clusters.get(ci).is_some_and(|c| near(&c.bb, &info.bb))).take(MAX_CLUSTER_TRIES).collect();
        let mut joined = false;
        for ci in tried {
            let Some(c) = clusters.get_mut(ci) else { continue };
            let grown = [c.bb[0].min(info.bb[0]), c.bb[1].min(info.bb[1]), c.bb[2].max(info.bb[2]), c.bb[3].max(info.bb[3])];
            let from = if c.members.len() > 1 { Some((c.bb, c.top)) } else { None };
            c.members.push(m);
            if index.hides_nothing_more(infos, &c.members, grown, info.order, from) {
                let old = index.span(c.bb);
                c.bb = grown;
                c.top = c.top.max(info.order);
                let new = index.span(grown);
                register(&mut by_cell, &mut wide, new, Some(old), ci);
                joined = true;
                break;
            }
            c.members.pop();
        }
        if !joined {
            let ci = clusters.len();
            clusters.push(MaskCluster { bb: info.bb, top: info.order, members: vec![m] });
            register(&mut by_cell, &mut wide, index.span(info.bb), None, ci);
        }
    }
    clusters
}

/// How many grid cells a cell span `[x0, y0, x1, y1]` covers.
fn span_cells(s: [i64; 4]) -> i64 {
    s[2].saturating_sub(s[0]).saturating_add(1).saturating_mul(s[3].saturating_sub(s[1]).saturating_add(1))
}

/// One thing the page paints that a mask may hide: its box (a text's advance grown by its
/// height on every side), painting order, and the stroke it is (tested by its segments).
struct PaintedPiece {
    bb: [f64; 4],
    order: usize,
    stroke: Option<usize>,
}

/// What the page paints, by grid cell and by painting order, for checking that a merged mask
/// hides nothing more than the page's own masks do.
struct PaintIndex<'a> {
    pieces: Vec<PaintedPiece>,
    strokes: &'a [Stroke],
    grid: HashMap<(i64, i64), Vec<usize>>,
    /// Pieces over too many cells to list by cell: checked by every query.
    wide: Vec<usize>,
    /// Pieces by painting order.
    by_order: Vec<usize>,
    cell: f64,
    /// The page's cell span, `[x0, y0, x1, y1]`: spans are clamped to it.
    page: [i64; 4],
    mark: Vec<usize>,
    stamp: usize,
    checks_left: usize,
    candidates: Vec<usize>,
}

/// Most painted pieces compared with masks when checking that merged masks hide nothing more
/// than the page does. Past it the masks not yet merged stay as drawn.
const MAX_MERGE_CHECKS: usize = 100_000_000;

/// Painted pieces are listed in grid cells this share of the mask grouping cell.
const PIECE_CELL_SHARE: f64 = 0.25;

impl<'a> PaintIndex<'a> {
    fn new(strokes: &'a [Stroke], fills: &[Fill], texts: &[TextOut], images: &[ImageOut], group_cell: f64, page_box: [f64; 4]) -> Self {
        let mut pieces: Vec<PaintedPiece> = Vec::with_capacity(strokes.len() + fills.len() + texts.len() + images.len());
        for (si, s) in strokes.iter().enumerate() {
            if let Some(bb) = bbox(std::slice::from_ref(&s.pts)) {
                pieces.push(PaintedPiece { bb, order: s.order, stroke: Some(si) });
            }
        }
        // a fill painted under the page (a highlight) counts as painted first
        for f in fills {
            if let Some(bb) = bbox(&f.loops) {
                pieces.push(PaintedPiece { bb, order: if f.under { 0 } else { f.order }, stroke: None });
            }
        }
        for t in texts {
            let h = t.height.abs().max(1.0);
            let bb = [t.at.0.min(t.end.0) - h, t.at.1.min(t.end.1) - h, t.at.0.max(t.end.0) + h, t.at.1.max(t.end.1) + h];
            pieces.push(PaintedPiece { bb, order: t.order, stroke: None });
        }
        for im in images {
            pieces.push(PaintedPiece { bb: image_box(&im.ctm), order: im.order, stroke: None });
        }
        pieces.retain(|p| p.bb.iter().all(|v| v.is_finite()));
        let cell = (group_cell * PIECE_CELL_SHARE).max(1.0);
        let mut index = PaintIndex {
            pieces: Vec::new(),
            strokes,
            grid: HashMap::new(),
            wide: Vec::new(),
            by_order: Vec::new(),
            cell,
            page: [0; 4],
            mark: vec![usize::MAX; pieces.len()],
            stamp: 0,
            checks_left: MAX_MERGE_CHECKS,
            candidates: Vec::new(),
        };
        index.page = [index.cell_of(page_box[0]), index.cell_of(page_box[1]), index.cell_of(page_box[2]), index.cell_of(page_box[3])];
        for (pi, p) in pieces.iter().enumerate() {
            let s = index.span(p.bb);
            if span_cells(s) > MAX_MASK_CELLS * 4 {
                index.wide.push(pi);
                continue;
            }
            for gx in s[0]..=s[2] {
                for gy in s[1]..=s[3] {
                    index.grid.entry((gx, gy)).or_default().push(pi);
                }
            }
        }
        let mut by_order: Vec<usize> = (0..pieces.len()).collect();
        by_order.sort_by_key(|&i| pieces.get(i).map_or(0, |p| p.order));
        index.by_order = by_order;
        index.pieces = pieces;
        index
    }

    fn cell_of(&self, v: f64) -> i64 {
        (v / self.cell).floor() as i64
    }

    /// The cells the box `b` covers, clamped to the page's.
    fn span(&self, b: [f64; 4]) -> [i64; 4] {
        let cx = |v: f64| self.cell_of(v).max(self.page[0]).min(self.page[2]);
        let cy = |v: f64| self.cell_of(v).max(self.page[1]).min(self.page[3]);
        [cx(b[0]), cy(b[1]), cx(b[2]), cy(b[3])]
    }

    /// The piece shows inside the box `b` (a stroke: one of its segments reaches into it).
    fn shows_in(&self, p: &PaintedPiece, b: [f64; 4]) -> bool {
        if !(p.bb[0] < b[2] && p.bb[2] > b[0] && p.bb[1] < b[3] && p.bb[3] > b[1]) {
            return false;
        }
        let Some(s) = p.stroke.and_then(|si| self.strokes.get(si)) else { return true };
        let pts = &s.pts;
        if pts.len() < 2 {
            return true;
        }
        let closing = if s.closed { pts.first().zip(pts.last()).map(|(a, z)| (*z, *a)) } else { None };
        pts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))).chain(closing).any(|(a, z)| segment_meets_box(a, z, b))
    }

    /// A box `bb` painted at `top` in place of the masks `members` hides nothing the page shows:
    /// every piece painted before `top` that shows inside it lies wholly under one of the masks
    /// painted after the piece. `from`: the box and order the members but the last were already
    /// checked at, so only what the growth adds is checked (the new area, and pieces painted
    /// between the two orders).
    fn hides_nothing_more(&mut self, infos: &[MaskInfo], members: &[usize], bb: [f64; 4], top: usize, from: Option<([f64; 4], usize)>) -> bool {
        self.stamp = self.stamp.wrapping_add(1);
        let mut cands = std::mem::take(&mut self.candidates);
        cands.clear();
        let mut areas: Vec<[f64; 4]> = Vec::with_capacity(4);
        match from {
            None => areas.push(bb),
            Some((old, _)) => {
                if bb[0] < old[0] {
                    areas.push([bb[0], bb[1], old[0], bb[3]]);
                }
                if bb[2] > old[2] {
                    areas.push([old[2], bb[1], bb[2], bb[3]]);
                }
                if bb[1] < old[1] {
                    areas.push([old[0], bb[1], old[2], old[1]]);
                }
                if bb[3] > old[3] {
                    areas.push([old[0], old[3], old[2], bb[3]]);
                }
            }
        }
        for a in &areas {
            let s = self.span(*a);
            if span_cells(s) > MAX_MASK_CELLS * MAX_MASK_CELLS {
                // a box over most of a page: every piece is a candidate
                cands.clear();
                cands.extend(0..self.pieces.len());
                break;
            }
            for gx in s[0]..=s[2] {
                for gy in s[1]..=s[3] {
                    cands.extend(self.grid.get(&(gx, gy)).map(|v| v.as_slice()).unwrap_or_default());
                }
            }
        }
        cands.extend(self.wide.iter().copied());
        if let Some((_, old_top)) = from {
            let lo = self.by_order.partition_point(|&i| self.pieces.get(i).is_some_and(|p| p.order <= old_top));
            let hi = self.by_order.partition_point(|&i| self.pieces.get(i).is_some_and(|p| p.order < top));
            cands.extend(self.by_order.get(lo..hi).unwrap_or_default());
        }
        let mut ok = true;
        for &pi in &cands {
            if self.checks_left == 0 {
                ok = false;
                break;
            }
            self.checks_left -= 1;
            let Some(mark) = self.mark.get_mut(pi) else { continue };
            if *mark == self.stamp {
                continue;
            }
            *mark = self.stamp;
            let Some(p) = self.pieces.get(pi) else { continue };
            if p.order >= top {
                continue;
            }
            if p.stroke.is_some() {
                let n = p.stroke.and_then(|si| self.strokes.get(si)).map_or(0, |s| s.pts.len());
                self.checks_left = self.checks_left.saturating_sub(n);
            }
            if !self.shows_in(p, bb) {
                continue;
            }
            // already checked under the smaller box
            if let Some((old, old_top)) = from
                && p.order < old_top
                && self.shows_in(p, old)
            {
                continue;
            }
            self.checks_left = self.checks_left.saturating_sub(members.len());
            let eps = 0.01;
            let covered = members.iter().filter_map(|&m| infos.get(m)).any(|m| {
                m.is_box
                    && m.order > p.order
                    && m.bb[0] <= p.bb[0] + eps
                    && m.bb[1] <= p.bb[1] + eps
                    && m.bb[2] >= p.bb[2] - eps
                    && m.bb[3] >= p.bb[3] - eps
            });
            if !covered {
                ok = false;
                break;
            }
        }
        self.candidates = cands;
        ok
    }
}

/// The segment `a`-`z` reaches into the open box `b` (Liang-Barsky clipping).
fn segment_meets_box(a: (f64, f64), z: (f64, f64), b: [f64; 4]) -> bool {
    let (dx, dy) = (z.0 - a.0, z.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, a.0 - b[0]), (dx, b[2] - a.0), (-dy, a.1 - b[1]), (dy, b[3] - a.1)] {
        if p == 0.0 {
            if q <= 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 >= t1 {
                return false;
            }
        }
    }
    true
}

/// The outline is one loop covering its box `bb` (a rectangle, up to rounding).
fn fills_its_box(loops: &[Vec<(f64, f64)>], bb: [f64; 4]) -> bool {
    let [only] = loops else { return false };
    let n = only.len();
    if n < 3 {
        return false;
    }
    let twice: f64 = only.iter().zip(only.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
    let box_area = (bb[2] - bb[0]) * (bb[3] - bb[1]);
    box_area > 0.0 && twice.abs() / 2.0 >= box_area * 0.98
}

// ---------------------------------------------------------------------------------------------
// Fix 5: Detect repeated symbol clusters and create blocks with attributes
// ---------------------------------------------------------------------------------------------

/// A group of entities at one location that appears multiple times on the sheet.
struct SymbolInstance {
    /// Center point.
    center: (f64, f64),
    /// Stroke indices that form this symbol.
    stroke_indices: Vec<usize>,
    /// Fill indices.
    fill_indices: Vec<usize>,
    /// Nearby text (potential attribute tag).
    nearby_text: Option<String>,
    nearby_text_idx: Option<usize>,
    /// Where the tag is printed (page coordinates) and its height (points): the TAG attribute
    /// goes there, so the tag stays where it was read and the circuit printed under it pairs.
    nearby_text_at: Option<((f64, f64), f64)>,
    /// The tag is lettering the OCR read from strokes: its index in the recovered texts.
    ocr_idx: Option<usize>,
    /// The device-type tag from nearby hidden text (e.g. "A", "G", "OS").
    device_type: Option<String>,
    /// Strokes its cluster took that the symbol step left loose where printed (not the
    /// symbol's: a leader, a copy's own lettering).
    released: Vec<usize>,
}

/// A short mark that may name the device beside it: real PDF text, or lettering the OCR read
/// from strokes.
struct TagAnchor<'a> {
    value: &'a str,
    at: (f64, f64),
    height: f64,
    /// Index in the page's texts (real text).
    text_idx: Option<usize>,
    /// Index in the recovered texts (OCR lettering).
    ocr_idx: Option<usize>,
}

/// Device-tag candidates among real texts: short marks (common on E-sheets: A, C, DH, E, EF,
/// G, J, L4, OS, REC, XA, etc.), hidden or visible.
fn is_device_tag(v: &str) -> bool {
    let t = v.trim();
    (1..=6).contains(&t.len())
        && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && t.chars().any(|c| c.is_ascii_alphabetic())
        // not a scale note or sheet number
        && !t.contains('=') && !t.contains('"') && !t.contains('\'')
}

/// Device marks the OCR read from strokes.  Stricter than real text, since a misread glyph
/// costs nothing to make: 1-3 capitals and up to 2 digits, never a lone I, O or X (a short
/// line, a circle or a crossing read as a letter).
fn is_ocr_device_tag(v: &str) -> bool {
    let t = v.trim();
    let letters = t.bytes().take_while(u8::is_ascii_uppercase).count();
    (1..=3).contains(&letters) && t.len() - letters <= 2 && t.bytes().skip(letters).all(|b| b.is_ascii_digit()) && !matches!(t, "I" | "O" | "X")
}

/// The words that are never a device tag, as rule data (`pdf_annotation_words.json`): dimension
/// and note words (`words`) and the units a number is dimensioned in (`units`), each list with
/// its `source`.
#[derive(serde::Deserialize, Default)]
struct AnnotationWords {
    words: WordList,
    units: WordList,
}

#[derive(serde::Deserialize, Default)]
struct WordList {
    words: Vec<String>,
}

fn annotation_words() -> &'static AnnotationWords {
    static WORDS: std::sync::OnceLock<AnnotationWords> = std::sync::OnceLock::new();
    // the shipped data is checked by a test; unreadable data anchors on every tag, as before
    WORDS.get_or_init(|| serde_json::from_str(include_str!("pdf_annotation_words.json")).unwrap_or_default())
}

/// Dimension and note lettering that looks like a tag but never is one: a note word (`EQ`, `TYP`,
/// `NIC`) or a number in a unit of measure (`12IN`, `300MM`). The symbol detector anchors on none
/// of it: the strokes round a dimension's `EQ` are its witness lines and the wall it measures,
/// which stay loose where printed (Q6607).
fn is_annotation_word(v: &str) -> bool {
    let t = v.trim();
    let w = annotation_words();
    if w.words.words.iter().any(|x| x.eq_ignore_ascii_case(t)) {
        return true;
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let unit = t.get(digits..).unwrap_or_default();
    digits > 0 && w.units.words.iter().any(|x| x.eq_ignore_ascii_case(unit))
}

/// A closed loop: a symbol's circle, box or triangle.
fn is_outline(s: &Stroke) -> bool {
    s.closed
        || s.pts.len() >= 4
            && match (s.pts.first(), s.pts.last()) {
                (Some(a), Some(b)) => (a.0 - b.0).hypot(a.1 - b.1) < 0.05,
                _ => false,
            }
}

/// Where a real text sits, sheet points (rotation ignored: tags and their neighbours read
/// left to right).
fn text_box(t: &TextOut) -> [f64; 4] {
    [t.at.0.min(t.end.0), t.at.1.min(t.end.1), t.at.0.max(t.end.0), t.at.1.max(t.end.1) + t.height]
}

/// Lettering the OCR read that stands alone, as a device mark does: no other text box within
/// one letter height of `boxes[i]`.  A letter the OCR split off a word sits right beside the
/// rest of it.
fn stands_alone(i: usize, height: f64, boxes: &[[f64; 4]]) -> bool {
    let Some(b) = boxes.get(i) else { return false };
    let gap = height.max(1.0);
    boxes.iter().enumerate().all(|(k, o)| k == i || !(o[0] <= b[2] + gap && o[2] >= b[0] - gap && o[1] <= b[3] + gap && o[3] >= b[1] - gap))
}

/// The readings of lettering that spell a tag a symbol took from the page's text, read from
/// strokes the symbol's cluster held and the symbol step left loose: the symbol's TAG attribute
/// prints that tag. A copy's own lettering is not shared by its type's other copies, so it
/// leaves the symbol's block (Q6636) and is read like any lettering; written as a text of its
/// own as well, the tag would stand twice, once loose (a door's tag in a corridor read as a
/// room's number).
fn tag_lettering_readings(groups: &[Vec<SymbolInstance>], texts: &[TextOut], readings: &[RecoveredText]) -> Vec<usize> {
    let tags: Vec<(&str, &[usize])> = groups
        .iter()
        .flatten()
        .filter(|inst| !inst.released.is_empty())
        .filter_map(|inst| Some((texts.get(inst.nearby_text_idx?)?.value.trim(), inst.released.as_slice())))
        .filter(|(v, _)| !v.is_empty())
        .collect();
    readings
        .iter()
        .enumerate()
        .filter(|(_, rt)| {
            let v = rt.value.trim();
            !rt.stroke_indices.is_empty()
                && tags.iter().any(|(tag, released)| tag.eq_ignore_ascii_case(v) && rt.stroke_indices.iter().all(|si| released.contains(si)))
        })
        .map(|(i, _)| i)
        .collect()
}

/// The strokes a symbol's cluster held and the symbol step left loose that lie on a hidden text:
/// a copy's own lettering (its circuit, its number: drawn differently at each copy, so in no
/// block), which that hidden text stands for. They go where the import puts all lettering a
/// hidden text confirms (its source layer, off), not loose on the plan as linework, where the
/// rooms and walls readers would take them for lines of the building (Q6636).
fn released_lettering(groups: &[Vec<SymbolInstance>], strokes: &[Stroke], texts: &[TextOut]) -> Vec<usize> {
    let cover = TextCover::hidden(texts);
    if cover.boxes.is_empty() {
        return Vec::new();
    }
    groups
        .iter()
        .flatten()
        .flat_map(|inst| inst.released.iter().copied())
        .filter(|&si| {
            strokes.get(si).and_then(|s| bbox(std::slice::from_ref(&s.pts))).is_some_and(|b| cover.covers(b[0], b[1]) && cover.covers(b[2], b[3]))
        })
        .collect()
}

/// Smallest and largest symbol on a sheet, in points.
fn symbol_size_range(sheet: (f64, f64)) -> (f64, f64) {
    let short = (sheet.0 * 72.0).min(sheet.1 * 72.0);
    (short * 0.002, short * 0.06)
}

/// Group symbol instances by device type (in tag order); each type with ≥2 instances becomes
/// one block per way it is drawn ([`split_by_shared_drawing`]): a block holds only what all its
/// copies share, so no copy's own strokes are erased and none are invented at another copy.
/// Each instance is first rid of the drawing round it its cluster took
/// ([`release_foreign_strokes`]).
fn group_symbols(instances: Vec<SymbolInstance>, strokes: &[Stroke], fills: &[Fill], doors: &HashSet<usize>) -> Vec<Vec<SymbolInstance>> {
    let mut groups: BTreeMap<String, Vec<SymbolInstance>> = BTreeMap::new();
    for inst in instances {
        let key = inst.device_type.clone().unwrap_or_else(|| "UNKNOWN".to_string());
        groups.entry(key).or_default().push(inst);
    }
    let mut out = Vec::new();
    let lines = LineRuns::new(strokes);
    for mut group in groups.into_values().filter(|g| g.len() >= 2) {
        release_doors(&mut group, doors);
        release_line_dashes(&mut group, strokes, &lines);
        release_foreign_strokes(&mut group, strokes);
        out.extend(split_by_shared_drawing(group, strokes, fills));
    }
    out
}

/// A tag's cluster can take the drawing round it: the frame and glazing of the window a window
/// tag marks, a leader or a wire leaving the symbol (Q6435, Q6636). The symbol is the outline its
/// instances share round the tag (its hexagon, circle or box: closed, about as wide as tall, no
/// smaller than the tag's letters, drawn alike in at least [`SHARED_STROKE_MIN`] of its type's
/// instances, or one in [`SHARED_STROKE_SHARE`] of them if more; beside it, a box drawn round the
/// tag's own letters counts too, though its width follows them) and what lies inside its reach: a
/// stroke more than [`FOREIGN_STROKE_OVER`] times that outline reaches beyond the symbol and is
/// never the symbol's, however many instances draw it alike (a leader drawn the same at every
/// copy of a typical view), and stays loose where printed. An instance sharing no such outline
/// keeps its cluster (a symbol drawn turned, a bare letter): [`split_by_shared_drawing`] still
/// keeps only what its copies share.
fn release_foreign_strokes(group: &mut [SymbolInstance], strokes: &[Stroke]) {
    let need = SHARED_STROKE_MIN.max(group.len().div_ceil(SHARED_STROKE_SHARE));
    let keys: Vec<Vec<Option<StrokeKey>>> =
        group.iter().map(|inst| inst.stroke_indices.iter().map(|&si| strokes.get(si).map(stroke_key)).collect()).collect();
    let mut count: HashMap<&StrokeKey, usize> = HashMap::new();
    for of_inst in &keys {
        let mut seen: HashSet<&StrokeKey> = HashSet::new();
        for k in of_inst.iter().flatten() {
            if seen.insert(k) {
                *count.entry(k).or_default() += 1;
            }
        }
    }
    let extent = |b: [f64; 4]| (b[2] - b[0]).max(b[3] - b[1]);
    for (inst, of_inst) in group.iter_mut().zip(&keys) {
        let Some((tag_at, letters)) = inst.nearby_text_at.filter(|t| t.1 > 0.0) else { continue };
        let shared: Vec<bool> = of_inst.iter().map(|k| k.as_ref().is_some_and(|k| count.get(k).copied().unwrap_or(0) >= need)).collect();
        // A box drawn round the tag's own letters is the outline round it even where no other
        // instance draws it alike: its width follows its lettering (a short label, a long one).
        let encloses_tag = |s: &Stroke| {
            let poly: Vec<Vec2> = s.pts.iter().map(|p| Vec2::new(p.0, p.1)).collect();
            [tag_at, (tag_at.0, tag_at.1 + letters / 2.0)].iter().any(|p| cadaddy_geom::point_in_polygon(&poly, Vec2::new(p.0, p.1)))
        };
        // The outlines round the tag (closed, about as wide as tall, no smaller than its letters),
        // by whether the instances share them.
        let outline = |(&si, sh): (&usize, &bool)| {
            let s = strokes.get(si).filter(|s| is_outline(s))?;
            let b = bbox(std::slice::from_ref(&s.pts))?;
            let (w, h) = (b[2] - b[0], b[3] - b[1]);
            (w.min(h) >= letters.max(OUTLINE_MIN_ASPECT * w.max(h))).then_some((s, *sh, extent(b)))
        };
        let outlines: Vec<(&Stroke, bool, f64)> = inst.stroke_indices.iter().zip(&shared).filter_map(outline).collect();
        let size = outlines.iter().filter(|o| o.1).map(|o| o.2).fold(0.0f64, f64::max);
        if size <= 0.0 {
            continue;
        }
        let size = outlines.iter().filter(|o| !o.1 && encloses_tag(o.0)).map(|o| o.2).fold(size, f64::max);
        let (kept, gone): (Vec<usize>, Vec<usize>) = inst.stroke_indices.iter().partition(|&&si| {
            strokes.get(si).and_then(|s| bbox(std::slice::from_ref(&s.pts))).is_none_or(|b| extent(b) <= FOREIGN_STROKE_OVER * size)
        });
        inst.stroke_indices = kept;
        inst.released.extend(gone);
    }
}

/// The page's straight strokes by the line they lie on (direction and offset, to
/// [`KEY_TOL_PT`]), each line's strokes as their spans along it: finds the strokes a line
/// drawn in pieces runs through end to end ([`LineRuns::continues_both_ways`]).
struct LineRuns {
    /// (direction bucket, offset bucket) → (start, end) along the line, sorted by start.
    by_line: HashMap<(i64, i64), Vec<(f64, f64)>>,
}

impl LineRuns {
    fn new(strokes: &[Stroke]) -> Self {
        let mut by_line: HashMap<(i64, i64), Vec<(f64, f64)>> = HashMap::new();
        for s in strokes {
            if let Some((key, span)) = Self::line_of(s) {
                by_line.entry(key).or_default().push(span);
            }
        }
        for spans in by_line.values_mut() {
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        LineRuns { by_line }
    }

    /// A straight open stroke's line (its direction, half a degree, and its offset from the
    /// page's origin square to it) and its span along that line.
    fn line_of(s: &Stroke) -> Option<((i64, i64), (f64, f64))> {
        let (&[a, b], false) = (s.pts.as_slice(), s.closed) else { return None };
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        if dx.hypot(dy) <= KEY_TOL_PT {
            return None;
        }
        // direction in [0°, 180°): a line read either way round is the same line
        let deg = dy.atan2(dx).to_degrees().rem_euclid(180.0);
        let dir = (deg * 2.0).round() as i64 % 360;
        let (sin, cos) = (f64::from(dir as i32) / 2.0).to_radians().sin_cos();
        let off = ((-sin * a.0 + cos * a.1) / KEY_TOL_PT).round() as i64;
        let (p, q) = (cos * a.0 + sin * a.1, cos * b.0 + sin * b.1);
        p.is_finite().then_some(((dir, off), (p.min(q), p.max(q))))
    }

    /// Whether `s` is one piece of a line drawn in pieces (a dash of a grid, centre or hidden
    /// line, a run of a wall face): another stroke on its line starts within its own length
    /// past its one end, and another ends within its own length before its other end.
    fn continues_both_ways(&self, s: &Stroke) -> bool {
        let Some(((dir, off), (lo, hi))) = Self::line_of(s) else { return false };
        let reach = hi - lo;
        let mut after = false;
        let mut before = false;
        for o in off - 1..=off + 1 {
            let Some(spans) = self.by_line.get(&(dir, o)) else { continue };
            // spans starting from just inside its end to its own length past it
            let from = spans.partition_point(|sp| sp.0 < hi - KEY_TOL_PT);
            after |= spans.get(from).is_some_and(|sp| sp.0 <= hi + reach);
            // spans ending from its own length before its start to just inside it, starting
            // before it (one search, capped: a line's spans don't overlap much)
            let to = spans.partition_point(|sp| sp.0 < lo);
            before |=
                spans.get(to.saturating_sub(MAX_LINE_LOOKBACK)..to).into_iter().flatten().any(|sp| sp.1 >= lo - reach && sp.1 <= lo + KEY_TOL_PT);
            if after && before {
                return true;
            }
        }
        false
    }
}

/// A symbol's cluster can take the swing and leaf of the door beside its tag (a receptacle's
/// circuit printed by a door): two copies by doors swung alike draw them alike, and a block of
/// them hides the door from the readers (no door built, the room open through its doorway). A
/// door's swing and leaf, as the reader finds them ([`door_swings_apart`]), are the door's and
/// stay loose where printed (Q6636).
fn release_doors(group: &mut [SymbolInstance], doors: &HashSet<usize>) {
    if doors.is_empty() {
        return;
    }
    for inst in group.iter_mut() {
        let (gone, kept): (Vec<usize>, Vec<usize>) = inst.stroke_indices.iter().partition(|si| doors.contains(si));
        inst.stroke_indices = kept;
        inst.released.extend(gone);
    }
}

/// A symbol's cluster can take the dashes of a line passing by it (the grid line a receptacle
/// on a column line sits on, a wall's centre line): every copy on such a line draws a dash
/// alike, and a block of them would carry the line's pieces into the model as the symbol's
/// drawing (a grid line's dashes, in a block, close a corridor into two rooms). A straight
/// stroke at least as long as the tag's letters that its line continues past both ends is
/// that line's, never the symbol's, and stays loose where printed (Q6636).
fn release_line_dashes(group: &mut [SymbolInstance], strokes: &[Stroke], lines: &LineRuns) {
    for inst in group.iter_mut() {
        let letters = inst.nearby_text_at.map_or(0.0, |t| t.1);
        let (gone, kept): (Vec<usize>, Vec<usize>) = inst.stroke_indices.iter().partition(|&&si| {
            strokes.get(si).is_some_and(|s| LineRuns::line_of(s).is_some_and(|(_, (lo, hi))| hi - lo >= letters) && lines.continues_both_ways(s))
        });
        inst.stroke_indices = kept;
        inst.released.extend(gone);
    }
}

/// One piece of a symbol's drawing: a stroke or a fill, its shape wherever it stands
/// ([`StrokeKey`]) and where it stands (the low corner of its box, points).
struct Piece {
    fill: bool,
    idx: usize,
    key: StrokeKey,
    at: (f64, f64),
}

fn pieces_of(inst: &SymbolInstance, strokes: &[Stroke], fills: &[Fill]) -> Vec<Piece> {
    let low = |b: [f64; 4]| (b[0], b[1]);
    let of_strokes = inst.stroke_indices.iter().filter_map(|&idx| {
        let s = strokes.get(idx)?;
        Some(Piece { fill: false, idx, key: stroke_key(s), at: low(bbox(std::slice::from_ref(&s.pts))?) })
    });
    let of_fills = inst.fill_indices.iter().filter_map(|&idx| {
        let f = fills.get(idx)?;
        Some(Piece { fill: true, idx, key: fill_key(f), at: low(bbox(&f.loops)?) })
    });
    of_strokes.chain(of_fills).collect()
}

/// A fill's shape wherever it stands, as [`stroke_key`] tells a stroke's: its loops' points in
/// order, each as an offset from the first.
fn fill_key(f: &Fill) -> StrokeKey {
    let mut first: Option<(f64, f64)> = None;
    let offsets: Vec<(i64, i64)> = f
        .loops
        .iter()
        .flatten()
        .take(MAX_KEY_POINTS)
        .map(|p| {
            let o = *first.get_or_insert(*p);
            (((p.0 - o.0) / KEY_TOL_PT).round() as i64, ((p.1 - o.1) / KEY_TOL_PT).round() as i64)
        })
        .collect();
    (true, f.loops.iter().map(Vec::len).sum(), offsets)
}

/// How `other` draws the pieces of `reference`: the move that lays the most of them on pieces
/// of the same shape (voted to [`KEY_TOL_PT`]), and for each piece of `reference` the piece of
/// `other` it lands on there (one each), if any. `None` when they share no shape.
fn match_pieces(reference: &[Piece], other: &[Piece]) -> Option<((f64, f64), Vec<Option<usize>>)> {
    let mut by_key: HashMap<(bool, &StrokeKey), Vec<usize>> = HashMap::new();
    for (k, p) in other.iter().enumerate() {
        by_key.entry((p.fill, &p.key)).or_default().push(k);
    }
    let cell = |d: (f64, f64)| ((d.0 / KEY_TOL_PT).round() as i64, (d.1 / KEY_TOL_PT).round() as i64);
    let mut votes: HashMap<(i64, i64), usize> = HashMap::new();
    let mut cast = 0usize;
    for r in reference {
        for &k in by_key.get(&(r.fill, &r.key)).into_iter().flatten().take(MAX_ALIKE_PIECES) {
            if let Some(o) = other.get(k) {
                *votes.entry(cell((o.at.0 - r.at.0, o.at.1 - r.at.1))).or_default() += 1;
                cast += 1;
            }
        }
        if cast >= MAX_PIECE_VOTES {
            break;
        }
    }
    // the move most pieces agree on; a tie goes to the smaller move (then the lower cell)
    let best =
        votes.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| (b.0.0.abs() + b.0.1.abs(), b.0).cmp(&(a.0.0.abs() + a.0.1.abs(), a.0))))?.0;
    let mv = (best.0 as f64 * KEY_TOL_PT, best.1 as f64 * KEY_TOL_PT);
    let mut used = vec![false; other.len()];
    let lands: Vec<Option<usize>> = reference
        .iter()
        .map(|r| {
            let k = by_key.get(&(r.fill, &r.key)).into_iter().flatten().copied().find(|&k| {
                !used.get(k).copied().unwrap_or(true)
                    && other.get(k).is_some_and(|o| (o.at.0 - r.at.0 - mv.0).abs() <= PIECE_TOL_PT && (o.at.1 - r.at.1 - mv.1).abs() <= PIECE_TOL_PT)
            })?;
            if let Some(u) = used.get_mut(k) {
                *u = true;
            }
            Some(k)
        })
        .collect();
    Some((mv, lands))
}

/// Split one device type's instances into blocks of copies drawn alike, each holding only the
/// pieces all its copies share (Q6636). A block drawn from one copy and stamped at every copy
/// erased each copy's own strokes (a leader, a tick) and invented the first copy's extras at all
/// the others. Here the reference copy is the one whose shapes most other copies draw; a copy
/// joins its block when it draws the reference's outline (its biggest piece another copy draws
/// too) and while they still share at least half the reference's pieces, laid the same way; each
/// copy's pieces outside what the block's copies all share leave its cluster and stay loose where
/// printed. Copies that join no block start the next, up to [`MAX_SYMBOL_VARIANTS`]; the rest
/// are blocks of their own. Each copy's centre is the centre of the block's drawing where that
/// copy draws it (a leader no longer pulls the device off its symbol).
fn split_by_shared_drawing(group: Vec<SymbolInstance>, strokes: &[Stroke], fills: &[Fill]) -> Vec<Vec<SymbolInstance>> {
    let mut out: Vec<Vec<SymbolInstance>> = Vec::new();
    let mut left: Vec<(SymbolInstance, Vec<Piece>)> = group
        .into_iter()
        .map(|inst| {
            let pieces = pieces_of(&inst, strokes, fills);
            (inst, pieces)
        })
        .collect();
    // how many of the type's copies draw each shape (anywhere in their clusters): what a copy
    // alone draws is the evidence a copy sharing its layout with none still has (Q6673)
    let mut drawn_by: HashMap<(bool, StrokeKey), usize> = HashMap::new();
    for (_, pieces) in &left {
        let mut seen: HashSet<(bool, &StrokeKey)> = HashSet::new();
        for p in pieces {
            if seen.insert((p.fill, &p.key)) {
                *drawn_by.entry((p.fill, p.key.clone())).or_default() += 1;
            }
        }
    }
    let mut rounds = 0usize;
    while !left.is_empty() {
        rounds += 1;
        if rounds > MAX_SYMBOL_VARIANTS || left.len() == 1 {
            for (inst, pieces) in left.drain(..) {
                out.push(vec![lone_symbol(inst, &pieces, &drawn_by, strokes, fills)]);
            }
            break;
        }
        // the reference: the copy whose shapes the most copies draw (the first of equals)
        let mut count: HashMap<(bool, &StrokeKey), usize> = HashMap::new();
        for (_, pieces) in &left {
            let mut seen: HashSet<(bool, &StrokeKey)> = HashSet::new();
            for p in pieces {
                if seen.insert((p.fill, &p.key)) {
                    *count.entry((p.fill, &p.key)).or_default() += 1;
                }
            }
        }
        let score = |pieces: &[Piece]| -> usize {
            let mut seen: HashSet<(bool, &StrokeKey)> = HashSet::new();
            // a shape only this copy draws counts nothing: a copy's extras never make it the reference
            pieces
                .iter()
                .filter(|p| seen.insert((p.fill, &p.key)))
                .map(|p| count.get(&(p.fill, &p.key)).copied().unwrap_or(0).saturating_sub(1))
                .sum()
        };
        let ri = left.iter().enumerate().fold((0usize, 0usize), |best, (i, (_, p))| {
            let s = score(p);
            if s > best.1 { (i, s) } else { best }
        });
        // its outline: the biggest piece another copy also draws (else its biggest)
        let size_of = |p: &Piece| -> f64 {
            let b = if p.fill {
                fills.get(p.idx).and_then(|f| bbox(&f.loops))
            } else {
                strokes.get(p.idx).and_then(|s| bbox(std::slice::from_ref(&s.pts)))
            };
            b.map_or(0.0, |b| (b[2] - b[0]).max(b[3] - b[1]))
        };
        let biggest = |shared_only: bool| {
            left.get(ri.0)
                .map(|l| l.1.as_slice())
                .unwrap_or_default()
                .iter()
                .enumerate()
                .filter(|(_, p)| !shared_only || count.get(&(p.fill, &p.key)).copied().unwrap_or(0) >= 2)
                .max_by(|a, b| size_of(a.1).total_cmp(&size_of(b.1)))
                .map(|(k, _)| k)
        };
        // a box drawn round the copy's own letters is its outline, though its width follows them
        // (Q6654): only copies drawing the same box share its block
        let outline = left.get(ri.0).and_then(|(inst, p)| tag_box_piece(inst, p, strokes)).or_else(|| biggest(true)).or_else(|| biggest(false));
        drop(count);
        let (reference, ref_pieces) = left.remove(ri.0);
        let need = ref_pieces.len().div_ceil(2).max(1);
        // every other copy: how it lays the reference's pieces, most pieces first
        let mut matched: Vec<(usize, (f64, f64), Vec<Option<usize>>)> =
            left.iter().enumerate().filter_map(|(i, (_, p))| match_pieces(&ref_pieces, p).map(|(mv, lands)| (i, mv, lands))).collect();
        matched.sort_by_key(|m| std::cmp::Reverse(m.2.iter().filter(|l| l.is_some()).count()));
        let mut core: Vec<bool> = vec![true; ref_pieces.len()];
        let mut members: Vec<(usize, (f64, f64), Vec<Option<usize>>)> = Vec::new();
        for (i, mv, lands) in matched {
            // a copy that doesn't draw the reference's outline is drawn another way
            if outline.is_some_and(|k| lands.get(k).is_none_or(Option::is_none)) {
                continue;
            }
            // and one whose own box round its letters the reference doesn't draw: the block
            // would leave its box out
            if left.get(i).and_then(|(inst, p)| tag_box_piece(inst, p, strokes)).is_some_and(|b| !lands.contains(&Some(b))) {
                continue;
            }
            let trial: Vec<bool> = core.iter().zip(&lands).map(|(c, l)| *c && l.is_some()).collect();
            if trial.iter().filter(|c| **c).count() >= need {
                core = trial;
                members.push((i, mv, lands));
            }
        }
        // no copy draws it the reference's way: it shares its drawing with none (Q6673)
        if members.is_empty() {
            out.push(vec![lone_symbol(reference, &ref_pieces, &drawn_by, strokes, fills)]);
            continue;
        }
        // the reference's centre: the middle of the shared drawing
        let shared_box = ref_pieces
            .iter()
            .zip(&core)
            .filter(|(_, c)| **c)
            .filter_map(|(p, _)| {
                if p.fill {
                    fills.get(p.idx).and_then(|f| bbox(&f.loops))
                } else {
                    strokes.get(p.idx).and_then(|s| bbox(std::slice::from_ref(&s.pts)))
                }
            })
            .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        let centre = shared_box.map_or(reference.center, |b| ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0));
        let ref_keep: Vec<usize> = (0..ref_pieces.len()).filter(|&k| core.get(k).copied().unwrap_or(false)).collect();
        let mut block = vec![keep_pieces(reference, &ref_pieces, &ref_keep, centre, strokes, fills)];
        // members leave `left` (from the back, so the indices hold), then go in order
        let mut taken: Vec<(usize, (f64, f64), Vec<usize>)> = members
            .into_iter()
            .map(|(i, _, lands)| {
                let keep: Vec<usize> = lands.iter().zip(&core).filter(|(_, c)| **c).filter_map(|(l, _)| *l).collect();
                // the move, measured on the pieces kept (not the vote's rounded cell)
                let mut sum = (0.0, 0.0);
                let mut n = 0.0;
                for (r, l) in ref_pieces.iter().zip(&lands).zip(&core).filter(|(_, c)| **c).map(|(rl, _)| rl) {
                    if let Some(o) = l.and_then(|k| left.get(i).and_then(|(_, p)| p.get(k))) {
                        sum = (sum.0 + o.at.0 - r.at.0, sum.1 + o.at.1 - r.at.1);
                        n += 1.0;
                    }
                }
                let mv = if n > 0.0 { (sum.0 / n, sum.1 / n) } else { (0.0, 0.0) };
                (i, mv, keep)
            })
            .collect();
        taken.sort_by_key(|t| std::cmp::Reverse(t.0));
        let mut joined: Vec<(usize, SymbolInstance)> = Vec::new();
        for (i, mv, keep) in taken {
            if i < left.len() {
                let (inst, pieces) = left.remove(i);
                joined.push((i, keep_pieces(inst, &pieces, &keep, (centre.0 + mv.0, centre.1 + mv.1), strokes, fills)));
            }
        }
        joined.sort_by_key(|j| j.0);
        block.extend(joined.into_iter().map(|j| j.1));
        out.push(block);
    }
    out
}

/// The piece of `inst` drawn round its own tag's letters (a closed stroke the tag's start or
/// middle lies inside, at least as tall as its letters): the box of a keynote or label, the
/// symbol's outline whatever its width (Q6654).
fn tag_box_piece(inst: &SymbolInstance, pieces: &[Piece], strokes: &[Stroke]) -> Option<usize> {
    let (tag_at, letters) = inst.nearby_text_at.filter(|t| t.1 > 0.0)?;
    pieces.iter().position(|p| {
        !p.fill
            && strokes.get(p.idx).filter(|s| is_outline(s)).is_some_and(|s| {
                let tall = bbox(std::slice::from_ref(&s.pts)).is_some_and(|b| (b[2] - b[0]).min(b[3] - b[1]) >= letters);
                let poly: Vec<Vec2> = s.pts.iter().map(|q| Vec2::new(q.0, q.1)).collect();
                tall && [tag_at, (tag_at.0, tag_at.1 + letters / 2.0)].iter().any(|q| cadaddy_geom::point_in_polygon(&poly, Vec2::new(q.0, q.1)))
            })
    })
}

/// A copy no other copy of its type draws alike: a block of its own, with no shared drawing to
/// tell its symbol by. Its cluster can hold whatever passes by its tag: a piece of the buried run
/// that feeds a site plan's pole light, a corner of the building's outline, the dots of a dotted
/// line. Kept in its block, that piece left the plan's linework: the run broke and the site step
/// lost the run, its poles fed by nothing (Q6673). Its symbol is measured by its
/// own outline: the box round its tag's letters, else the outline nearest the tag (closed, about
/// as wide as tall, no smaller than its letters), else a square [`LONE_SYMBOL_LETTERS`] letters
/// wide on the tag. A piece more than [`FOREIGN_STROKE_OVER`] times that size that no other copy
/// of its type draws (by shape, wherever it lies) reaches beyond the symbol: it is not the
/// symbol's and stays loose where printed, as for copies that share an outline
/// ([`release_foreign_strokes`]); a shape the type's other copies draw too (the line between a
/// mark and its circuit) stays the symbol's, as it was, and so does every smaller piece. None
/// left: the copy is its tag alone. A copy with no tag height to measure by keeps its cluster.
fn lone_symbol(
    mut inst: SymbolInstance,
    pieces: &[Piece],
    drawn_by: &HashMap<(bool, StrokeKey), usize>,
    strokes: &[Stroke],
    fills: &[Fill],
) -> SymbolInstance {
    let Some((tag_at, letters)) = inst.nearby_text_at.filter(|t| t.1.is_finite() && t.1 > 0.0) else {
        return keep_pieces(inst, pieces, &[], (0.0, 0.0), strokes, fills);
    };
    let box_of = |p: &Piece| {
        if p.fill { fills.get(p.idx).and_then(|f| bbox(&f.loops)) } else { strokes.get(p.idx).and_then(|s| bbox(std::slice::from_ref(&s.pts))) }
    };
    let extent = |b: [f64; 4]| (b[2] - b[0]).max(b[3] - b[1]);
    let gap_to_tag = |b: [f64; 4]| {
        let dx = (b[0] - tag_at.0).max(tag_at.0 - b[2]).max(0.0);
        let dy = (b[1] - tag_at.1).max(tag_at.1 - b[3]).max(0.0);
        dx.hypot(dy)
    };
    let round_tag = tag_box_piece(&inst, pieces, strokes).and_then(|k| pieces.get(k)).and_then(box_of);
    let nearest = || {
        pieces
            .iter()
            .filter(|p| !p.fill && strokes.get(p.idx).is_some_and(is_outline))
            .filter_map(box_of)
            .filter(|b| {
                let (w, h) = (b[2] - b[0], b[3] - b[1]);
                w.min(h) >= letters.max(OUTLINE_MIN_ASPECT * w.max(h))
            })
            .min_by(|a, b| gap_to_tag(*a).total_cmp(&gap_to_tag(*b)).then(extent(*a).total_cmp(&extent(*b))))
    };
    let symbol = round_tag.or_else(nearest).unwrap_or_else(|| {
        let half = LONE_SYMBOL_LETTERS * letters / 2.0;
        let c = (tag_at.0, tag_at.1 + letters / 2.0);
        [c.0 - half, c.1 - half, c.0 + half, c.1 + half]
    });
    let reach = FOREIGN_STROKE_OVER * extent(symbol);
    // a piece no bigger than the reach (what lies within the cluster's bounds is near it)
    let within = |b: [f64; 4]| extent(b) <= reach;
    // or a shape another copy of its type draws too (the line between a mark and its circuit,
    // drawn at every copy): the type's, as the copies' shared drawing is elsewhere
    let shared = |p: &Piece| drawn_by.get(&(p.fill, p.key.clone())).copied().unwrap_or(0) >= SHARED_STROKE_MIN;
    let keep: Vec<usize> = pieces.iter().enumerate().filter(|(_, p)| shared(p) || box_of(p).is_some_and(within)).map(|(k, _)| k).collect();
    if keep.len() == pieces.len() {
        return keep_pieces(inst, pieces, &[], (0.0, 0.0), strokes, fills);
    }
    let kept_box =
        keep.iter().filter_map(|&k| pieces.get(k)).filter_map(box_of).reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
    // What leaves is linework bigger than the symbol, never the copy's own lettering: it is not
    // `released` (that goes with the lettering a hidden text stands for, off), so a pipe or run
    // passing between two labels stays on the plan.
    let lettering = inst.released.len();
    let mut inst = match kept_box {
        Some(b) => keep_pieces(inst, pieces, &keep, ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0), strokes, fills),
        None => {
            inst.stroke_indices.clear();
            inst.fill_indices.clear();
            inst.center = ((symbol[0] + symbol[2]) / 2.0, (symbol[1] + symbol[3]) / 2.0);
            inst
        }
    };
    inst.released.truncate(lettering);
    inst
}

/// `inst` keeping only the pieces at `keep` (positions in `pieces`) and centred at `centre`; with
/// no `keep`, a block of its own: all its pieces, centred on their middle.
fn keep_pieces(mut inst: SymbolInstance, pieces: &[Piece], keep: &[usize], centre: (f64, f64), strokes: &[Stroke], fills: &[Fill]) -> SymbolInstance {
    if keep.is_empty() {
        let all = pieces
            .iter()
            .filter_map(|p| {
                if p.fill {
                    fills.get(p.idx).and_then(|f| bbox(&f.loops))
                } else {
                    strokes.get(p.idx).and_then(|s| bbox(std::slice::from_ref(&s.pts)))
                }
            })
            .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        if let Some(b) = all {
            inst.center = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        }
        return inst;
    }
    let kept: Vec<&Piece> = keep.iter().filter_map(|&k| pieces.get(k)).collect();
    let stroke_indices: Vec<usize> = kept.iter().filter(|p| !p.fill).map(|p| p.idx).collect();
    inst.released.extend(inst.stroke_indices.iter().filter(|si| !stroke_indices.contains(si)));
    inst.stroke_indices = stroke_indices;
    inst.fill_indices = kept.iter().filter(|p| p.fill).map(|p| p.idx).collect();
    inst.center = centre;
    inst
}

/// A stroke kept in a symbol is drawn alike in at least this many of its type's instances …
const SHARED_STROKE_MIN: usize = 2;
/// … and in one in this many of them (rounded up), if more.
const SHARED_STROKE_SHARE: usize = 4;
/// A stroke more than this many times the shared outline round the tag is not the symbol's.
const FOREIGN_STROKE_OVER: f64 = 2.0;
/// A copy that shares its drawing with no other and draws no outline round its tag is measured
/// as a symbol this many of its tag's letters wide (a circle or box round a mark or two).
const LONE_SYMBOL_LETTERS: f64 = 2.0;
/// The outline round a tag is at least this wide for its height (and the other way round).
const OUTLINE_MIN_ASPECT: f64 = 0.5;
/// Most points of a stroke its shape is told by.
const MAX_KEY_POINTS: usize = 64;
/// Strokes drawn alike match to this (points).
const KEY_TOL_PT: f64 = 0.5;
/// A copy's piece lies where the block draws it to this (points).
const PIECE_TOL_PT: f64 = 1.0;
/// Most pieces of one shape in a copy that vote on how it lies …
const MAX_ALIKE_PIECES: usize = 16;
/// … and most votes per copy.
const MAX_PIECE_VOTES: usize = 4096;
/// Most strokes before a line's piece that are looked at for one ending at its start.
const MAX_LINE_LOOKBACK: usize = 64;
/// Most blocks one device type is split into by how its copies are drawn; copies past them are
/// blocks of their own.
const MAX_SYMBOL_VARIANTS: usize = 64;

/// A stroke's shape wherever it stands: closed or not, its point count, and each point's offset
/// from its first, to [`KEY_TOL_PT`] (whichever way round reads first).
type StrokeKey = (bool, usize, Vec<(i64, i64)>);

fn stroke_key(s: &Stroke) -> StrokeKey {
    let offsets = |pts: &mut dyn Iterator<Item = &(f64, f64)>| -> Vec<(i64, i64)> {
        let mut first: Option<(f64, f64)> = None;
        pts.take(MAX_KEY_POINTS)
            .map(|p| {
                let o = *first.get_or_insert(*p);
                (((p.0 - o.0) / KEY_TOL_PT).round() as i64, ((p.1 - o.1) / KEY_TOL_PT).round() as i64)
            })
            .collect()
    };
    let fwd = offsets(&mut s.pts.iter());
    let back = offsets(&mut s.pts.iter().rev());
    (s.closed, s.pts.len(), fwd.min(back))
}

/// Find device symbols: for each tag anchor, the compact cluster of short strokes around it
/// (none of them in `excluded`: lettering, or symbols already found) is the symbol.
fn find_symbol_instances(
    strokes: &[Stroke],
    fills: &[Fill],
    anchors: &[TagAnchor],
    sheet: (f64, f64),
    excluded: &HashSet<usize>,
    need_outline: bool,
) -> Vec<SymbolInstance> {
    let (min_size, max_size) = symbol_size_range(sheet);

    // Build a spatial grid of short strokes not excluded
    let cell = max_size * 1.5;
    let mut stroke_grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, s) in strokes.iter().enumerate() {
        if excluded.contains(&i) {
            continue;
        }
        let seg_len: f64 = s.pts.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
        if seg_len > max_size * 3.0 {
            continue;
        }
        if let Some(b) = bbox(std::slice::from_ref(&s.pts)) {
            let gx = ((b[0] + b[2]) / 2.0 / cell).floor() as i64;
            let gy = ((b[1] + b[3]) / 2.0 / cell).floor() as i64;
            stroke_grid.entry((gx, gy)).or_default().push(i);
        }
    }
    // Fill grid
    let mut fill_grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, f) in fills.iter().enumerate() {
        if let Some(b) = bbox(&f.loops) {
            let gx = ((b[0] + b[2]) / 2.0 / cell).floor() as i64;
            let gy = ((b[1] + b[3]) / 2.0 / cell).floor() as i64;
            fill_grid.entry((gx, gy)).or_default().push(i);
        }
    }

    let mut used_strokes: HashSet<usize> = HashSet::new();
    let mut instances: Vec<SymbolInstance> = Vec::new();

    // For each device tag, find the compact stroke cluster around it
    for t in anchors {
        let v = t.value.trim();
        let tx = t.at.0;
        let ty = t.at.1;
        // a tag taller than the sheet is a damaged value, never a search radius
        if damaged_text_height(t.height, (sheet.0 * 72.0, sheet.1 * 72.0)) {
            continue;
        }
        let search_r = t.height.max(5.0) * 4.0; // search radius: ~4× the text height

        // find short strokes near this tag (the walk is bounded by the grid)
        let at_cell = |v: f64| (v / cell).floor() as i64;
        let lo = (at_cell(tx - search_r).saturating_sub(1), at_cell(ty - search_r).saturating_sub(1));
        let hi = (at_cell(tx + search_r).saturating_add(1), at_cell(ty + search_r).saturating_add(1));

        let mut nearby: Vec<usize> = Vec::new();
        for members in grid_window(&stroke_grid, lo, hi) {
            for &si in members {
                if used_strokes.contains(&si) {
                    continue;
                }
                let Some(s) = strokes.get(si) else { continue };
                if let Some(b) = bbox(std::slice::from_ref(&s.pts)) {
                    let sc = ((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
                    let dist = (sc.0 - tx).hypot(sc.1 - ty);
                    if dist < search_r {
                        nearby.push(si);
                    }
                }
            }
        }
        if nearby.len() < 2 {
            continue;
        }

        // flood-fill from the closest stroke to the tag to build a compact cluster
        nearby.sort_by(|&a, &b| {
            let ab = bbox(std::slice::from_ref(&strokes[a].pts)).unwrap_or([0.0; 4]);
            let bb = bbox(std::slice::from_ref(&strokes[b].pts)).unwrap_or([0.0; 4]);
            let da = ((ab[0] + ab[2]) / 2.0 - tx).hypot((ab[1] + ab[3]) / 2.0 - ty);
            let db = ((bb[0] + bb[2]) / 2.0 - tx).hypot((bb[1] + bb[3]) / 2.0 - ty);
            da.total_cmp(&db)
        });

        let seed = nearby[0];
        let seed_b = match bbox(std::slice::from_ref(&strokes[seed].pts)) {
            Some(b) => b,
            None => continue,
        };
        let mut cluster = vec![seed];
        let mut bounds = seed_b;
        let mut visited = HashSet::from([seed]);

        // greedily add nearby strokes that keep the cluster compact
        for &si in &nearby {
            if visited.contains(&si) {
                continue;
            }
            let Some(sb) = bbox(std::slice::from_ref(&strokes[si].pts)) else { continue };
            let trial = [bounds[0].min(sb[0]), bounds[1].min(sb[1]), bounds[2].max(sb[2]), bounds[3].max(sb[3])];
            let tw = trial[2] - trial[0];
            let th = trial[3] - trial[1];
            if tw <= max_size && th <= max_size {
                // check the stroke is close to the cluster
                let sc = ((sb[0] + sb[2]) / 2.0, (sb[1] + sb[3]) / 2.0);
                let cc = ((bounds[0] + bounds[2]) / 2.0, (bounds[1] + bounds[3]) / 2.0);
                if (sc.0 - cc.0).hypot(sc.1 - cc.1) < max_size {
                    visited.insert(si);
                    cluster.push(si);
                    bounds = trial;
                }
            }
        }

        let w = bounds[2] - bounds[0];
        let h = bounds[3] - bounds[1];
        if cluster.len() < 2 || w < min_size || h < min_size {
            continue;
        }
        // Leftover lettering is open strokes; a symbol drawn round a closed outline is not.
        if need_outline && !cluster.iter().filter_map(|&si| strokes.get(si)).any(is_outline) {
            continue;
        }

        // collect fills in the cluster area
        let center = ((bounds[0] + bounds[2]) / 2.0, (bounds[1] + bounds[3]) / 2.0);
        let cgx = (center.0 / cell).floor() as i64;
        let cgy = (center.1 / cell).floor() as i64;
        let mut cluster_fills = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(neighbors) = fill_grid.get(&(cgx.saturating_add(dx), cgy.saturating_add(dy))) {
                    for &fi in neighbors {
                        if let Some(fb) = bbox(&fills[fi].loops)
                            && fb[0] >= bounds[0] - 2.0
                            && fb[1] >= bounds[1] - 2.0
                            && fb[2] <= bounds[2] + 2.0
                            && fb[3] <= bounds[3] + 2.0
                        {
                            cluster_fills.push(fi);
                        }
                    }
                }
            }
        }

        // extract the device type from the tag text (first alphabetic chars)
        let dev_type: String = v.chars().filter(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_uppercase();

        for &si in &cluster {
            used_strokes.insert(si);
        }

        instances.push(SymbolInstance {
            released: Vec::new(),
            center,
            stroke_indices: cluster,
            fill_indices: cluster_fills,
            nearby_text: Some(v.to_string()),
            nearby_text_idx: t.text_idx,
            nearby_text_at: (t.at.0.is_finite() && t.at.1.is_finite() && t.height.is_finite() && t.height > 0.0).then_some((t.at, t.height)),
            ocr_idx: t.ocr_idx,
            device_type: if dev_type.is_empty() { None } else { Some(dev_type) },
        });
    }
    instances
}

// ---------------------------------------------------------------------------------------------
// The whole page
// ---------------------------------------------------------------------------------------------

/// Read page `opts.page` as a drawing.
pub fn read(bytes: &[u8], opts: &PdfOptions) -> Result<PdfImport> {
    read_as(bytes, fingerprint(bytes), opts)
}

/// [`read`] for a file whose [`fingerprint`] is `file_key`.
fn read_as(bytes: &[u8], file_key: u64, opts: &PdfOptions) -> Result<PdfImport> {
    let doc = load_cached_as(bytes, file_key)?;
    let pages = doc.get_pages();
    let page_total = u32::try_from(pages.len()).unwrap_or(u32::MAX);
    let page_id = *pages.get(&opts.page.max(1)).ok_or_else(|| err(format!("page {} doesn't exist (the file has {page_total})", opts.page)))?;
    let page = doc.get_dictionary(page_id).map_err(|e| err(e.to_string()))?;

    // the page box (inherited from parents if need be)
    let inherited = |key: &[u8]| -> Option<&Object> {
        let mut d = page;
        for _ in 0..32 {
            if let Some(o) = dict_get(&doc, d, key) {
                return Some(o);
            }
            d = dict_get(&doc, d, b"Parent")?.as_dict().ok()?;
        }
        None
    };
    let mbox = inherited(b"CropBox")
        .or_else(|| inherited(b"MediaBox"))
        .and_then(|o| o.as_array().ok())
        .map(|a| nums(a))
        .and_then(|v| <[f64; 4]>::try_from(v).ok())
        .unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let [bx0, by0, bx1, by1] = mbox;
    let (x0, y0) = (bx0.min(bx1), by0.min(by1));
    let (pw, ph) = ((bx1 - bx0).abs(), (by1 - by0).abs());
    let rotate = inherited(b"Rotate").and_then(num).map_or(0, |r| ((r as i64 % 360) + 360) % 360);

    // optional content group names
    let mut ocg_names = HashMap::new();
    if let Ok(cat) = doc.catalog()
        && let Some(Object::Dictionary(ocp)) = dict_get(&doc, cat, b"OCProperties")
        && let Some(Object::Array(list)) = dict_get(&doc, ocp, b"OCGs")
    {
        for o in list {
            if let Object::Reference(id) = o
                && let Ok(Object::Dictionary(g)) = doc.get_object(*id)
                && let Some(Object::String(name, _)) = dict_get(&doc, g, b"Name")
            {
                let name = decode_pdf_string(name);
                let name: String =
                    name.chars().filter(|c| !matches!(c, '<' | '>' | '/' | '\\' | '"' | ':' | ';' | '?' | '*' | '|' | ',' | '=' | '`')).collect();
                if !name.trim().is_empty() {
                    ocg_names.insert(*id, name.trim().to_string());
                }
            }
        }
    }

    let resources =
        dict_get(&doc, page, b"Resources").and_then(|o| o.as_dict().ok()).or_else(|| inherited(b"Resources").and_then(|o| o.as_dict().ok()));
    // The page's content streams in order. One that is missing or whose data doesn't decode is
    // counted: its drawing is not read (the raw bytes go through as the library's own
    // page-content reader would pass them).
    let content_ids = doc.get_page_contents(page_id);
    let mut unreadable_streams = 0usize;
    let mut content = Vec::new();
    for id in &content_ids {
        let Some(st) = doc.get_object(*id).ok().and_then(|o| o.as_stream().ok()) else {
            unreadable_streams += 1;
            continue;
        };
        // The library's decoder hands back what it got from damaged data as if it were whole; a
        // plain Flate stream is decoded strictly here so damage shows.
        let plain_flate = st.filters().is_ok_and(|f| f == [b"FlateDecode".as_slice()]) && st.dict.get(b"DecodeParms").is_err();
        let strict = plain_flate.then(|| miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&st.content, MAX_STREAM_BYTES));
        match strict {
            Some(Ok(data)) => content.extend_from_slice(&data),
            Some(Err(_)) | None => match st.decompressed_content_with_limit(MAX_STREAM_BYTES) {
                Ok(data) => {
                    unreadable_streams += usize::from(strict.is_some());
                    content.extend_from_slice(&data);
                }
                Err(_) => {
                    unreadable_streams += 1;
                    content.extend_from_slice(&st.content);
                }
            },
        }
        content.push(b'\n');
    }
    let mut it = Interp {
        doc: &doc,
        out: Out::default(),
        fonts: HashMap::new(),
        ocg_names: ocg_names.clone(),
        want_text: opts.text,
        want_images: opts.images,
        want_pictures: false,
        force_layer: None,
        piece_bytes: CONTENT_PIECE_BYTES,
    };
    // a page's pictures read before (the job imports each sheet once per stage) aren't decoded
    // and read again
    let read_pictures = opts.picture_text && opts.text && opts.recover_text;
    let picture_key: PictureKey = (file_key, bytes.len(), opts.page.max(1), opts.images);
    let pictures_read_before = if read_pictures { cached_pictures(&picture_key) } else { None };
    it.want_pictures = read_pictures && pictures_read_before.is_none();
    it.run(&content, resources, Gs::default(), 0);
    let mut markups = 0usize;
    if opts.markups {
        markups = it.annotations(page, mbox);
    }
    let out = it.out;
    if out.ops > MAX_OPS {
        return Err(err("the page is too complex (more than 20 million drawing operations)"));
    }

    // sheet points → displayed sheet inches (page rotation applied)
    let to_sheet = |x: f64, y: f64| -> (f64, f64) {
        let (x, y) = (x - x0, y - y0);
        let (x, y) = match rotate {
            90 => (y, pw - x),
            180 => (pw - x, ph - y),
            270 => (ph - y, x),
            _ => (x, y),
        };
        (x / 72.0, y / 72.0)
    };
    let sheet = if rotate == 90 || rotate == 270 { (ph / 72.0, pw / 72.0) } else { (pw / 72.0, ph / 72.0) };
    let rot_deg = match rotate {
        90 => -90.0,
        180 => 180.0,
        270 => 90.0,
        _ => 0.0,
    };

    // scale: the option, else the sheet's scale note (enhanced detection with title block
    // preference — Fix 1: detect per viewport/drawing title)
    // "DO NOT SCALE" sheets stay at sheet size (scale=1) but carry the scale and note in the
    // manifest for registration purposes (MUST 6)
    // Initial scale detection — may be overridden after SHX text recovery if a DO NOT SCALE
    // note only exists in stroked (hidden) text.
    let do_not_scale_visible = if opts.recover_text { has_do_not_scale_note(&out.texts) } else { false };
    let mut best_note = if opts.scale.is_some() || !opts.scale_notes {
        None
    } else if opts.recover_text {
        detect_scale_note(&out.texts, sheet)
    } else {
        // old algorithm: most common scale note (no title-block priority)
        let mut notes_count: HashMap<String, (f64, usize)> = HashMap::new();
        for t in &out.texts {
            let v = t.value.trim();
            let up = v.to_ascii_uppercase();
            if (up.contains('=') || up.starts_with("SCALE"))
                && (up.contains('\'') || up.contains('"') || up.contains(':'))
                && let Some(k) = parse_scale(v)
            {
                let e = notes_count.entry(v.trim_start_matches(|c: char| !c.is_ascii_digit()).to_string()).or_insert((k, 0));
                e.1 += 1;
            }
        }
        notes_count.into_iter().max_by(|a, b| a.1.1.cmp(&b.1.1).then(b.0.cmp(&a.0))).map(|(t, (k, _))| (k, t))
    };
    // MUST 5: E-sheets (electrical) always carry a "do not scale / refer to architectural"
    // general note, even when it's only in stroked text we can't read.  The sheet number in
    // the title block tells us: detect it early from visible text.
    let early_sheet_num = {
        let dummy_to_sheet = |x: f64, y: f64| -> (f64, f64) {
            let (x, y) = (x - x0, y - y0);
            let (x, y) = match rotate {
                90 => (y, pw - x),
                180 => (pw - x, ph - y),
                270 => (ph - y, x),
                _ => (x, y),
            };
            (x / 72.0, y / 72.0)
        };
        sheet_number(&out.texts, &dummy_to_sheet, sheet)
    };
    let is_e_sheet = if opts.recover_text {
        early_sheet_num.as_ref().is_some_and(|n| {
            let first = n.chars().next().unwrap_or(' ');
            first == 'E' || first == 'e'
        })
    } else {
        false
    };
    // E-sheets are DO NOT SCALE (reported either way); they stay sheet-size unless the caller
    // asked for an E sheet's scale note to be used (a sheet opened on its own).
    let e_sheet_drawn_to_note = is_e_sheet && !do_not_scale_visible && opts.e_sheet_at_note_scale && best_note.is_some();
    let do_not_scale = do_not_scale_visible || (is_e_sheet && !e_sheet_drawn_to_note);
    let (mut scale, mut scale_source) = match (opts.scale, &best_note) {
        (Some(k), _) if k.is_finite() && k > 0.0 => (k, "option".to_string()),
        (_, Some((k, note))) if e_sheet_drawn_to_note => {
            (*k, format!("scale note {note} (E sheet: DO NOT SCALE, locations approximate; register it to the architectural plans)"))
        }
        (_, Some((k, note))) if !do_not_scale => (*k, format!("scale note {note}")),
        (_, Some((k, note))) => {
            // DO NOT SCALE: keep scale=1 but record the note for registration
            (1.0, format!("DO NOT SCALE (detected {note}, scale {k}x — sheet kept at sheet size)"))
        }
        _ if do_not_scale => (1.0, "DO NOT SCALE (the sheet in inches)".to_string()),
        _ => (1.0, "none (the sheet in inches)".to_string()),
    };

    let mut stats: BTreeMap<String, usize> = BTreeMap::new();
    let mut notes = Vec::new();
    if unreadable_streams > 0 {
        notes.push(format!(
            "PDF: {unreadable_streams} of {} content streams on page {} could not be decoded (the file is damaged); the page may be empty or incomplete",
            content_ids.len(),
            opts.page.max(1)
        ));
    }

    // page-box clip: discard anything entirely outside the page (stray content that should not
    // contribute to the drawing extents, e.g. block defs with bad base points in the source PDF)
    let page_box = [x0, y0, x0 + pw, y0 + ph];
    let inside_page = |pts: &[(f64, f64)]| -> bool {
        let mut it = pts.iter();
        let Some(&(x, y)) = it.next() else { return false };
        let b = it.fold([x, y, x, y], |b, &(x, y)| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)]);
        b[2] >= page_box[0] && b[0] <= page_box[2] && b[3] >= page_box[1] && b[1] <= page_box[3]
    };

    // duplicates + page clip
    let mut seen: HashSet<(Vec<(i64, i64)>, Pen, Option<String>)> = HashSet::new();
    let mut strokes = Vec::new();
    for s in out.strokes {
        if opts.recover_text && !inside_page(&s.pts) {
            continue;
        }
        if seen.insert((key_pts(&s.pts), s.pen, s.layer.clone())) {
            strokes.push(s);
        } else {
            *stats.entry("duplicates removed".into()).or_default() += 1;
        }
    }
    let raw_strokes = strokes.len();
    let strokes = if opts.join {
        let apart = door_swings_apart(&strokes);
        if !apart.is_empty() {
            stats.insert("door swings and leaves not joined to other lines".into(), apart.len());
        }
        join(strokes, &apart)
    } else {
        strokes
    };
    if opts.join && strokes.len() < raw_strokes {
        stats.insert("pieces joined".into(), raw_strokes - strokes.len());
    }
    let mut fills = Vec::new();
    let mut masks: Vec<Fill> = Vec::new();
    for f in out.fills {
        // page clip: skip fills entirely outside the page box
        if opts.recover_text && !f.loops.iter().any(|l| inside_page(l)) {
            continue;
        }
        if !opts.white_fills && f.pen.rgb.iter().all(|c| *c >= 250) {
            if opts.masks {
                masks.push(f);
            } else {
                *stats.entry("white fills left out".into()).or_default() += 1;
            }
            continue;
        }
        let key = (f.loops.iter().flat_map(|l| key_pts(l)).collect::<Vec<_>>(), f.pen, f.layer.clone());
        if seen.insert(key) {
            fills.push(f);
        } else {
            *stats.entry("duplicates removed".into()).or_default() += 1;
        }
    }
    let merged = if opts.recover_text {
        let before = out.texts.len();
        let m = merge_texts(out.texts);
        if m.len() < before {
            stats.insert("text pieces joined".into(), before - m.len());
        }
        m
    } else {
        out.texts
    };
    let mut texts = Vec::new();
    let mut seen_text: HashSet<(String, i64, i64)> = HashSet::new();
    for t in merged {
        // page clip: skip text outside the page box (only when recover_text is on)
        if opts.recover_text
            && (t.at.0 < page_box[0] - 72.0 || t.at.0 > page_box[2] + 72.0 || t.at.1 < page_box[1] - 72.0 || t.at.1 > page_box[3] + 72.0)
        {
            continue;
        }
        if seen_text.insert((t.value.clone(), (t.at.0 * 10.0).round() as i64, (t.at.1 * 10.0).round() as i64)) {
            texts.push(t);
        } else {
            *stats.entry("duplicates removed".into()).or_default() += 1;
        }
    }

    // save original mask orders for the stitch function before reducing (the reduced masks have
    // different orders which would break the "between" check in stitching)
    let original_white: HashSet<usize> = masks.iter().map(|f| f.order).collect();

    // Reduce masks: merge overlapping/adjacent wipeouts into larger ones, and drop masks that
    // do not overlap any visible non-white content (they mask nothing the viewer can see).
    // Skip when recover_text is off — keep raw masks for pre-merge compatibility.
    if opts.recover_text {
        let masks_before = masks.len();
        let (reduced, capped) = reduce_masks(masks, &strokes, &fills, &texts, &out.images, sheet, page_box, MAX_MASK_PAIRS);
        masks = reduced;
        let masks_merged = masks_before.saturating_sub(masks.len());
        if masks_merged > 0 {
            stats.insert("masks merged/dropped".into(), masks_merged);
        }
        if capped {
            notes.push(format!(
                "PDF: page {} has too many overlapping white fills to merge them all; the rest stay as drawn (more wipeouts, same look)",
                opts.page.max(1)
            ));
        }
    }

    // tables printed as pictures, read before the images are cut to the page and stitched
    let reading: PictureReading = match pictures_read_before {
        Some(r) => r,
        None if read_pictures => {
            let source = if opts.images { &out.images } else { &out.pictures };
            let placed: Vec<crate::pdf_pictures::Placed> =
                source.iter().map(|im| crate::pdf_pictures::Placed { m: im.ctm.0, raster: &im.raster }).collect();
            let r = std::sync::Arc::new(crate::pdf_pictures::read(&placed));
            keep_pictures(picture_key, std::sync::Arc::clone(&r));
            r
        }
        None => std::sync::Arc::default(),
    };
    let (picture_texts, picture_report) = (&reading.0, &reading.1);
    // page clip images: discard raster pieces entirely outside the page box
    let clipped_images: Vec<ImageOut> = out
        .images
        .into_iter()
        .filter(|im| {
            let b = image_box(&im.ctm);
            b[2] >= page_box[0] && b[0] <= page_box[2] && b[3] >= page_box[1] && b[1] <= page_box[3]
        })
        .collect();
    let (images, stitched) = stitch(clipped_images, &original_white);
    if stitched > 0 {
        stats.insert("image pieces stitched".into(), stitched);
    }
    // MUST 4: second pass — spatial grouping of remaining raster tiles into composite images.
    // Many PDF producers tile an image into hundreds/thousands of small strips; the sequential
    // stitch catches runs but not spatially adjacent tiles that had other content between them.
    let images_before_spatial = images.len();
    let images = spatial_stitch(images);
    let spatial_stitched = images_before_spatial.saturating_sub(images.len());
    if spatial_stitched > 0 {
        stats.insert("raster tiles spatially merged".into(), spatial_stitched);
    }

    // Fix 2: detect grid lines for content-class layer assignment
    // Held against the page's own size: the strokes' points aren't turned yet.
    let grid_lines = if opts.recover_text { detect_grid_lines(&strokes, (pw / 72.0, ph / 72.0)) } else { HashSet::new() };
    if !grid_lines.is_empty() {
        stats.insert("grid lines detected".into(), grid_lines.len());
    }

    // Fix 3: recover SHX-stroked text, artifact fills, and repeated symbol clusters.
    // All three are text/symbol-oriented post-processing; skip when recover_text is off
    // (downstream geometry analysis that needs every stroke intact).
    let mut ocr_report = OcrReport::default();
    // The SHX OCR note's place in `notes` and its counts (texts, clusters, glyphs, where the strokes went).
    let mut ocr_note: Option<(usize, usize, usize, usize, String)> = None;
    // fills whose outlined lettering hidden text confirmed: kept on the SHX source layer (off)
    let mut outline_fills: HashSet<usize> = HashSet::new();
    let (
        recovered_texts,
        shx_stroke_indices,
        symbol_groups,
        symbol_stroke_indices,
        symbol_fill_indices,
        symbol_text_indices,
        symbol_ocr_indices,
        recovered_do_not_scale,
    ) = if opts.recover_text {
        // Primary: match invisible text (rendering mode 3) to nearby stroke clusters — 100%
        // accuracy.  Fallback: cluster short strokes and match to overlapping visible text —
        // lower accuracy but catches sheets without hidden text.
        let mut recovered_texts = recover_shx_from_hidden(&strokes, &texts, sheet);
        if recovered_texts.is_empty() {
            recovered_texts = recover_shx_fallback(&strokes, &texts, sheet);
            if !recovered_texts.is_empty() {
                stats.insert("SHX text (fallback) recovered".into(), recovered_texts.len());
            }
        }
        let mut shx_stroke_indices: HashSet<usize> = HashSet::new();
        for rt in &recovered_texts {
            shx_stroke_indices.extend(&rt.stroke_indices);
        }

        // Fix 4: filter artifact fills (large opaque fills not visible in the PDF render)
        let artifact_count = fills.len();
        fills.retain(|f| !is_artifact_fill(f, sheet, &texts, &strokes));
        let artifacts_removed = artifact_count - fills.len();
        if artifacts_removed > 0 {
            stats.insert("artifact fills removed".into(), artifacts_removed);
        }

        // Fix 5: detect repeated symbol clusters, first beside the page's real tag texts.
        // This runs before the OCR: the OCR reads the short lines inside a symbol (the bars of
        // a receptacle, the letter in a circle) as glyphs, and a symbol robbed of them is lost.
        // (Not the sheet's own number in its title block, nor any text far taller than the
        // page's lettering: a title-block cell round its sheet number was made a device symbol,
        // and the sheet lost its number.)
        let sheet_no = sheet_number_index(&texts, &to_sheet, sheet);
        let tall = MAX_TAG_HEIGHT_OVER_MEDIAN * median_text_height(&texts);
        let anchors: Vec<TagAnchor> = texts
            .iter()
            .enumerate()
            .filter(|(i, t)| {
                // A tag lettered in quotes (`"L2"`) is the mark inside them (Q6745); brackets are left
                // to the readers (a bracketed `(DX-1)` over its circuit is a mark, not a circuit).
                let v = unquoted(&t.value);
                is_device_tag(v) && !is_annotation_word(v) && Some(*i) != sheet_no && t.height <= tall
            })
            .map(|(i, t)| TagAnchor { value: unquoted(&t.value), at: t.at, height: t.height, text_idx: Some(i), ocr_idx: None })
            .collect();
        // the door swings and leaves on the page: a door's, never a symbol's
        let doors = door_swings_apart(&strokes);
        let found = group_symbols(find_symbol_instances(&strokes, &fills, &anchors, sheet, &shx_stroke_indices, false), &strokes, &fills, &doors);
        let mut instances: Vec<SymbolInstance> = found.into_iter().flatten().collect();
        let mut taken: HashSet<usize> = shx_stroke_indices.clone();
        for inst in &instances {
            taken.extend(&inst.stroke_indices);
        }

        // OCR pass: template-based glyph recognition for the strokes not yet claimed (by text
        // or symbols) and not lying on real text: on a sheet with hidden text, for the strokes
        // it doesn't cover; without hidden text, where the lettering is drawn as strokes (the
        // fallback stage recovered some of it, little real text on the page, or far more loose
        // glyph-sized strokes than real characters).  A page lettered in real text has nothing
        // to OCR: its short strokes are symbols and ticks, which the OCR would read as stray
        // letters.
        let mut excluded = taken.clone();
        excluded.extend(strokes_under_text(&strokes, &texts));
        // a Type3 font's drawn glyphs are lettering whatever the page: the outlined-lettering
        // reader below takes them
        excluded.extend(strokes.iter().enumerate().filter(|(_, s)| out.glyph_orders.contains(&s.order)).map(|(i, _)| i));
        let has_hidden_text = texts.iter().any(|t| t.layer.as_deref() == Some(HIDDEN_TEXT_LAYER));
        let has_shx_evidence = has_hidden_text || !recovered_texts.is_empty();
        let real_chars: usize = texts.iter().map(|t| t.value.trim().chars().count()).sum();
        let max_seg = ocr_max_seg(sheet);
        // Shapes repeated in a packed row (a hatch, a CMU course, a tile grid) are a pattern,
        // weighed as a group before any one is read as a glyph: never lettering, on any page.
        let candidates: Vec<(usize, [f64; 4])> =
            strokes.iter().enumerate().filter(|(i, _)| !excluded.contains(i)).filter_map(|(i, s)| Some((i, ocr_candidate(s, max_seg)?))).collect();
        let visible_chars: usize =
            texts.iter().filter(|t| t.layer.as_deref() != Some(HIDDEN_TEXT_LAYER)).map(|t| t.value.trim().chars().count()).sum();
        let text_lettered = !has_hidden_text && visible_chars >= OCR_CELLS_REAL_CHARS;
        let spaced = if text_lettered { PATTERN_SPACED * real_lettering_height(&texts) } else { 0.0 };
        let pattern = pattern_strokes(&strokes, &candidates, spaced);
        if !pattern.is_empty() {
            stats.insert("pattern strokes (hatch, block courses) not read as lettering".into(), pattern.len());
        }
        let loose = candidates.len().saturating_sub(pattern.len());
        excluded.extend(pattern.iter().copied());
        let lettering_is_strokes = texts.len() < OCR_REAL_TEXT_LIMIT || loose >= real_chars.saturating_mul(OCR_STROKES_PER_CHAR);
        // A page lettered in strokes: no real text on it beyond a few labels. Its tables are
        // read cell by cell, and its sure readings are its tags. A page lettered in real text
        // has its tables and tags in that text: the strokes left in its cells are symbols (a
        // legend's), and what the OCR reads off its linework is no tag.
        let stroke_lettered = visible_chars < OCR_CELLS_REAL_CHARS;
        // On a page lettered in strokes (no hidden text to confirm the readings; little real
        // text, or far less than the OCR reads), the readings are matched to the words the set
        // prints (Q6905): the rule data's, the page's own text, the set's other pages' and the
        // caller's. A page lettered in text keeps every reading as read.
        let make_lexicon = || {
            let set = set_words(bytes, &doc);
            crate::pdf_lexicon::Lexicon::new(texts.iter().map(|t| t.value.as_str()))
                .with_set(opts.ocr_words.iter().chain(set.iter()).map(String::as_str))
        };
        let mut lexicon = (!has_hidden_text && stroke_lettered).then(make_lexicon);
        if has_shx_evidence || lettering_is_strokes {
            let stroke_tables = stroke_lettered || (opts.table_cells && loose >= visible_chars.saturating_mul(OCR_CELLS_STROKES_PER_CHAR));
            let (ocr_texts, mut report) = recover_shx_ocr(&strokes, sheet, &excluded, &HashMap::new(), stroke_tables);
            // What the PDF's hidden text says is written where the OCR read takes that string;
            // a circle and a reading under the confidence floor aren't inserted (their strokes
            // stay linework).
            let Settled { kept: mut ocr_texts, from_hidden, circles, weak, outsized, tiny, lone, patterned } =
                settle_ocr(ocr_texts, &texts, &strokes, &pattern, &mut recovered_texts);
            let read_chars: usize = ocr_texts.iter().filter(|t| !t.review).map(|t| t.value.trim().chars().count()).sum();
            if lexicon.is_none() && !has_hidden_text && read_chars >= OCR_LEXICON_SHARE.saturating_mul(visible_chars) {
                lexicon = Some(make_lexicon());
            }
            if let Some(lex) = &mut lexicon {
                lex.note_sizes(ocr_texts.iter().map(|t| t.value.as_str()));
                report.lexicon += apply_lexicon(&mut ocr_texts, lex, OCR_CELL_LOW_CONFIDENCE);
                report.lexicon += apply_mark_columns(&mut ocr_texts, lex);
            }
            if tiny > 0 {
                stats.insert("SHX OCR readings far smaller than the page's text left as linework".into(), tiny);
            }
            if patterned > 0 {
                stats.insert("SHX OCR readings repeated at an even step (a pattern) left as linework".into(), patterned);
            }
            if lone > 0 {
                stats.insert("SHX OCR lone glyphs on a page lettered in text kept for review".into(), lone);
            }
            if outsized > 0 {
                stats.insert("SHX OCR readings far taller than the page's text left as linework".into(), outsized);
            }
            if from_hidden > 0 {
                stats.insert("SHX OCR readings replaced by the hidden text there".into(), from_hidden);
            }
            if circles > 0 {
                stats.insert("SHX OCR circles not read as O".into(), circles);
            }
            if weak > 0 {
                stats.insert("SHX OCR readings under the confidence floor dropped".into(), weak);
            }
            if report.clusters > 0 {
                stats.insert("SHX OCR glyph clusters".into(), report.clusters);
                stats.insert("SHX OCR glyphs matched".into(), report.glyphs);
                stats.insert("SHX OCR lone glyphs dropped".into(), report.noise_dropped);
                if report.cells > 0 {
                    stats.insert("SHX OCR table cell entries".into(), report.cells);
                    stats.insert("SHX OCR table cell entries unsure".into(), report.cells_low);
                }
                if report.turned > 0 {
                    stats.insert("SHX OCR turned texts".into(), report.turned);
                }
            }
            if !ocr_texts.is_empty() {
                stats.insert("SHX text (OCR) recovered".into(), ocr_texts.len());
                let strokes_went = if has_hidden_text {
                    format!("their strokes are kept on layer {SHX_SOURCE_LAYER} (off)")
                } else {
                    format!("no hidden text confirms them, so their strokes stay linework and the texts use style {OCR_TEXT_STYLE}")
                };
                // The mean confidence is that of the words the import keeps, known once they are
                // placed below: the note takes its place now and is written then.
                ocr_note = Some((notes.len(), ocr_texts.len(), report.clusters, report.glyphs, strokes_went));
                for rt in &ocr_texts {
                    taken.extend(&rt.stroke_indices);
                }
                // Then beside the device marks that exist only as stroked lettering (no text
                // object at all): standing alone, away from the symbols already found, and
                // only round a closed outline.
                let (_, max_size) = symbol_size_range(sheet);
                let base = recovered_texts.len();
                // Every text's box: the page's texts, then the recovered ones, then the OCR's.
                let mut boxes: Vec<[f64; 4]> = texts.iter().map(text_box).collect();
                for rt in recovered_texts.iter().chain(&ocr_texts) {
                    let own: Vec<Vec<(f64, f64)>> = rt.stroke_indices.iter().filter_map(|&si| strokes.get(si)).map(|s| s.pts.clone()).collect();
                    boxes.push(bbox(&own).unwrap_or([f64::NAN; 4]));
                }
                let first_ocr = texts.len() + base;
                // On a page lettered in strokes alone (no hidden text, little real text) the OCR's
                // sure readings are the page's tags, as real text's are: a circuit beside its
                // receptacle (`P1-2`) stands among the device's other notes.
                let stroke_page = !has_hidden_text && stroke_lettered;
                // a page lettered in its text layer: its lone glyphs are for review ([`settle_ocr`])
                let text_page = text_lettered;
                let anchors: Vec<TagAnchor> = ocr_texts
                    .iter()
                    .enumerate()
                    .filter(|(i, rt)| {
                        let v = unquoted(&rt.value);
                        // on a page lettered in real text, a reading kept for review is no tag
                        let for_review = rt.review && text_page;
                        !for_review
                            && !is_annotation_word(v)
                            && ((is_ocr_device_tag(v) && stands_alone(first_ocr + i, rt.height, &boxes))
                                || (stroke_page && !rt.in_cell && rt.confidence.unwrap_or(0.0) >= OCR_TAG_CONFIDENCE && is_device_tag(v)))
                    })
                    .filter(|(_, rt)| !instances.iter().any(|inst| (inst.center.0 - rt.at.0).hypot(inst.center.1 - rt.at.1) < max_size))
                    .map(|(i, rt)| TagAnchor { value: unquoted(&rt.value), at: rt.at, height: rt.height, text_idx: None, ocr_idx: Some(base + i) })
                    .collect();
                let more = find_symbol_instances(&strokes, &fills, &anchors, sheet, &taken, true);
                if !more.is_empty() {
                    stats.insert("symbols tagged by stroked lettering".into(), more.len());
                }
                instances.extend(more);
                // Without hidden text to confirm them, the OCR's words are added but their
                // strokes stay linework: a misread wall corner, jamb or duct tick must not leave
                // the plan (walls, duct and pipe chains read those strokes).  The symbols found
                // above already kept their own lines away from the OCR.  Their style marks them
                // as unconfirmed, so duct tags don't come from them.
                if !has_hidden_text {
                    for t in &mut ocr_texts {
                        t.stroke_indices.clear();
                        t.unconfirmed = true;
                    }
                }
                // The same for each reading no hidden string confirms on a page that has them.
                for t in ocr_texts.iter_mut().filter(|t| t.strokes_stay) {
                    t.stroke_indices.clear();
                }
                recovered_texts.extend(ocr_texts);
            }
            ocr_report = report;
        }
        // Lettering drawn as shapes: filled glyph outlines and Type3 glyph procedures.
        let taken_fills: HashSet<usize> = instances.iter().flat_map(|inst| inst.fill_indices.iter().copied()).collect();
        let outlined =
            recover_outlined_lettering(&strokes, &fills, &texts, sheet, &out.glyph_orders, &taken, &taken_fills, &recovered_texts, lexicon.as_ref());
        ocr_report.lexicon += outlined.lexicon;
        if ocr_report.lexicon > 0 {
            stats.insert("OCR readings matched to the set's words".into(), ocr_report.lexicon);
        }
        if outlined.shapes > 0 {
            stats.insert("outlined lettering glyph shapes".into(), outlined.shapes);
        }
        if outlined.weak > 0 {
            stats.insert("outlined lettering readings under the confidence floor dropped".into(), outlined.weak);
        }
        if outlined.plain > 0 {
            stats.insert("outlined lettering lone glyphs and bar shapes dropped".into(), outlined.plain);
        }
        if outlined.capped {
            notes.push(format!(
                "outlined lettering: more than {MAX_OUTLINE_GLYPHS} glyph-sized outline pieces not under real text; the rest were not read"
            ));
        }
        if !outlined.texts.is_empty() {
            let confirmed = outlined.texts.iter().filter(|t| !t.unconfirmed).count();
            stats.insert("outlined lettering texts recovered".into(), outlined.texts.len());
            notes.push(format!(
                "outlined lettering: {} text(s) read from {} glyph shape(s) drawn as outlines or Type3 glyphs ({confirmed} confirmed by hidden text; the rest use style {OCR_TEXT_STYLE} and their shapes stay drawn)",
                outlined.texts.len(),
                outlined.shapes
            ));
            outline_fills.extend(outlined.fills);
            recovered_texts.extend(outlined.texts);
        }
        for rt in &recovered_texts {
            shx_stroke_indices.extend(&rt.stroke_indices);
        }
        if !recovered_texts.is_empty() {
            stats.insert("SHX text clusters recovered".into(), recovered_texts.len());
        }
        // A scale note drawn as lettering (strokes or outlines) is the sheet's scale when its
        // text gave none: the lettering is read from the same shapes the sheet prints.
        if opts.scale.is_none() && opts.scale_notes && best_note.is_none() {
            let mut readings: Vec<NoteText> = recovered_texts.iter().map(NoteText::of_reading).collect();
            unmarked_real_lengths(&mut readings);
            let page: Vec<NoteText> = texts.iter().map(NoteText::of_text).collect();
            if let Some((k, note)) = detect_scale_note_in(&readings, &page, sheet) {
                let e_sheet_drawn = is_e_sheet && !do_not_scale_visible && opts.e_sheet_at_note_scale;
                if do_not_scale && !e_sheet_drawn {
                    scale_source = format!("DO NOT SCALE (detected {note} in lettering read from its shapes, scale {k}x — sheet kept at sheet size)");
                } else {
                    scale = k;
                    scale_source = if e_sheet_drawn {
                        format!(
                            "scale note {note} (read from lettering drawn as shapes; E sheet: DO NOT SCALE, locations approximate; register it to the architectural plans)"
                        )
                    } else {
                        format!("scale note {note} (read from lettering drawn as shapes)")
                    };
                }
                notes.push(format!("scale note {note} read from lettering drawn as strokes or outlines (scale {k}x)"));
                best_note = Some((k, note));
            }
        }
        // Also check recovered text for DO NOT SCALE (MUST 5): the note may only exist in
        // SHX-stroked form, not as real PDF text.
        let recovered_do_not_scale = recovered_texts.iter().any(|rt| {
            let up = rt.value.trim().to_ascii_uppercase();
            up.contains("DO NOT SCALE") || up.contains("NOT TO SCALE")
        });

        // MUST 5: if DO NOT SCALE was found in recovered SHX text but not in visible text, and
        // the scale was set from a scale note, override back to 1.0 (sheet size).
        if recovered_do_not_scale && !do_not_scale_visible && scale > 1.0 {
            let old_scale = scale;
            scale = 1.0;
            scale_source = format!("DO NOT SCALE (recovered from SHX text; detected scale {old_scale}x from note — sheet kept at sheet size)");
            notes.push(format!("DO NOT SCALE note found in recovered SHX text — overriding scale {old_scale}x → 1.0"));
        }

        let symbol_groups = group_symbols(instances, &strokes, &fills, &doors);
        let mut symbol_stroke_indices: HashSet<usize> = HashSet::new();
        let mut symbol_fill_indices: HashSet<usize> = HashSet::new();
        let mut symbol_text_indices: HashSet<usize> = HashSet::new();
        let mut symbol_ocr_indices: HashSet<usize> = HashSet::new();
        let total_symbols: usize = symbol_groups.iter().map(|g| g.len()).sum();
        for group in &symbol_groups {
            for inst in group {
                symbol_stroke_indices.extend(&inst.stroke_indices);
                symbol_fill_indices.extend(&inst.fill_indices);
                symbol_text_indices.extend(inst.nearby_text_idx);
                symbol_ocr_indices.extend(inst.ocr_idx);
            }
        }
        // the lettering of a tag a symbol took from the page's text is that TAG too
        symbol_ocr_indices.extend(tag_lettering_readings(&symbol_groups, &texts, &recovered_texts));
        shx_stroke_indices.extend(released_lettering(&symbol_groups, &strokes, &texts).into_iter().filter(|si| !symbol_stroke_indices.contains(si)));
        if total_symbols > 0 {
            stats.insert("symbol instances detected".into(), total_symbols);
            stats.insert("symbol types".into(), symbol_groups.len());
        }
        (
            recovered_texts,
            shx_stroke_indices,
            symbol_groups,
            symbol_stroke_indices,
            symbol_fill_indices,
            symbol_text_indices,
            symbol_ocr_indices,
            recovered_do_not_scale,
        )
    } else {
        (Vec::new(), HashSet::new(), Vec::new(), HashSet::new(), HashSet::new(), HashSet::new(), HashSet::new(), false)
    };

    // A sheet whose scale note can't be read is scaled from its dimension strings; one left
    // at paper size says so (a plan at paper size can't be measured).
    if opts.recover_text && opts.scale.is_none() && best_note.is_none() && !do_not_scale && !recovered_do_not_scale {
        let all: Vec<NoteText> = texts.iter().map(NoteText::of_text).chain(recovered_texts.iter().map(NoteText::of_reading)).collect();
        match scale_from_dimensions(&all, &strokes) {
            Some(ds) => {
                let named = ds.named.as_deref().map_or_else(String::new, |n| format!(" ({n})"));
                scale = ds.scale;
                scale_source = format!("dimension strings: {} of {} measured agree on {}x{named}; no scale note read", ds.agree, ds.measured, ds.scale);
                notes.push(format!(
                    "scale {}x{named} measured from {} of {} dimension strings (each string's length over the line it is written along); no scale note was read",
                    ds.scale, ds.agree, ds.measured
                ));
            }
            None => notes.push(
                "scale not read: no scale note and no dimension strings that agree; the sheet stays at paper size (a plan at paper size is a finding: give the scale)".to_string(),
            ),
        }
    }

    // the drawing
    let mut d = Drawing::new_imperial();
    d.header.set_i64("INSUNITS", 1);
    // masks and images show without a frame, as on the sheet
    d.header.set_i64("WIPEOUTFRAME", 0);
    d.header.set_i64("IMAGEFRAME", 0);
    if scale >= 12.0 {
        d.header.set_i64("LUNITS", 4); // architectural
    }
    // What the user adds is sized for the sheet's scale: dimensions (DIMSCALE), annotative
    // objects and symbols (CANNOSCALE, when the list has the scale), text (3/32" on the sheet).
    if scale.is_finite() && scale > 1.0 {
        d.header.set_f64("DIMSCALE", scale);
        d.header.set_f64("TEXTSIZE", 0.09375 * scale);
        if let Some(name) = d.anno_scale_or_ratio(&format!("1:{scale}")).map(|sc| sc.name.clone()) {
            d.header.set_str("CANNOSCALE", &name);
        }
    }
    let use_ocg = opts.layers == LayerMode::Pdf && !ocg_names.is_empty();
    let mode = if opts.layers == LayerMode::Content {
        LayerMode::Content
    } else if use_ocg {
        LayerMode::Pdf
    } else if opts.layers == LayerMode::Object {
        LayerMode::Object
    } else if opts.layers == LayerMode::Pen {
        LayerMode::Pen
    } else {
        // Pdf mode without OCGs: fall back to Content (classifies strokes into E-GRID,
        // A-WALL, TEXT, E-DEVICE, TITLEBLOCK, HATCH, ANNO, PDF-GEOMETRY) — more useful
        // than pen-based layers for construction-drawing PDFs.
        LayerMode::Content
    };
    let mut layer_set: BTreeMap<String, (Color, Lineweight)> = BTreeMap::new();
    // black and near-black greys (up to about 15%) are colour 7: white on a dark screen, black on
    // paper. As true colours they vanish on the dark model space (10% grey hatch lines did).
    let color_of = |rgb: [u8; 3]| -> Color {
        let (hi, lo) = (rgb.iter().copied().max().unwrap_or(0), rgb.iter().copied().min().unwrap_or(0));
        if hi <= 38 && hi - lo <= 8 { Color::Index(7) } else { Color::True(Rgb(rgb[0], rgb[1], rgb[2])) }
    };
    let pen_name = |rgb: [u8; 3]| -> String {
        if rgb[0] == rgb[1] && rgb[1] == rgb[2] {
            match rgb[0] {
                0 => "BLACK".into(),
                255 => "WHITE".into(),
                g => format!("GRAY{}", (u32::from(g) * 100 + 127) / 255),
            }
        } else {
            match rgb {
                [255, 0, 0] => "RED".into(),
                [0, 255, 0] => "GREEN".into(),
                [0, 0, 255] => "BLUE".into(),
                [255, 255, 0] => "YELLOW".into(),
                [0, 255, 255] => "CYAN".into(),
                [255, 0, 255] => "MAGENTA".into(),
                [r, g, b] => format!("{r:02X}{g:02X}{b:02X}"),
            }
        }
    };
    let mut place = |kind: &str, pen: Pen, layer: &Option<String>| -> (String, Color, Lineweight) {
        let lw = Lineweight::Mm100(pen.lw);
        let color = color_of(pen.rgb);
        if layer.as_deref() == Some(MARKUP_LAYER) {
            layer_set.entry(MARKUP_LAYER.into()).or_insert((Color::Index(2), Lineweight::Default));
            return (MARKUP_LAYER.into(), color, if kind == "line" { lw } else { Lineweight::ByLayer });
        }
        if layer.as_deref() == Some(HIDDEN_TEXT_LAYER) {
            layer_set.entry(HIDDEN_TEXT_LAYER.into()).or_insert((Color::Index(8), Lineweight::Default));
            return (HIDDEN_TEXT_LAYER.into(), Color::ByLayer, Lineweight::ByLayer);
        }
        if kind == "shx_source" {
            layer_set.entry(SHX_SOURCE_LAYER.into()).or_insert((Color::Index(8), Lineweight::Default));
            return (SHX_SOURCE_LAYER.into(), color, lw);
        }
        if kind == "picture_text" {
            layer_set.entry(crate::pdf_pictures::PICTURE_TEXT_LAYER.into()).or_insert((Color::Index(8), Lineweight::Default));
            return (crate::pdf_pictures::PICTURE_TEXT_LAYER.into(), Color::ByLayer, Lineweight::ByLayer);
        }
        if kind == "ocr_review" {
            layer_set.entry(OCR_REVIEW_LAYER.into()).or_insert((Color::Index(8), Lineweight::Default));
            return (OCR_REVIEW_LAYER.into(), color, lw);
        }
        match mode {
            LayerMode::Pdf => {
                let name = layer.clone().unwrap_or_else(|| "0".into());
                layer_set.entry(name.clone()).or_insert((Color::Index(7), Lineweight::Default));
                (name, color, if kind == "line" { lw } else { Lineweight::ByLayer })
            }
            LayerMode::Object => {
                let name = match kind {
                    "fill" | "mask" => "PDF_Solid Fills",
                    "text" => "PDF_Text",
                    "image" => "PDF_Images",
                    _ => "PDF_Geometry",
                }
                .to_string();
                layer_set.entry(name.clone()).or_insert((Color::Index(7), Lineweight::Default));
                (name, color, if kind == "line" { lw } else { Lineweight::ByLayer })
            }
            LayerMode::Pen => {
                if kind == "mask" {
                    layer_set.entry(MASK_LAYER.into()).or_insert((Color::Index(7), Lineweight::Default));
                    return (MASK_LAYER.into(), Color::ByLayer, Lineweight::ByLayer);
                }
                if kind == "image" {
                    layer_set.entry("PDF-IMAGES".into()).or_insert((Color::Index(7), Lineweight::Default));
                    return ("PDF-IMAGES".into(), Color::ByLayer, Lineweight::ByLayer);
                }
                let name = match kind {
                    "fill" => format!("PDF-FILL-{}", pen_name(pen.rgb)),
                    "text" => format!("PDF-TEXT-{}", pen_name(pen.rgb)),
                    _ => format!("PDF-{}-{:.2}", pen_name(pen.rgb), f64::from(pen.lw) / 100.0),
                };
                layer_set.entry(name.clone()).or_insert((color, if kind == "line" { lw } else { Lineweight::Default }));
                (name, Color::ByLayer, Lineweight::ByLayer)
            }
            LayerMode::Content => {
                let name = match kind {
                    "mask" => MASK_LAYER,
                    "image" => "PDF-IMAGES",
                    "text" | "shx_text" => content_class_layer(ContentClass::Text),
                    "fill" => content_class_layer(ContentClass::Hatch),
                    "grid" => content_class_layer(ContentClass::Grid),
                    "wall" => content_class_layer(ContentClass::Wall),
                    "symbol" => content_class_layer(ContentClass::Symbol),
                    "titleblock" => content_class_layer(ContentClass::TitleBlock),
                    "anno" => content_class_layer(ContentClass::Anno),
                    _ => content_class_layer(ContentClass::Geometry),
                }
                .to_string();
                layer_set.entry(name.clone()).or_insert((color, if kind == "line" { lw } else { Lineweight::Default }));
                (name, color, if kind == "line" { lw } else { Lineweight::ByLayer })
            }
        }
    };
    let k = scale;
    let sp = |x: f64, y: f64| -> Vec2 {
        let (sx, sy) = to_sheet(x, y);
        Vec2::new(sx * k, sy * k)
    };
    let mut added = 0usize;
    let mut add = |d: &mut Drawing, layer: String, color: Color, lw: Lineweight, transp: u8, kind: EntityKind| {
        if added >= MAX_OBJECTS {
            return;
        }
        let transparency = if transp > 0 { Transparency::Percent(transp) } else { Transparency::ByLayer };
        let common = Common { layer: layer.into(), color, lineweight: lw, transparency, ..Common::default() };
        if d.add(&Space::Model, common, kind).is_ok() {
            added += 1;
        }
    };
    // everything in the PDF's painting order: a mask covers what was drawn before it, not after;
    // a fill that only darkens (a highlight) goes under everything, as it looks on white paper
    let mut paint: Vec<(bool, usize, u8, usize)> = Vec::with_capacity(strokes.len() + fills.len() + masks.len() + texts.len());
    paint.extend(strokes.iter().enumerate().map(|(i, s)| (true, s.order, 0, i)));
    paint.extend(fills.iter().enumerate().map(|(i, f)| (!f.under, f.order, 1, i)));
    paint.extend(masks.iter().enumerate().map(|(i, f)| (true, f.order, 2, i)));
    paint.extend(texts.iter().enumerate().map(|(i, t)| (true, t.order, 3, i)));
    paint.extend(images.iter().enumerate().map(|(i, im)| (true, im.order, 4, i)));
    paint.sort_unstable();
    // small fills merged: (layer, colour, transparency) → (placed layer, colour, weight, outlines)
    let mut small_fills: BTreeMap<(String, [u8; 3], u8), (String, Color, Lineweight, Vec<HatchLoop>)> = BTreeMap::new();
    let small_pt = SMALL_FILL_IN * 72.0;
    let is_small = |l: &[(f64, f64)]| {
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in l {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        x1 - x0 <= small_pt && y1 - y0 <= small_pt
    };
    // image files by their pixels (a logo on every sheet is one file)
    let mut image_files: HashMap<u64, String> = HashMap::new();
    let mut image_out: Vec<(String, std::sync::Arc<cadaddy_render::images::Raster>)> = Vec::new();
    // Pre-compute which SHX-consumed wall-weight strokes should be protected.
    // A stroke is protected only when it forms a wall face pair with another stroke
    // AND has no non-consumed counterpart already covering the same line (i.e. it is
    // isolated geometry that would be lost without protection).  This keeps real wall
    // faces on prints where SHX recovery consumes wall linework near lettering, while
    // avoiding duplicate geometry on synthetic tests where the wall strokes survive
    // independently of OCR.
    let protected_shx_indices: std::collections::HashSet<usize> = {
        let min_dim_pts = (sheet.0 * 72.0_f64).min(sheet.1 * 72.0);
        let face_min_len = min_dim_pts * 0.01;
        let wall_min_pts = 1.0_f64;
        let wall_max_pts = (min_dim_pts * 0.025).max(40.0);
        // Represent a stroke as a directed line segment if it is straight enough.
        let seg_of = |st: &Stroke| -> Option<((f64, f64), (f64, f64), f64, f64, f64)> {
            if st.pts.len() < 2 {
                return None;
            }
            let a = st.pts[0];
            let b = *st.pts.last()?;
            let dx = b.0 - a.0;
            let dy = b.1 - a.1;
            let len = dx.hypot(dy);
            if len < face_min_len {
                return None;
            }
            // Reject non-straight strokes (multi-point with deviation).
            if st.pts.len() > 3 {
                let chord = len;
                for p in &st.pts[1..st.pts.len() - 1] {
                    let cross = ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs();
                    if cross / chord > 2.0 {
                        return None;
                    }
                }
            }
            Some((a, b, dx / len, dy / len, len))
        };
        // Collect SHX-consumed wall-weight candidate segments.
        let mut cands: Vec<(usize, (f64, f64), (f64, f64), f64, f64, f64)> = Vec::new();
        for &idx in &shx_stroke_indices {
            if symbol_stroke_indices.contains(&idx) {
                continue;
            }
            let Some(st) = strokes.get(idx) else { continue };
            if !(st.pen.lw >= 24 && st.pen.rgb.iter().all(|&c| c <= 60)) {
                continue;
            }
            if let Some((a, b, ux, uy, len)) = seg_of(st) {
                cands.push((idx, a, b, ux, uy, len));
            }
        }
        // Collect non-consumed straight segments (the surviving geometry).
        let mut survivors: Vec<((f64, f64), (f64, f64), f64, f64, f64)> = Vec::new();
        for (si, st) in strokes.iter().enumerate() {
            if shx_stroke_indices.contains(&si) || symbol_stroke_indices.contains(&si) {
                continue;
            }
            if let Some(s) = seg_of(st) {
                survivors.push(s);
            }
        }
        // Step 1: find which candidates form wall face pairs with each other.
        let mut in_pair: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for ci in 0..cands.len() {
            let (_, ai, _, uxi, uyi, leni) = cands[ci];
            let nxi = -uyi;
            let nyi = uxi;
            for (cj, &(_, aj, bj, uxj, uyj, _)) in cands.iter().enumerate().skip(ci + 1) {
                if (uxi * uxj + uyi * uyj).abs() < 0.996 {
                    continue;
                }
                let d0 = (aj.0 - ai.0) * nxi + (aj.1 - ai.1) * nyi;
                let d1 = (bj.0 - ai.0) * nxi + (bj.1 - ai.1) * nyi;
                let dist = ((d0 + d1) / 2.0).abs();
                if dist < wall_min_pts || dist > wall_max_pts {
                    continue;
                }
                let proj = |p: (f64, f64)| (p.0 - ai.0) * uxi + (p.1 - ai.1) * uyi;
                let (pb0, pb1) = {
                    let p0 = proj(aj);
                    let p1 = proj(bj);
                    (p0.min(p1), p0.max(p1))
                };
                let overlap = leni.min(pb1) - 0.0_f64.max(pb0);
                if overlap > dist.max(face_min_len) {
                    in_pair.insert(ci);
                    in_pair.insert(cj);
                }
            }
        }
        // Step 2: for each paired candidate, check if a non-consumed survivor already
        // covers it (parallel, collinear within tolerance).  If so it's redundant.
        let collinear_tol = 3.0_f64; // pts: lateral offset tolerance
        let overlap_frac = 0.5_f64; // at least half the length overlaps
        let mut result: std::collections::HashSet<usize> = std::collections::HashSet::new();
        for &ci in &in_pair {
            let (idx, ai, _bi, uxi, uyi, leni) = cands[ci];
            let nxi = -uyi;
            let nyi = uxi;
            let has_survivor = survivors.iter().any(|(sa, sb, sux, suy, slen)| {
                if (uxi * sux + uyi * suy).abs() < 0.996 {
                    return false;
                }
                // Lateral distance: must be nearly collinear.
                let d = ((sa.0 - ai.0) * nxi + (sa.1 - ai.1) * nyi).abs();
                if d > collinear_tol {
                    return false;
                }
                // Overlap along direction.
                let proj = |p: (f64, f64)| (p.0 - ai.0) * uxi + (p.1 - ai.1) * uyi;
                let (pb0, pb1) = {
                    let p0 = proj(*sa);
                    let p1 = proj(*sb);
                    (p0.min(p1), p0.max(p1))
                };
                let ov = leni.min(pb1) - 0.0_f64.max(pb0);
                ov > leni * overlap_frac || ov > slen * overlap_frac
            });
            if !has_survivor {
                result.insert(idx);
            }
        }
        result
    };
    for (_, _, kind, i) in paint {
        match kind {
            0 => {
                let Some(s) = strokes.get(i) else { continue };
                // Fix 5: strokes that became symbol blocks are drawn by the blocks
                if symbol_stroke_indices.contains(&i) {
                    continue;
                }
                // Fix 3: strokes recovered text was read from stay, on their own layer (off),
                // but isolated wall face pairs the recovery took stay on the sheet.
                let kind_hint = if shx_stroke_indices.contains(&i) && !protected_shx_indices.contains(&i) {
                    "shx_source"
                } else if mode == LayerMode::Content {
                    let class = classify_stroke(s, sheet, &grid_lines, &to_sheet);
                    match class {
                        ContentClass::Grid => "grid",
                        ContentClass::Wall => "wall",
                        ContentClass::TitleBlock => "titleblock",
                        ContentClass::Anno => "anno",
                        _ => "line",
                    }
                } else {
                    "line"
                };
                let (layer, color, lw) = place(kind_hint, s.pen, &s.layer);
                if kind_hint == "shx_source" {
                    let vertices: Vec<PolyVertex> =
                        s.pts.iter().map(|(x, y)| PolyVertex { p: sp(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
                    let kind = match (vertices.as_slice(), s.closed) {
                        ([va, vb], false) => EntityKind::Line(Line { a: Vec3::new(va.p.x, va.p.y, 0.0), b: Vec3::new(vb.p.x, vb.p.y, 0.0) }),
                        _ => EntityKind::LwPolyline(LwPolyline { vertices, closed: s.closed, const_width: 0.0, elevation: 0.0, plinegen: false }),
                    };
                    add(&mut d, layer, color, lw, s.pen.transp, kind);
                    *stats.entry("SHX source strokes (layer off)".into()).or_default() += 1;
                    continue;
                }
                if opts.join
                    && let Some(((cx, cy), r)) = as_circle(s)
                {
                    let c = sp(cx, cy);
                    add(
                        &mut d,
                        layer,
                        color,
                        lw,
                        s.pen.transp,
                        EntityKind::Circle(Circle { center: Vec3::new(c.x, c.y, 0.0), radius: r / 72.0 * k }),
                    );
                    *stats.entry("circles".into()).or_default() += 1;
                    continue;
                }
                let vertices: Vec<PolyVertex> =
                    s.pts.iter().map(|(x, y)| PolyVertex { p: sp(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect();
                if let ([va, vb], false) = (vertices.as_slice(), s.closed) {
                    let (a, b) = (va.p, vb.p);
                    add(&mut d, layer, color, lw, s.pen.transp, EntityKind::Line(Line { a: Vec3::new(a.x, a.y, 0.0), b: Vec3::new(b.x, b.y, 0.0) }));
                    *stats.entry("lines".into()).or_default() += 1;
                } else {
                    add(
                        &mut d,
                        layer,
                        color,
                        lw,
                        s.pen.transp,
                        EntityKind::LwPolyline(LwPolyline { vertices, closed: s.closed, const_width: 0.0, elevation: 0.0, plinegen: false }),
                    );
                    *stats.entry("polylines".into()).or_default() += 1;
                }
            }
            1 => {
                let Some(f) = fills.get(i) else { continue };
                // Fix 5: skip fills consumed by symbol block detection
                if symbol_fill_indices.contains(&i) {
                    continue;
                }
                let (layer, color, lw) = place(if outline_fills.contains(&i) { "shx_source" } else { "fill" }, f.pen, &f.layer);
                let loops: Vec<HatchLoop> = f
                    .loops
                    .iter()
                    .filter(|l| l.len() >= 3)
                    .enumerate()
                    .map(|(i, l)| HatchLoop {
                        curves: Vec::new(),
                        vertices: l.iter().map(|(x, y)| PolyVertex { p: sp(*x, *y), bulge: 0.0, start_width: 0.0, end_width: 0.0 }).collect(),
                        outer: i == 0,
                        sources: Vec::new(),
                    })
                    .collect();
                if loops.is_empty() {
                    continue;
                }
                if opts.merge_small_fills && !f.under && !outline_fills.contains(&i) && f.loops.iter().filter(|l| l.len() >= 3).all(|l| is_small(l)) {
                    let e = small_fills
                        .entry((f.layer.clone().unwrap_or_default(), f.pen.rgb, f.pen.transp))
                        .or_insert_with(|| (layer, color, lw, Vec::new()));
                    e.3.extend(loops.into_iter().map(|mut l| {
                        l.outer = true;
                        l
                    }));
                    *stats.entry("small fills merged".into()).or_default() += 1;
                    continue;
                }
                let hatch = Hatch {
                    pattern: "SOLID".into(),
                    solid: true,
                    loops,
                    scale: 1.0,
                    angle: 0.0,
                    associative: false,
                    style: 0,
                    elevation: 0.0,
                    gradient: None,
                    origin: Vec2::ZERO,
                    background: None,
                    pattern_lines: Vec::new(),
                };
                add(&mut d, layer, color, lw, f.pen.transp, EntityKind::Hatch(Box::new(hatch)));
                *stats.entry("solid fills".into()).or_default() += 1;
            }
            2 => {
                let Some(f) = masks.get(i) else { continue };
                let (layer, _, _) = place("mask", f.pen, &f.layer);
                for l in f.loops.iter().filter(|l| l.len() >= 3) {
                    let boundary = l.iter().map(|(x, y)| sp(*x, *y)).collect();
                    add(&mut d, layer.clone(), Color::ByLayer, Lineweight::ByLayer, 0, EntityKind::Wipeout(Wipeout { boundary }));
                    *stats.entry("masks (wipeouts)".into()).or_default() += 1;
                }
            }
            4 => {
                let Some(im) = images.get(i) else { continue };
                let (w, h) = (f64::from(im.raster.width), f64::from(im.raster.height));
                let at = |x: f64, y: f64| {
                    let (px, py) = im.ctm.apply(x, y);
                    sp(px, py)
                };
                let p00 = at(0.0, 0.0);
                let (u, v) = ((at(1.0, 0.0) - p00) / w, (at(0.0, 1.0) - p00) / h);
                if !(u.is_finite() && v.is_finite()) || u.len() < 1e-12 || v.len() < 1e-12 {
                    continue;
                }
                let (clip, clipping) = image_clip(im, &sp, p00, u, v, h);
                // a picture of nothing but white paper (Revit tiles whole sheets with them) is a
                // mask like a white fill, or it shows as a white sheet behind white lines on screen
                if !clipping && blank_paper(&im.raster.rgba) {
                    let (layer, _, _) = place("mask", Pen { rgb: [255, 255, 255], lw: 0, transp: 0 }, &im.layer);
                    let boundary = vec![p00, at(1.0, 0.0), at(1.0, 1.0), at(0.0, 1.0)];
                    add(&mut d, layer, Color::ByLayer, Lineweight::ByLayer, 0, EntityKind::Wipeout(Wipeout { boundary }));
                    *stats.entry("masks (wipeouts)".into()).or_default() += 1;
                    continue;
                }
                let key = {
                    use std::hash::{Hash, Hasher};
                    let mut hs = std::collections::hash_map::DefaultHasher::new();
                    (im.raster.width, im.raster.height, &im.raster.rgba).hash(&mut hs);
                    hs.finish()
                };
                let path = match image_files.get(&key) {
                    Some(p) => p.clone(),
                    None => {
                        let file = format!("{}-{}.png", opts.image_prefix, image_files.len() + 1);
                        let path = match &opts.image_folder {
                            Some(f) => std::path::Path::new(f).join(&file).to_string_lossy().to_string(),
                            None => format!("pdf-image:{file}"),
                        };
                        image_files.insert(key, path.clone());
                        image_out.push((path.clone(), std::sync::Arc::clone(&im.raster)));
                        path
                    }
                };
                let transparent = im.raster.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 255);
                let name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let image = Image {
                    insert: Vec3::new(p00.x, p00.y, 0.0),
                    u: Vec3::new(u.x, u.y, 0.0),
                    v: Vec3::new(v.x, v.y, 0.0),
                    size: Vec2::new(w, h),
                    path,
                    name,
                    clip,
                    clipping,
                    display: 1 | 2 | if clipping { 4 } else { 0 } | if transparent { 8 } else { 0 },
                    ..Image::default()
                };
                let (layer, color, lw) = place("image", Pen { rgb: [0, 0, 0], lw: 0, transp: im.transp }, &im.layer);
                add(&mut d, layer, color, lw, im.transp, EntityKind::Image(Box::new(image)));
                *stats.entry("images".into()).or_default() += 1;
            }
            _ => {
                let Some(t) = texts.get(i) else { continue };
                // Fix 5: skip texts consumed as symbol attributes (but keep hidden text —
                // it is the searchable copy and must not be swallowed by symbol detection).
                // Also keep single-char alphanumeric text: these are grid bubble labels
                // ("A", "B", "1", "2" etc.) that symbol detection may claim erroneously.
                if symbol_text_indices.contains(&i)
                    && t.layer.as_deref() != Some(HIDDEN_TEXT_LAYER)
                    && !(t.value.trim().len() == 1 && t.value.trim().chars().next().is_some_and(|c| c.is_ascii_alphanumeric()))
                {
                    continue;
                }
                let (layer, color, lw) = place("text", t.pen, &t.layer);
                let p = sp(t.at.0, t.at.1);
                let text = Text {
                    insert: Vec3::new(p.x, p.y, 0.0),
                    align_pt: None,
                    height: t.height / 72.0 * k,
                    value: t.value.clone(),
                    rotation: (t.rotation + rot_deg).to_radians(),
                    width_factor: t.width_factor,
                    oblique: 0.0,
                    style: match &t.style {
                        Some((name, file)) => {
                            if !d.text_styles.iter().any(|st| st.name.eq_ignore_ascii_case(name)) {
                                d.text_styles.push(TextStyle { name: name.clone(), font: file.clone(), ..TextStyle::default() });
                            }
                            name.clone()
                        }
                        None => "Standard".into(),
                    },
                    halign: HAlign::default(),
                    valign: VAlign::default(),
                };
                add(&mut d, layer, color, lw, t.pen.transp, EntityKind::Text(text));
                *stats.entry("texts".into()).or_default() += 1;
            }
        }
    }
    for ((_, _, transp), (layer, color, lw, loops)) in small_fills {
        for chunk in loops.chunks(MAX_MERGED_LOOPS) {
            let hatch = Hatch {
                pattern: "SOLID".into(),
                solid: true,
                loops: chunk.to_vec(),
                scale: 1.0,
                angle: 0.0,
                associative: false,
                style: 0,
                elevation: 0.0,
                gradient: None,
                origin: Vec2::ZERO,
                background: None,
                pattern_lines: Vec::new(),
            };
            add(&mut d, layer.clone(), color, lw, transp, EntityKind::Hatch(Box::new(hatch)));
            *stats.entry("solid fills".into()).or_default() += 1;
        }
    }
    // Fix 3: emit recovered SHX text entities (replacing the strokes that formed them)
    // using glyph-matched characters instead of '?' placeholders
    let mut recovered_count = 0usize;
    ocr_report.text_chars =
        texts.iter().filter(|t| t.layer.as_deref() != Some(HIDDEN_TEXT_LAYER)).map(|t| t.value.chars().filter(|c| !c.is_whitespace()).count()).sum();
    for (i, rt) in recovered_texts.iter().enumerate() {
        // skip empty or all-unrecognised clusters (they stay as linework), and device marks
        // that became a symbol's TAG
        if rt.value.is_empty() || symbol_ocr_indices.contains(&i) {
            continue;
        }
        let (layer, color, lw) = if rt.review {
            place("ocr_review", rt.pen, &rt.layer)
        } else {
            place(if mode == LayerMode::Content { "shx_text" } else { "text" }, rt.pen, &rt.layer)
        };
        let p = sp(rt.at.0, rt.at.1);
        let text = Text {
            insert: Vec3::new(p.x, p.y, 0.0),
            align_pt: None,
            height: rt.height / 72.0 * k,
            value: rt.value.clone(),
            rotation: rt.rotation.to_radians(),
            width_factor: 1.0,
            oblique: 0.0,
            style: ocr_style(rt).into(),
            halign: HAlign::default(),
            valign: VAlign::default(),
        };
        if rt.unconfirmed && !d.text_styles.iter().any(|st| st.name.eq_ignore_ascii_case(&text.style)) {
            d.text_styles.push(TextStyle { name: text.style.clone(), ..TextStyle::default() });
        }
        add(&mut d, layer, color, lw, rt.pen.transp, EntityKind::Text(text));
        recovered_count += 1;
        let chars = rt.value.chars().filter(|c| !c.is_whitespace()).count();
        ocr_report.stroke_chars += chars;
        if rt.unconfirmed {
            ocr_report.unconfirmed_chars += chars;
        }
        if let Some(confidence) = rt.confidence {
            ocr_report.words.push(OcrWord { value: rt.value.clone(), at: (p.x, p.y), confidence, read_as: rt.read_as.clone() });
        }
    }
    if recovered_count > 0 {
        stats.insert("SHX recovered texts".into(), recovered_count);
    }
    // the lines read off the page's pictures, where the pictures print them
    let mut picture_count = 0usize;
    let mut picture_sure = 0.0;
    for pt in picture_texts {
        let (layer, color, lw) = place("picture_text", Pen { rgb: [0, 0, 0], lw: 0, transp: 0 }, &None);
        let p = sp(pt.at.0, pt.at.1);
        let q = sp(pt.at.0 + pt.dir.0 * 10.0, pt.at.1 + pt.dir.1 * 10.0);
        let rotation = (q.y - p.y).atan2(q.x - p.x);
        let style = if pt.confidence >= crate::pdf_pictures::SURE {
            crate::pdf_pictures::PICTURE_TEXT_STYLE
        } else {
            crate::pdf_pictures::PICTURE_UNSURE_STYLE
        };
        if !(p.is_finite() && rotation.is_finite() && pt.height.is_finite() && pt.height > 0.0) {
            continue;
        }
        if !d.text_styles.iter().any(|st| st.name.eq_ignore_ascii_case(style)) {
            d.text_styles.push(TextStyle { name: style.into(), ..TextStyle::default() });
        }
        let text = Text {
            insert: Vec3::new(p.x, p.y, 0.0),
            align_pt: None,
            height: pt.height / 72.0 * k,
            value: pt.value.clone(),
            rotation,
            width_factor: 1.0,
            oblique: 0.0,
            style: style.into(),
            halign: HAlign::default(),
            valign: VAlign::default(),
        };
        add(&mut d, layer, color, lw, 0, EntityKind::Text(text));
        picture_count += 1;
        picture_sure += pt.confidence;
    }
    // the tables' rules, so a reader that takes columns from rules sees the table as drawn
    if picture_count > 0 {
        for r in &picture_report.rules {
            let (a, b) = (sp(r.a.0, r.a.1), sp(r.b.0, r.b.1));
            if !(a.is_finite() && b.is_finite()) {
                continue;
            }
            // exactly along an axis when the picture is square to the sheet (its readers ask)
            let (a, b) = if (a.x - b.x).abs() < 1e-6 * (a.y - b.y).abs().max(1.0) {
                (a, Vec2::new(a.x, b.y))
            } else if (a.y - b.y).abs() < 1e-6 * (a.x - b.x).abs().max(1.0) {
                (a, Vec2::new(b.x, a.y))
            } else {
                (a, b)
            };
            let (layer, color, lw) = place("picture_text", Pen { rgb: [0, 0, 0], lw: 0, transp: 0 }, &None);
            add(&mut d, layer, color, lw, 0, EntityKind::Line(Line { a: Vec3::new(a.x, a.y, 0.0), b: Vec3::new(b.x, b.y, 0.0) }));
        }
        stats.insert("picture table rules".into(), picture_report.rules.len());
        let pct = (picture_sure / picture_count as f64 * 100.0).round().clamp(0.0, 100.0) as usize;
        stats.insert("picture texts read".into(), picture_count);
        stats.insert("picture tables".into(), picture_report.tables);
        stats.insert("picture text mean confidence %".into(), pct);
        notes.push(format!(
            "tables printed as pictures: {picture_count} line(s) read from {} table(s) in {} picture(s) (mean confidence {pct}%), style {} on layer {}",
            picture_report.tables,
            picture_report.pictures,
            crate::pdf_pictures::PICTURE_TEXT_STYLE,
            crate::pdf_pictures::PICTURE_TEXT_LAYER
        ));
    }
    if picture_report.too_large > 0 {
        notes.push(format!("{} picture(s) too large to read for tables", picture_report.too_large));
    }
    if let Some((at, read, clusters, glyphs, strokes_went)) = ocr_note {
        let pct = (ocr_report.mean_confidence() * 100.0).round().clamp(0.0, 100.0) as usize;
        stats.insert("SHX OCR mean confidence %".into(), pct);
        let note = format!(
            "SHX OCR: {read} text(s) read from {clusters} glyph cluster(s) ({glyphs} matched a character, mean confidence {pct}%); {strokes_went}"
        );
        notes.insert(at.min(notes.len()), note);
    }

    // Fix 5: create blocks for repeated symbol clusters
    for (gi, group) in symbol_groups.iter().enumerate() {
        if group.is_empty() {
            continue;
        }
        let block_name = format!("PDF-SYM-{}", gi + 1);
        // The first instance draws the block: every instance holds the same pieces (only what
        // the group's copies share), each at its own centre (Q6636).
        let Some(first) = group.first() else { continue };
        let base_x = first.center.0;
        let base_y = first.center.1;
        let base = sp(base_x, base_y);
        let mut block = Block { name: block_name.clone(), base: Vec3::ZERO, explodable: true, ..Block::new(&block_name) };
        // add the first instance's strokes to the block definition, relative to center
        for &si in &first.stroke_indices {
            if let Some(s) = strokes.get(si) {
                let vertices: Vec<PolyVertex> = s
                    .pts
                    .iter()
                    .map(|(x, y)| {
                        let p = sp(*x, *y);
                        PolyVertex { p: Vec2::new(p.x - base.x, p.y - base.y), bulge: 0.0, start_width: 0.0, end_width: 0.0 }
                    })
                    .collect();
                let color = color_of(s.pen.rgb);
                let lw = Lineweight::Mm100(s.pen.lw);
                let common = Common { layer: "0".into(), color, lineweight: lw, ..Common::default() };
                let h = d.new_handle();
                if let ([va, vb], false) = (vertices.as_slice(), s.closed) {
                    let (a, b) = (va.p, vb.p);
                    block.entities.push(Entity {
                        handle: h,
                        common,
                        kind: EntityKind::Line(Line { a: Vec3::new(a.x, a.y, 0.0), b: Vec3::new(b.x, b.y, 0.0) }),
                    });
                } else {
                    block.entities.push(Entity {
                        handle: h,
                        common,
                        kind: EntityKind::LwPolyline(LwPolyline { vertices, closed: s.closed, const_width: 0.0, elevation: 0.0, plinegen: false }),
                    });
                }
            }
        }
        // and its fills (a filled dot or arrowhead in the symbol), drawn by the block too
        for &fi in &first.fill_indices {
            let Some(f) = fills.get(fi) else { continue };
            let loops: Vec<HatchLoop> = f
                .loops
                .iter()
                .filter(|l| l.len() >= 3)
                .enumerate()
                .map(|(i, l)| HatchLoop {
                    curves: Vec::new(),
                    vertices: l
                        .iter()
                        .map(|(x, y)| {
                            let p = sp(*x, *y);
                            PolyVertex { p: Vec2::new(p.x - base.x, p.y - base.y), bulge: 0.0, start_width: 0.0, end_width: 0.0 }
                        })
                        .collect(),
                    outer: i == 0,
                    sources: Vec::new(),
                })
                .collect();
            if loops.is_empty() {
                continue;
            }
            let hatch = Hatch {
                pattern: "SOLID".into(),
                solid: true,
                loops,
                scale: 1.0,
                angle: 0.0,
                associative: false,
                style: 0,
                elevation: 0.0,
                gradient: None,
                origin: Vec2::ZERO,
                background: None,
                pattern_lines: Vec::new(),
            };
            let common = Common { layer: "0".into(), color: color_of(f.pen.rgb), lineweight: Lineweight::Mm100(f.pen.lw), ..Common::default() };
            let h = d.new_handle();
            block.entities.push(Entity { handle: h, common, kind: EntityKind::Hatch(Box::new(hatch)) });
        }
        d.blocks.insert(block_name.clone(), std::sync::Arc::new(block));
        // insert all instances of this symbol
        for inst in group {
            let c = sp(inst.center.0, inst.center.1);
            let (layer, color, lw) =
                place(if mode == LayerMode::Content { "symbol" } else { "line" }, Pen { rgb: [0, 0, 0], lw: 0, transp: 0 }, &None);
            let mut attribs = Vec::new();
            if let Some(tag) = &inst.nearby_text {
                // Where the tag was printed (an attribute's place is in the drawing's coordinates).
                let (at, height) = match inst.nearby_text_at {
                    Some(((x, y), h)) => (sp(x, y), h / 72.0 * k),
                    None => (Vec2::new(0.0, 0.0), 2.5 / 72.0 * k),
                };
                attribs.push(Attrib {
                    tag: "TAG".into(),
                    text: Text {
                        insert: Vec3::new(at.x, at.y, 0.0),
                        align_pt: None,
                        height,
                        value: tag.clone(),
                        rotation: 0.0,
                        width_factor: 1.0,
                        oblique: 0.0,
                        style: "Standard".into(),
                        halign: HAlign::default(),
                        valign: VAlign::default(),
                    },
                    invisible: false,
                    constant: false,
                    prompt: String::new(),
                    props: AttribProps::default(),
                    multiline: None,
                    modes: AttribModes::default(),
                });
            }
            let insert = Insert {
                block: block_name.clone(),
                insert: Vec3::new(c.x, c.y, 0.0),
                scale: Vec3::new(1.0, 1.0, 1.0),
                rotation: 0.0,
                attribs,
                cols: 1,
                rows: 1,
                col_spacing: 0.0,
                row_spacing: 0.0,
                clip: None,
            };
            add(&mut d, layer, color, lw, 0, EntityKind::Insert(insert));
            *stats.entry("symbol inserts".into()).or_default() += 1;
        }
    }

    // Adding an object on a new layer created it plain: give each its pen.
    for (name, (color, lw)) in &layer_set {
        if name == "0" {
            continue;
        }
        match d.layers.iter_mut().find(|l| l.name.eq_ignore_ascii_case(name)) {
            Some(l) => {
                l.color = *color;
                l.lineweight = *lw;
            }
            None => d.layers.push(Layer { name: name.clone(), color: *color, lineweight: *lw, ..Layer::default() }),
        }
    }
    for l in d.layers.iter_mut().filter(|l| l.name == HIDDEN_TEXT_LAYER || l.name == SHX_SOURCE_LAYER || l.name == OCR_REVIEW_LAYER) {
        l.on = false;
    }
    // the pictures drawn show their lettering: the reading stays for the readers, off
    if opts.images {
        for l in d.layers.iter_mut().filter(|l| l.name == crate::pdf_pictures::PICTURE_TEXT_LAYER) {
            l.on = false;
        }
    }
    if added >= MAX_OBJECTS {
        notes.push(format!("stopped at {MAX_OBJECTS} objects"));
    }
    if !image_out.is_empty() {
        stats.insert("image files".into(), image_out.len());
    }
    for (why, n) in &out.image_failures {
        notes.push(format!("{n} raster image(s) not converted ({why})"));
    }
    if markups > 0 {
        stats.insert("markups".into(), markups);
    }
    if out.clipped_ops > 0 {
        stats.insert("clip-shaped fills".into(), out.clipped_ops);
    }
    // Update the SHX text note: if we recovered some, the note changes
    if !recovered_texts.is_empty() {
        notes.push(format!("{} SHX text cluster(s) recovered from stroked lettering", recovered_texts.len()));
    } else if texts.is_empty() && strokes.len() > 1000 {
        notes.push("no text in the PDF: its lettering was plotted as linework (SHX fonts) and stays linework".into());
    }

    // the sheet on a layout, through one viewport at the scale
    if opts.layout && (k - 1.0).abs() > 1e-9 {
        let name = sheet_number(&texts, &to_sheet, sheet).unwrap_or_else(|| "Sheet".into());
        let mut lay = Layout::new(&name, 1);
        lay.page.paper = format!("PDF sheet ({:.2} x {:.2} Inches)", sheet.0, sheet.1);
        lay.page.width_mm = sheet.0.min(sheet.1) * 25.4;
        lay.page.height_mm = sheet.0.max(sheet.1) * 25.4;
        lay.page.landscape = sheet.0 > sheet.1;
        lay.page.margins_mm = [0.0; 4];
        // the sheet's layout replaces the empty default ones
        d.layouts.retain(|l| !l.entities.is_empty() && !l.name.eq_ignore_ascii_case(&name));
        let order = d.layouts.len() as u32 + 1;
        lay.tab_order = order;
        d.layouts.insert(0, lay);
        let vp = Viewport {
            center: Vec3::new(sheet.0 / 2.0, sheet.1 / 2.0, 0.0),
            width: sheet.0,
            height: sheet.1,
            view_center: Vec2::new(sheet.0 / 2.0 * k, sheet.1 / 2.0 * k),
            view_height: sheet.1 * k,
            id: 2,
            locked: true,
            ..Viewport::default()
        };
        if d.add(&Space::Paper(name.clone()), Common { layer: "0".into(), ..Common::default() }, EntityKind::Viewport(Box::new(vp))).is_ok() {
            stats.insert("layout".into(), 1);
        }
        notes.push(format!("layout \"{name}\" shows model space at 1:{k} on the {:.0} x {:.0} in sheet", sheet.0, sheet.1));
    }
    let do_not_scale = do_not_scale_visible || recovered_do_not_scale || is_e_sheet;
    let needs_registration = do_not_scale && best_note.is_some();
    Ok(PdfImport {
        drawing: d,
        sheet,
        scale: k,
        scale_source,
        do_not_scale,
        needs_registration,
        pages: page_total,
        stats,
        notes,
        images: image_out,
        ocr: ocr_report,
    })
}

/// Images painted one after another in the same orientation that touch, each small (the rows
/// of a run-length-coded logo, tiles of a picture): stitched into one image at the finest
/// resolution among them. Only white fills (the white background some writers paint under each
/// piece) may come between two pieces; the stitched image is painted where the last piece was,
/// over those. Returns the images and how many pieces were stitched away.
fn stitch(images: Vec<ImageOut>, white_fills: &HashSet<usize>) -> (Vec<ImageOut>, usize) {
    let unit = |x: f64, y: f64| {
        let l = x.hypot(y);
        (l > 1e-9).then(|| (x / l, y / l, l))
    };
    // the image's frame: unit vectors along its width (U) and height (V) and their lengths
    let frame = |m: &M| -> Option<((f64, f64), (f64, f64), f64, f64)> {
        let [a, b, c, d, _, _] = m.0;
        let (ux, uy, lu) = unit(a, b)?;
        let (vx, vy, lv) = unit(c, d)?;
        // orthogonal frames only (no skew)
        ((ux * vx + uy * vy).abs() < 1e-6).then_some(((ux, uy), (vx, vy), lu, lv))
    };
    let small = |r: &cadaddy_render::images::Raster| r.width.min(r.height) <= 4 || u64::from(r.width) * u64::from(r.height) <= 4096;
    let mut out: Vec<ImageOut> = Vec::with_capacity(images.len());
    let mut run: Vec<ImageOut> = Vec::new();
    // the run's sheet-point box
    let mut run_box = [0.0f64; 4];
    let mut stitched = 0usize;
    let flush = |run: &mut Vec<ImageOut>, out: &mut Vec<ImageOut>, stitched: &mut usize| {
        if run.len() < 2 {
            out.append(run);
            return;
        }
        match stitch_run(run, &frame) {
            Some(im) => {
                *stitched += run.len() - 1;
                run.clear();
                out.push(im);
            }
            None => out.append(run),
        }
    };
    for im in images {
        let joins = run.last().is_some_and(|prev| {
            let (Some((pu, pv, _, _)), Some((u, v, _, _))) = (frame(&prev.ctm), frame(&im.ctm)) else { return false };
            let same = |p: (f64, f64), q: (f64, f64)| (p.0 - q.0).abs() < 1e-6 && (p.1 - q.1).abs() < 1e-6;
            // within the run's box, padded (a logo's runs are separated by its white gaps)
            let near = {
                let (b0, b1) = (run_box, image_box(&im.ctm));
                let pad = (0.25 * (b0[2] - b0[0]).max(b0[3] - b0[1])).max(10.0);
                b1[0] <= b0[2] + pad && b1[2] >= b0[0] - pad && b1[1] <= b0[3] + pad && b1[3] >= b0[1] - pad
            };
            let between = (prev.order + 1..im.order).all(|o| white_fills.contains(&o));
            im.order > prev.order
                && between
                && same(pu, u)
                && same(pv, v)
                && small(&im.raster)
                && small(&prev.raster)
                && near
                && prev.layer == im.layer
                && prev.transp == im.transp
        });
        let b = image_box(&im.ctm);
        if joins {
            run_box = [run_box[0].min(b[0]), run_box[1].min(b[1]), run_box[2].max(b[2]), run_box[3].max(b[3])];
        } else {
            flush(&mut run, &mut out, &mut stitched);
            run_box = b;
        }
        run.push(im);
    }
    flush(&mut run, &mut out, &mut stitched);
    (out, stitched)
}

/// Spatial stitching: group images by proximity and orientation, merge each group into one
/// composite image.  This catches tiles that the sequential stitch missed because non-image
/// content (white fills, strokes) was interleaved between them.
fn spatial_stitch(images: Vec<ImageOut>) -> Vec<ImageOut> {
    if images.len() <= 50 {
        return images; // already within the target — nothing to do
    }

    let unit = |x: f64, y: f64| -> Option<(f64, f64)> {
        let l = x.hypot(y);
        (l > 1e-9).then(|| (x / l, y / l))
    };
    let frame_dir = |m: &M| -> Option<((f64, f64), (f64, f64))> {
        let [a, b, c, d, ..] = m.0;
        let u = unit(a, b)?;
        let v = unit(c, d)?;
        // orthogonal only
        ((u.0 * v.0 + u.1 * v.1).abs() < 1e-4).then_some((u, v))
    };

    // quantize frame direction to group by orientation (8 bits each component)
    let dir_key = |m: &M| -> Option<(i16, i16, i16, i16)> {
        let (u, v) = frame_dir(m)?;
        Some(((u.0 * 100.0).round() as i16, (u.1 * 100.0).round() as i16, (v.0 * 100.0).round() as i16, (v.1 * 100.0).round() as i16))
    };

    // group by orientation
    let mut orient_groups: HashMap<(i16, i16, i16, i16), Vec<usize>> = HashMap::new();
    for (i, im) in images.iter().enumerate() {
        if let Some(dk) = dir_key(&im.ctm) {
            orient_groups.entry(dk).or_default().push(i);
        }
    }

    // within each orientation group, spatial-cluster by proximity using union-find
    let mut parent: Vec<usize> = (0..images.len()).collect();
    let find = |parent: &mut [usize], mut x: usize| -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    };

    for members in orient_groups.values() {
        if members.len() < 2 {
            continue;
        }
        // bounding boxes
        let boxes: Vec<[f64; 4]> = members.iter().map(|&i| image_box(&images[i].ctm)).collect();
        // pad: images that nearly touch belong together
        let avg_size: f64 = boxes.iter().map(|b| (b[2] - b[0]).max(b[3] - b[1])).sum::<f64>() / boxes.len() as f64;
        let pad = avg_size * 0.5;

        // simple O(n²) within each orientation group — usually small per group
        let n = members.len();
        if n > 10000 {
            continue;
        } // safety cap
        for mi in 0..n {
            for mj in (mi + 1)..n {
                let (ba, bb) = (&boxes[mi], &boxes[mj]);
                if ba[0] <= bb[2] + pad && ba[2] >= bb[0] - pad && ba[1] <= bb[3] + pad && ba[3] >= bb[1] - pad {
                    let (ra, rb) = (find(&mut parent, members[mi]), find(&mut parent, members[mj]));
                    if ra != rb {
                        parent[rb] = ra;
                    }
                }
            }
        }
    }

    // collect groups
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..images.len() {
        groups.entry(find(&mut parent, i)).or_default().push(i);
    }

    let mut result: Vec<ImageOut> = Vec::with_capacity(groups.len());
    for (_, members) in groups {
        if members.len() == 1 {
            // avoid moving out of images (we'll reconstruct later)
            result.push(ImageOut {
                ctm: images[members[0]].ctm,
                raster: std::sync::Arc::clone(&images[members[0]].raster),
                layer: images[members[0]].layer.clone(),
                clip: images[members[0]].clip.clone(),
                transp: images[members[0]].transp,
                order: images[members[0]].order,
            });
            continue;
        }
        // merge group: composite into one image
        let run: Vec<&ImageOut> = members.iter().map(|&i| &images[i]).collect();
        if let Some(merged) = spatial_stitch_group(&run) {
            result.push(merged);
        } else {
            for &i in &members {
                result.push(ImageOut {
                    ctm: images[i].ctm,
                    raster: std::sync::Arc::clone(&images[i].raster),
                    layer: images[i].layer.clone(),
                    clip: images[i].clip.clone(),
                    transp: images[i].transp,
                    order: images[i].order,
                });
            }
        }
    }
    result
}

/// Merge a group of images that share orientation and spatial proximity into one composite.
fn spatial_stitch_group(run: &[&ImageOut]) -> Option<ImageOut> {
    if run.len() < 2 {
        return None;
    }

    let unit = |x: f64, y: f64| -> Option<(f64, f64, f64)> {
        let l = x.hypot(y);
        (l > 1e-9).then(|| (x / l, y / l, l))
    };
    let frame = |m: &M| -> Option<((f64, f64), (f64, f64), f64, f64)> {
        let [a, b, c, d, ..] = m.0;
        let (ux, uy, lu) = unit(a, b)?;
        let (vx, vy, lv) = unit(c, d)?;
        Some(((ux, uy), (vx, vy), lu, lv))
    };
    let first = run[0];
    let (u, v, _, _) = frame(&first.ctm)?;
    let dot = |p: (f64, f64), q: (f64, f64)| p.0 * q.0 + p.1 * q.1;

    let mut parts = Vec::with_capacity(run.len());
    let (mut u0, mut v0, mut u1, mut v1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let (mut ru, mut rv) = (0.0f64, 0.0f64);
    for im in run {
        let (_, _, lu, lv) = frame(&im.ctm)?;
        let o = (im.ctm.0[4], im.ctm.0[5]);
        let (pu, pv) = (dot(o, u), dot(o, v));
        parts.push((pu, pv, lu, lv));
        (u0, v0, u1, v1) = (u0.min(pu), v0.min(pv), u1.max(pu + lu), v1.max(pv + lv));
        ru = ru.max(f64::from(im.raster.width) / lu);
        rv = rv.max(f64::from(im.raster.height) / lv);
    }
    let (mut cw, mut ch) = (((u1 - u0) * ru).ceil(), ((v1 - v0) * rv).ceil());
    const MAX_SIDE: f64 = 4096.0;
    if cw > MAX_SIDE || ch > MAX_SIDE {
        let k = MAX_SIDE / cw.max(ch);
        (cw, ch) = ((cw * k).ceil(), (ch * k).ceil());
    }
    if !(cw >= 1.0 && ch >= 1.0) {
        return None;
    }
    let (cw, ch) = (cw as usize, ch as usize);
    if cw * ch > 16_000_000 {
        return None;
    } // safety: max ~16M pixels per composite

    let mut rgba = vec![0u8; cw * ch * 4];
    for (im, &(pu, pv, lu, lv)) in run.iter().zip(&parts) {
        let (w, h) = (im.raster.width as usize, im.raster.height as usize);
        let cx0 = (((pu - u0) / (u1 - u0)) * cw as f64).floor().max(0.0) as usize;
        let cx1 = ((((pu + lu - u0) / (u1 - u0)) * cw as f64).ceil() as usize).min(cw);
        let cy0 = (((v1 - pv - lv) / (v1 - v0)) * ch as f64).floor().max(0.0) as usize;
        let cy1 = ((((v1 - pv) / (v1 - v0)) * ch as f64).ceil() as usize).min(ch);
        for cy in cy0..cy1 {
            let vv = v1 - (cy as f64 + 0.5) / ch as f64 * (v1 - v0);
            let t = (vv - pv) / lv;
            if !(0.0..1.0).contains(&t) {
                continue;
            }
            let sy = (((1.0 - t) * h as f64) as usize).min(h.saturating_sub(1));
            for cx in cx0..cx1 {
                let uu = u0 + (cx as f64 + 0.5) / cw as f64 * (u1 - u0);
                let sx_f = (uu - pu) / lu;
                if !(0.0..1.0).contains(&sx_f) {
                    continue;
                }
                let sx = ((sx_f * w as f64) as usize).min(w.saturating_sub(1));
                let Some(px) = im.raster.pixel(sx as u32, sy as u32) else { continue };
                if px[3] == 0 {
                    continue;
                }
                let i = (cy * cw + cx) * 4;
                if let Some(dst) = rgba.get_mut(i..i + 4) {
                    let a = u32::from(px[3]);
                    for k in 0..3 {
                        dst[k] = ((u32::from(px[k]) * a + u32::from(dst[k]) * (255 - a)) / 255) as u8;
                    }
                    dst[3] = (a + u32::from(dst[3]) * (255 - a) / 255) as u8;
                }
            }
        }
    }
    let raster = cadaddy_render::images::Raster::new(cw as u32, ch as u32, rgba)?;
    let origin = (u.0 * u0 + v.0 * v0, u.1 * u0 + v.1 * v0);
    let ctm = M([u.0 * (u1 - u0), u.1 * (u1 - u0), v.0 * (v1 - v0), v.1 * (v1 - v0), origin.0, origin.1]);
    let order = run.iter().map(|im| im.order).max().unwrap_or(first.order);
    Some(ImageOut { ctm, raster: std::sync::Arc::new(raster), layer: first.layer.clone(), clip: first.clip.clone(), transp: first.transp, order })
}

/// The sheet-point box of an image's unit square.
fn image_box(m: &M) -> [f64; 4] {
    let pts = [m.apply(0.0, 0.0), m.apply(1.0, 0.0), m.apply(0.0, 1.0), m.apply(1.0, 1.0)];
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (x, y) in pts {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    [x0, y0, x1, y1]
}

/// An image's clip boundary in pixel coordinates (corner at -0.5, -0.5, y down), when the
/// clipping path in force cuts it: the path's outline when it is one loop, else its box.
fn image_clip(im: &ImageOut, sp: &dyn Fn(f64, f64) -> Vec2, p00: Vec2, u: Vec2, v: Vec2, h: f64) -> (Vec<Vec2>, bool) {
    let Some(loops) = &im.clip else { return (Vec::new(), false) };
    let Some([cx0, cy0, cx1, cy1]) = bbox(loops) else { return (Vec::new(), false) };
    let [ix0, iy0, ix1, iy1] = image_box(&im.ctm);
    let tol = 0.5;
    if cx0 <= ix0 + tol && cy0 <= iy0 + tol && cx1 >= ix1 - tol && cy1 >= iy1 - tol {
        return (Vec::new(), false);
    }
    // a model point in pixel coordinates: solve q - p00 = u·s + v·t
    let det = u.x * v.y - u.y * v.x;
    if det.abs() < 1e-300 {
        return (Vec::new(), false);
    }
    let to_px = |x: f64, y: f64| {
        let q = sp(x, y) - p00;
        let s = (q.x * v.y - q.y * v.x) / det;
        let t = (u.x * q.y - u.y * q.x) / det;
        Vec2::new(s - 0.5, h - t - 0.5)
    };
    let pts: Vec<Vec2> = match loops.as_slice() {
        [one] if (3..=4096).contains(&one.len()) => one.iter().map(|(x, y)| to_px(*x, *y)).collect(),
        _ => [(cx0, cy0), (cx1, cy0), (cx1, cy1), (cx0, cy1)].iter().map(|(x, y)| to_px(*x, *y)).collect(),
    };
    (pts, true)
}

/// Every pixel opaque and white (to JPEG noise): the image only paints paper.
fn blank_paper(rgba: &[u8]) -> bool {
    !rgba.is_empty() && rgba.as_chunks::<4>().0.iter().all(|p| p.iter().all(|&c| c >= 250))
}

/// One image painted from a run of images sharing a frame (see [`stitch`]).
#[allow(clippy::type_complexity)]
fn stitch_run(run: &[ImageOut], frame: &dyn Fn(&M) -> Option<((f64, f64), (f64, f64), f64, f64)>) -> Option<ImageOut> {
    let first = run.first()?;
    let (u, v, _, _) = frame(&first.ctm)?;
    let dot = |p: (f64, f64), q: (f64, f64)| p.0 * q.0 + p.1 * q.1;
    // each piece in frame coordinates: (u0, v0, length along U, along V)
    let mut parts = Vec::with_capacity(run.len());
    let (mut u0, mut v0, mut u1, mut v1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let (mut ru, mut rv) = (0.0f64, 0.0f64);
    for im in run {
        let (_, _, lu, lv) = frame(&im.ctm)?;
        let o = (im.ctm.0[4], im.ctm.0[5]);
        let (pu, pv) = (dot(o, u), dot(o, v));
        parts.push((pu, pv, lu, lv));
        (u0, v0, u1, v1) = (u0.min(pu), v0.min(pv), u1.max(pu + lu), v1.max(pv + lv));
        ru = ru.max(f64::from(im.raster.width) / lu);
        rv = rv.max(f64::from(im.raster.height) / lv);
    }
    let (mut cw, mut ch) = (((u1 - u0) * ru).ceil(), ((v1 - v0) * rv).ceil());
    const MAX_SIDE: f64 = 4096.0;
    if cw > MAX_SIDE || ch > MAX_SIDE {
        let k = MAX_SIDE / cw.max(ch);
        (cw, ch) = ((cw * k).ceil(), (ch * k).ceil());
    }
    if !(cw >= 1.0 && ch >= 1.0) {
        return None;
    }
    let (cw, ch) = (cw as usize, ch as usize);
    let mut rgba = vec![0u8; cw * ch * 4];
    for (im, (pu, pv, lu, lv)) in run.iter().zip(parts) {
        let (w, h) = (im.raster.width as usize, im.raster.height as usize);
        // canvas pixels whose centre falls inside this piece
        let cx0 = (((pu - u0) / (u1 - u0)) * cw as f64).floor().max(0.0) as usize;
        let cx1 = ((((pu + lu - u0) / (u1 - u0)) * cw as f64).ceil() as usize).min(cw);
        // canvas row 0 is the far end of V (the top of the image)
        let cy0 = (((v1 - pv - lv) / (v1 - v0)) * ch as f64).floor().max(0.0) as usize;
        let cy1 = ((((v1 - pv) / (v1 - v0)) * ch as f64).ceil() as usize).min(ch);
        for cy in cy0..cy1 {
            let vv = v1 - (cy as f64 + 0.5) / ch as f64 * (v1 - v0);
            let t = (vv - pv) / lv;
            if !(0.0..1.0).contains(&t) {
                continue;
            }
            let sy = (((1.0 - t) * h as f64) as usize).min(h - 1);
            for cx in cx0..cx1 {
                let uu = u0 + (cx as f64 + 0.5) / cw as f64 * (u1 - u0);
                let sx_f = (uu - pu) / lu;
                if !(0.0..1.0).contains(&sx_f) {
                    continue;
                }
                let sx = ((sx_f * w as f64) as usize).min(w - 1);
                let Some(px) = im.raster.pixel(sx as u32, sy as u32) else { continue };
                if px[3] == 0 {
                    continue;
                }
                let i = (cy * cw + cx) * 4;
                if let Some(dst) = rgba.get_mut(i..i + 4) {
                    // source over what is there
                    let a = u32::from(px[3]);
                    for k in 0..3 {
                        dst[k] = ((u32::from(px[k]) * a + u32::from(dst[k]) * (255 - a)) / 255) as u8;
                    }
                    dst[3] = (a + u32::from(dst[3]) * (255 - a) / 255) as u8;
                }
            }
        }
    }
    let raster = cadaddy_render::images::Raster::new(cw as u32, ch as u32, rgba)?;
    let origin = (u.0 * u0 + v.0 * v0, u.1 * u0 + v.1 * v0);
    let ctm = M([u.0 * (u1 - u0), u.1 * (u1 - u0), v.0 * (v1 - v0), v.1 * (v1 - v0), origin.0, origin.1]);
    let order = run.last().map_or(first.order, |l| l.order);
    Some(ImageOut { ctm, raster: std::sync::Arc::new(raster), layer: first.layer.clone(), clip: first.clip.clone(), transp: first.transp, order })
}

/// The sheet number from the title block: the largest short text near the right or bottom edge
/// that looks like one (E-4, A-101, M2.1).
fn sheet_number(texts: &[TextOut], to_sheet: &dyn Fn(f64, f64) -> (f64, f64), sheet: (f64, f64)) -> Option<String> {
    sheet_number_index(texts, to_sheet, sheet).and_then(|i| texts.get(i)).map(|t| t.value.trim().to_string())
}

/// A device mark is never taller than this many times the page's median lettering (a sheet
/// number, a view title's bubble number is).
const MAX_TAG_HEIGHT_OVER_MEDIAN: f64 = 2.5;

/// The page's median text height (0 with no text: then no text is too tall).
fn median_text_height(texts: &[TextOut]) -> f64 {
    let mut h: Vec<f64> = texts.iter().map(|t| t.height).filter(|v| v.is_finite() && *v > 0.0).collect();
    h.sort_by(f64::total_cmp);
    h.get(h.len() / 2).copied().unwrap_or(f64::INFINITY)
}

/// Which text is the sheet's number: the tallest sheet-number-like text near the title block's
/// edge of the sheet.
fn sheet_number_index(texts: &[TextOut], to_sheet: &dyn Fn(f64, f64) -> (f64, f64), sheet: (f64, f64)) -> Option<usize> {
    texts
        .iter()
        .enumerate()
        .filter(|(_, t)| {
            let v = t.value.trim();
            let (x, y) = to_sheet(t.at.0, t.at.1);
            v.len() <= 8
                && v.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && v.chars().any(|c| c.is_ascii_digit())
                && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
                && (x > sheet.0 * 0.8 || y < sheet.1 * 0.2)
        })
        .max_by(|a, b| a.1.height.total_cmp(&b.1.height))
        .map(|(i, _)| i)
}

fn decode_pdf_string(b: &[u8]) -> String {
    if b.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> =
            b[2..].chunks(2).map(|c| u16::from_be_bytes([c.first().copied().unwrap_or(0), c.get(1).copied().unwrap_or(0)])).collect();
        String::from_utf16_lossy(&units)
    } else {
        b.iter().map(|c| win_ansi(u32::from(*c))).collect()
    }
}

/// Write each image as a PNG file at its path (in `folder`, created when missing).
#[cfg(not(target_arch = "wasm32"))]
fn write_images(folder: &str, images: &[(String, std::sync::Arc<cadaddy_render::images::Raster>)]) -> std::io::Result<usize> {
    std::fs::create_dir_all(folder)?;
    let mut n = 0;
    for (path, raster) in images {
        let png = raster.encode_png().ok_or_else(|| std::io::Error::other("PNG encoding failed"))?;
        std::fs::write(path, png)?;
        n += 1;
    }
    Ok(n)
}

#[cfg(target_arch = "wasm32")]
fn write_images(_folder: &str, _images: &[(String, std::sync::Arc<cadaddy_render::images::Raster>)]) -> std::io::Result<usize> {
    Err(std::io::Error::other("files can't be written on the web"))
}

/// PDFIMPORT's JSON options → the converted page and a report: `{page?, scale?: number | "auto",
/// layers?: "pdf" | "pen" | "object", whiteFills?, text?, join?, layout?, markups?, images?,
/// imageFolder?, imagePrefix?, fills?: "each" | "merge", scaleNotes?}` (`merge`: small fills as one hatch per
/// layer and colour, [`PdfOptions::merge_small_fills`]; `scaleNotes: false`, [`PdfOptions::scale_notes`]). Images are written as PNG files in `imageFolder` (created
/// when missing) and their pixels handed to the image cache, so they show at once.
pub fn read_json(bytes: &[u8], p: &serde_json::Value) -> std::result::Result<(Drawing, serde_json::Value), String> {
    let file_key = fingerprint(bytes);
    // a page read with no images is the same every time: a step that reads it again takes the
    // reading kept (Q6972: the build stage read one set's 136 pages 712 times)
    let pure = !p.get("images").and_then(serde_json::Value::as_bool).unwrap_or(true) && p.get("imageFolder").is_none();
    let key: PageKey = (file_key, bytes.len(), p.to_string());
    if pure && let Some(kept) = cached_page(&key) {
        return Ok((unshared(&kept.0), kept.1.clone()));
    }
    let started = std::time::Instant::now();
    #[cfg(test)]
    PAGE_READS.with(|n| n.set(n.get() + 1));
    let read = read_json_as(bytes, file_key, p)?;
    if pure && started.elapsed() >= PAGE_CACHE_MIN_READ {
        let read = std::sync::Arc::new(read);
        keep_page(key, std::sync::Arc::clone(&read));
        return Ok((unshared(&read.0), read.1.clone()));
    }
    Ok(read)
}

/// A copy of a kept page reading that shares no object, chunk or block with it (or with any
/// other copy): as a page read again from its file would be. Caches that know a drawing's
/// chunks by their identity (the selection index reuses an index's chunks and patches its tree)
/// then see each reader's drawing as its own, and what they give doesn't depend on which reads
/// were kept.
fn unshared(d: &Drawing) -> Drawing {
    fn store(s: &EntityStore) -> EntityStore {
        let mut out = EntityStore::new();
        for (_, items) in s.chunk_slices() {
            out.push_chunk(items.iter().map(|e| Entity::clone(e)).collect());
        }
        out
    }
    let mut c = d.clone();
    c.model = store(&d.model);
    c.blocks =
        d.blocks.iter().map(|(name, b)| (name.clone(), std::sync::Arc::new(Block { entities: store(&b.entities), ..Block::clone(b) }))).collect();
    for l in &mut c.layouts {
        l.entities = store(&l.entities);
    }
    c
}

/// A page read: the file's fingerprint and length, and the options asked (as JSON text).
type PageKey = (u64, usize, String);
type PageReading = std::sync::Arc<(Drawing, serde_json::Value)>;

/// Page readings kept for the steps that read a page again, the last used last; let go of at the
/// end of each job stage ([`clear_page_cache`]).
static PAGE_CACHE: std::sync::Mutex<Vec<(PageKey, PageReading)>> = std::sync::Mutex::new(Vec::new());

/// Pages read faster than this aren't kept (reading again costs less than holding them).
#[cfg(not(test))]
const PAGE_CACHE_MIN_READ: std::time::Duration = std::time::Duration::from_millis(20);
#[cfg(test)]
const PAGE_CACHE_MIN_READ: std::time::Duration = std::time::Duration::ZERO;

#[cfg(test)]
thread_local! {
    /// Pages read from their file on this thread by [`read_json`] (tests count them).
    pub(crate) static PAGE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
/// Most page readings kept, and the most objects they hold between them.
const PAGE_CACHE_PAGES: usize = 128;
const PAGE_CACHE_OBJECTS: usize = 1_000_000;

fn page_objects(r: &PageReading) -> usize {
    r.0.model.len().saturating_add(r.0.blocks.values().map(|b| b.entities.len()).sum::<usize>())
}

fn cached_page(key: &PageKey) -> Option<PageReading> {
    let mut cache = PAGE_CACHE.lock().ok()?;
    let i = cache.iter().position(|(k, _)| k == key)?;
    // the last used goes last: the first in the list is let go of first
    let hit = cache.remove(i);
    let r = std::sync::Arc::clone(&hit.1);
    cache.push(hit);
    Some(r)
}

fn keep_page(key: PageKey, reading: PageReading) {
    if page_objects(&reading) > PAGE_CACHE_OBJECTS {
        return;
    }
    let Ok(mut cache) = PAGE_CACHE.lock() else { return };
    if cache.iter().any(|(k, _)| *k == key) {
        return;
    }
    cache.push((key, reading));
    while cache.len() > PAGE_CACHE_PAGES || (cache.len() > 1 && cache.iter().map(|(_, r)| page_objects(r)).sum::<usize>() > PAGE_CACHE_OBJECTS) {
        cache.remove(0);
    }
}

/// Whether a page reading of `bytes` with options `p` is kept ([`read_json`]).
pub fn is_page_cached(bytes: &[u8], p: &serde_json::Value) -> bool {
    let key: PageKey = (fingerprint(bytes), bytes.len(), p.to_string());
    PAGE_CACHE.lock().is_ok_and(|cache| cache.iter().any(|(k, _)| *k == key))
}

fn read_json_as(bytes: &[u8], file_key: u64, p: &serde_json::Value) -> std::result::Result<(Drawing, serde_json::Value), String> {
    use serde_json::{Value, json};
    let mut o = PdfOptions::default();
    if let Some(n) = p.get("page").and_then(Value::as_u64) {
        o.page = u32::try_from(n.max(1)).unwrap_or(1);
    }
    o.scale = match p.get("scale") {
        Some(Value::Number(n)) => n.as_f64().filter(|k| k.is_finite() && *k > 0.0),
        Some(Value::String(s)) if !s.eq_ignore_ascii_case("auto") => Some(
            s.trim()
                .parse::<f64>()
                .ok()
                .or_else(|| parse_scale(s))
                .ok_or_else(|| format!("`scale` \"{s}\" isn't a number or a scale like 1/8\" = 1'-0\""))?,
        ),
        _ => None,
    };
    o.layers = match p.get("layers").and_then(Value::as_str).map(str::to_ascii_lowercase).as_deref() {
        Some("pen") => LayerMode::Pen,
        Some("object") => LayerMode::Object,
        Some("content") => LayerMode::Content,
        _ => LayerMode::Pdf,
    };
    let flag = |k: &str, d: bool| p.get(k).and_then(Value::as_bool).unwrap_or(d);
    o.white_fills = flag("whiteFills", false);
    o.masks = flag("masks", true);
    o.text = flag("text", true);
    o.join = flag("join", true);
    o.layout = flag("layout", true);
    o.markups = flag("markups", true);
    o.images = flag("images", true);
    o.recover_text = flag("recoverText", true);
    // PDFIMPORT brings one sheet in: an E sheet with a scale note comes in at that scale
    // (still reported do_not_scale + needs_registration) so it reads at building size.
    o.e_sheet_at_note_scale = true;
    o.merge_small_fills = p.get("fills").and_then(Value::as_str).is_some_and(|f| f.eq_ignore_ascii_case("merge"));
    o.scale_notes = flag("scaleNotes", true);
    o.picture_text = flag("pictureText", true);
    o.table_cells = flag("tableCells", false);
    o.image_folder = p.get("imageFolder").and_then(Value::as_str).map(str::trim).filter(|f| !f.is_empty()).map(str::to_string);
    if let Some(prefix) = p.get("imagePrefix").and_then(Value::as_str) {
        let clean: String = prefix.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.') { c } else { '_' }).collect();
        if !clean.trim().is_empty() {
            o.image_prefix = clean.trim().to_string();
        }
    }
    let mut r = read_as(bytes, file_key, &o).map_err(|e| e.to_string())?;
    let mut written = 0usize;
    if let Some(folder) = &o.image_folder
        && !r.images.is_empty()
    {
        match write_images(folder, &r.images) {
            Ok(n) => written = n,
            Err(e) => r.notes.push(format!("the image files couldn't be written to {folder}: {e}; the images show in this session only")),
        }
    }
    for (path, raster) in &r.images {
        cadaddy_render::images::insert(path, std::sync::Arc::clone(raster));
    }
    let report = json!({
        "pages": r.pages,
        "page": o.page,
        "sheet": [r.sheet.0, r.sheet.1],
        "scale": r.scale,
        "scaleSource": r.scale_source,
        "do_not_scale": r.do_not_scale,
        "needs_registration": r.needs_registration,
        "stats": r.stats,
        "ocr": {
            "clusters": r.ocr.clusters,
            "glyphs": r.ocr.glyphs,
            "recovered": r.ocr.words.len(),
            "noise_dropped": r.ocr.noise_dropped,
            "mean_confidence": (r.ocr.mean_confidence() * 1000.0).round() / 1000.0,
            "low_confidence": r.ocr.words.iter().filter(|w| w.confidence < 0.5).count(),
            "cells": r.ocr.cells,
            "cells_low": r.ocr.cells_low,
            "text_chars": r.ocr.text_chars,
            "stroke_chars": r.ocr.stroke_chars,
            "unconfirmed_chars": r.ocr.unconfirmed_chars,
            "stroke_share": (r.ocr.stroke_share() * 1000.0).round() / 1000.0,
            "lexicon": r.ocr.lexicon,
            "words": r.ocr.words.iter().take(500).map(|w| {
                let mut o = json!({"value": w.value, "at": [w.at.0, w.at.1], "confidence": (w.confidence * 1000.0).round() / 1000.0});
                if let (Some(read), Some(m)) = (&w.read_as, o.as_object_mut()) {
                    m.insert("read_as".into(), json!(read));
                }
                o
            }).collect::<Vec<_>>(),
        },
        "notes": r.notes,
        "layers": r.drawing.layers.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
        "imageFiles": written,
        "imageFolder": o.image_folder,
    });
    Ok((r.drawing, report))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_layers_the_import_puts_no_drawing_on() {
        use super::{ContentClass, MASK_LAYER, OCR_REVIEW_LAYER, SHX_SOURCE_LAYER, content_class_layer, is_non_drawing_layer};
        for c in [ContentClass::Text, ContentClass::TitleBlock, ContentClass::Hatch] {
            assert!(is_non_drawing_layer(content_class_layer(c)), "{c:?}");
        }
        for l in [MASK_LAYER, SHX_SOURCE_LAYER, OCR_REVIEW_LAYER, "defpoints"] {
            assert!(is_non_drawing_layer(l), "{l}");
        }
        for c in [ContentClass::Wall, ContentClass::Geometry, ContentClass::Anno, ContentClass::Grid, ContentClass::Symbol] {
            assert!(!is_non_drawing_layer(content_class_layer(c)), "{c:?}");
        }
    }

    #[test]
    fn a_numbers_look_alikes_after_its_letters_are_digits() {
        let g = |ch: char, alt: Option<char>| MatchedGlyph {
            ch,
            alt,
            bb: [0.0; 4],
            indices: Vec::new(),
            pen: Pen { rgb: [0, 0, 0], lw: 0, transp: 0 },
            confidence: 0.8,
            straight: false,
            ring: false,
            slant: 0.0,
        };
        let settle = |glyphs: &[MatchedGlyph]| -> String {
            let mut word: Vec<(&MatchedGlyph, char)> = glyphs.iter().map(|m| (m, m.ch)).collect();
            settle_look_alikes(&mut word);
            word.iter().map(|(_, c)| *c).collect()
        };
        let one = || g('1', Some('I'));
        let ring = || g('O', Some('0'));
        // a sheet number: its letters sure, its number's 1s read as digits first
        assert_eq!(settle(&[g('X', None), g('A', None), one(), ring(), one()]), "XA101");
        assert_eq!(settle(&[g('E', None), g('2', Some('Z')), ring(), one()]), "E201");
        // words keep their letters: a ring alone says nothing, and a letter after it ends no number
        assert_eq!(settle(&[g('T', None), ring(), ring()]), "TOO");
        assert_eq!(settle(&[g('R', None), ring(), ring(), g('F', None)]), "ROOF");
        assert_eq!(settle(&[g('T', None), ring()]), "TO");
        assert_eq!(settle(&[]), "");
    }

    #[test]
    fn specks_stacked_after_a_line_are_dropped_and_its_punctuation_kept() {
        let g = |ch: char, bb: [f64; 4]| MatchedGlyph {
            ch,
            alt: None,
            bb,
            indices: Vec::new(),
            pen: Pen { rgb: [0, 0, 0], lw: 0, transp: 0 },
            confidence: 0.8,
            straight: false,
            ring: false,
            slant: 0.0,
        };
        let read = |glyphs: &[MatchedGlyph]| -> String {
            let mut run: Vec<&MatchedGlyph> = glyphs.iter().collect();
            drop_stacked_specks(&mut run);
            run.iter().map(|g| g.ch).collect()
        };
        let letters = [g('A', [0.0, 0.0, 30.0, 46.0]), g('1', [36.0, 0.0, 66.0, 46.0])];
        // the letters of a turned line beside it, one above the other
        let mut turned = letters.to_vec();
        turned.extend([g('\'', [80.0, 10.0, 90.0, 18.0]), g('.', [80.0, 25.0, 90.0, 32.0]), g('.', [81.0, 40.0, 89.0, 47.0])]);
        assert_eq!(read(&turned), "A1");
        // a period and a quote, and an ellipsis, run along the line
        let mut ending = letters.to_vec();
        ending.extend([g('.', [68.0, 0.0, 72.0, 4.0]), g('\'', [74.0, 36.0, 77.0, 46.0])]);
        assert_eq!(read(&ending), "A1.'");
        let mut dots = letters.to_vec();
        dots.extend([g('.', [68.0, 0.0, 72.0, 4.0]), g('.', [74.0, 0.0, 78.0, 4.0]), g('.', [80.0, 0.0, 84.0, 4.0])]);
        assert_eq!(read(&dots), "A1...");
        // specks alone are left to the noise rules
        assert_eq!(read(&turned[2..]), "'..");
        assert_eq!(read(&[]), "");
    }

    #[test]
    fn a_rotated_pages_drawing_is_held_against_the_sheet_as_displayed() {
        // A 36 x 24 sheet stored upright at 24 x 36 and turned 270: raw (x, y) shows at (2592 - y, x).
        let to_sheet = |x: f64, y: f64| ((2592.0 - y) / 72.0, x / 72.0);
        let stroke = |pts: Vec<(f64, f64)>| Stroke {
            pts,
            closed: false,
            pen: Pen { rgb: [0, 0, 0], lw: 17, transp: 0 },
            layer: None,
            curve_loop: false,
            curved_loop: false,
            order: 0,
        };
        let none = HashSet::new();
        // In the left third as displayed, its raw y past the displayed sheet's height: the plan.
        let plan = stroke(vec![(800.0, 2000.0), (800.0, 2100.0)]);
        assert_ne!(classify_stroke(&plan, (36.0, 24.0), &none, &to_sheet), ContentClass::TitleBlock);
        // By the right edge as displayed: the title block.
        let title = stroke(vec![(800.0, 20.0), (800.0, 60.0)]);
        assert_eq!(classify_stroke(&title, (36.0, 24.0), &none, &to_sheet), ContentClass::TitleBlock);
    }

    use super::*;

    #[test]
    fn readings_no_hidden_string_confirms_and_no_word_are_kept_for_review() {
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let hidden = TextOut {
            at: (100.0, 100.0),
            end: (130.0, 100.0),
            height: 6.0,
            rotation: 0.0,
            width_factor: 1.0,
            value: "Hello".into(),
            pen,
            layer: Some(HIDDEN_TEXT_LAYER.into()),
            style: None,
            order: 0,
        };
        let read = |v: &str, at: (f64, f64)| RecoveredText {
            at,
            height: 6.0,
            value: v.into(),
            stroke_indices: HashSet::new(),
            pen,
            layer: None,
            unconfirmed: false,
            confidence: Some(0.9),
            review: false,
            strokes_stay: false,
            rotation: 0.0,
            in_cell: false,
            read_as: None,
        };
        let ocr = vec![read("U", (300.0, 300.0)), read("M L#.'", (320.0, 300.0)), read("151", (400.0, 300.0)), read("A-1", (420.0, 300.0))];
        let kept = settle_ocr(ocr, &[hidden], &[], &HashSet::new(), &mut []).kept;
        let review: Vec<(&str, bool)> = kept.iter().map(|r| (r.value.as_str(), r.review)).collect();
        assert_eq!(review, [("U", true), ("M L#.'", true), ("151", false), ("A-1", false)]);
        // At the page's lettering height these are lettering: their strokes leave the plan.
        assert!(kept.iter().all(|r| !r.strokes_stay));
        // A page with no hidden text keeps its readings as lettering (its sheets register by them).
        let kept = settle_ocr(vec![read("U", (300.0, 300.0))], &[], &[], &HashSet::new(), &mut []).kept;
        assert!(kept.iter().all(|r| !r.review));
        // A reading of a hidden string's own words is lettering: its strokes are the text's.
        let on_it = read("Hello", (102.0, 100.5));
        let hidden2 = TextOut {
            at: (100.0, 100.0),
            end: (130.0, 100.0),
            height: 6.0,
            rotation: 0.0,
            width_factor: 1.0,
            value: "Hello".into(),
            pen,
            layer: Some(HIDDEN_TEXT_LAYER.into()),
            style: None,
            order: 0,
        };
        // Far taller than the page's lettering (its hidden string's 6) they are walls misread:
        // strokes stay, the marks' sooner than a word's.
        let tall = |v: &str, h: f64| RecoveredText { height: h, ..read(v, (500.0, 300.0)) };
        let readings = vec![on_it, tall("T1", 12.0), tall("T1", 18.0), tall("--O'", 12.0), tall("--O'", 8.0)];
        let note = |at: (f64, f64), layer: Option<String>, value: &str| TextOut {
            at,
            end: (at.0 + 30.0, at.1),
            height: 6.0,
            rotation: 0.0,
            width_factor: 1.0,
            value: value.into(),
            pen,
            layer,
            style: None,
            order: 0,
        };
        let mut lettered: Vec<TextOut> = (0..OCR_REAL_TEXT_LIMIT).map(|i| note((1000.0 + i as f64 * 50.0, 900.0), None, "NOTE")).collect();
        lettered.push(hidden2);
        let kept = settle_ocr(readings, &lettered, &[], &HashSet::new(), &mut []).kept;
        let stay: Vec<(&str, bool)> = kept.iter().map(|r| (r.value.as_str(), r.strokes_stay)).collect();
        assert_eq!(stay, [("Hello", false), ("T1", false), ("T1", true), ("--O'", true), ("--O'", false)]);
    }

    #[test]
    fn a_text_stretched_across_the_number_range_does_not_overflow_the_lettering_search() {
        // Hostile coordinates: a text box from -1e300 to 1e300 beside a short stroke. The grid
        // span round it saturates and is skipped; nothing overflows.
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let stroke =
            Stroke { pts: vec![(100.0, 100.0), (104.0, 104.0)], closed: false, pen, layer: None, curve_loop: false, curved_loop: false, order: 0 };
        let far = TextOut {
            at: (-1e300, 100.0),
            end: (1e300, 100.0),
            height: 6.0,
            rotation: 0.0,
            width_factor: 1.0,
            value: "FAR".into(),
            pen,
            layer: None,
            style: None,
            order: 0,
        };
        assert!(recover_shx_fallback(&[stroke], &[far], (11.0, 8.5)).is_empty());
    }

    #[test]
    fn readings_far_taller_than_a_real_text_pages_lettering_are_flagged_or_dropped() {
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let note = |i: usize, height: f64| TextOut {
            at: (1000.0 + i as f64 * 50.0, 900.0),
            end: (1030.0 + i as f64 * 50.0, 900.0),
            height,
            rotation: 0.0,
            width_factor: 1.0,
            value: "NOTE".into(),
            pen,
            layer: None,
            style: None,
            order: 0,
        };
        // A page lettered in real 5 pt text with one 12 pt title, and no hidden text.
        let mut texts: Vec<TextOut> = (0..OCR_REAL_TEXT_LIMIT).map(|i| note(i, 5.0)).collect();
        texts.push(note(OCR_REAL_TEXT_LIMIT, 12.0));
        let read = |v: &str, h: f64| RecoveredText {
            at: (100.0, 100.0),
            height: h,
            value: v.into(),
            stroke_indices: HashSet::new(),
            pen,
            layer: None,
            unconfirmed: true,
            confidence: Some(0.9),
            review: false,
            strokes_stay: false,
            rotation: 0.0,
            in_cell: false,
            read_as: None,
        };
        let readings = vec![read("268", 5.0), read("--.'", 5.0), read("Q7K", 30.0), read("--.'", 30.0), read("905Z", 49.0), read("-L-", 60.0)];
        let s = settle_ocr(readings, &texts, &[], &HashSet::new(), &mut []);
        let kept: Vec<(&str, bool)> = s.kept.iter().map(|r| (r.value.as_str(), r.review)).collect();
        // At the page's lettering height every reading stays lettering (its sheets register by
        // them); far taller, one that reads like no word is flagged for review; more than four
        // times the page's tallest text (12 pt), none is drawn.
        assert_eq!(kept, [("268", false), ("--.'", false), ("Q7K", false), ("--.'", true)]);
        assert_eq!(s.outsized, 2);
        // A page with little real text has no lettering to measure by: it keeps them all.
        let few: Vec<TextOut> = (0..3).map(|i| note(i, 5.0)).collect();
        let s = settle_ocr(vec![read("--.'", 30.0), read("-L-", 60.0)], &few, &[], &HashSet::new(), &mut []);
        assert_eq!(s.kept.len(), 2);
        assert_eq!(s.outsized, 0);
    }

    #[test]
    fn scale_notes() {
        assert_eq!(parse_scale("SCALE: 1/8\" = 1'-0\""), Some(96.0));
        assert_eq!(parse_scale("1/4\"=1'-0\""), Some(48.0));
        assert_eq!(parse_scale("3/16\" = 1'-0\""), Some(64.0));
        assert_eq!(parse_scale("1 1/2\" = 1'-0\""), Some(8.0));
        assert_eq!(parse_scale("1\" = 20'"), Some(240.0));
        assert_eq!(parse_scale("1:100"), Some(100.0));
        assert_eq!(parse_scale("NOT TO SCALE"), None);
    }

    #[test]
    fn rectangular_clips_cut_lines_and_fills() {
        let r = [0.0, 0.0, 10.0, 10.0];
        let pieces = clip_polyline(&[(-5.0, 5.0), (5.0, 5.0), (5.0, 15.0)], r);
        assert_eq!(pieces, vec![vec![(0.0, 5.0), (5.0, 5.0), (5.0, 10.0)]]);
        assert!(clip_polyline(&[(20.0, 20.0), (30.0, 30.0)], r).is_empty());
        let poly = clip_polygon(&[(-5.0, -5.0), (5.0, -5.0), (5.0, 5.0), (-5.0, 5.0)], r);
        assert_eq!(bbox(&[poly]), Some([0.0, 0.0, 5.0, 5.0]));
        assert_eq!(clip_rect(&[vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]]), Some(r));
        assert_eq!(clip_rect(&[vec![(0.0, 0.0), (10.0, 0.0), (5.0, 10.0)]]), None);
    }

    #[test]
    fn letters_placed_one_by_one_join_into_words() {
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let t = |x: f64, v: &str| TextOut {
            at: (x, 0.0),
            end: (x + 6.0, 0.0),
            height: 7.16,
            rotation: 0.0,
            width_factor: 1.0,
            value: v.into(),
            pen,
            layer: None,
            style: None,
            order: 0,
        };
        // "Ti" + "lt" touching, then a space-wide gap, then "=0"; a far one stays apart
        let m = merge_texts(vec![t(0.0, "T"), t(6.0, "i"), t(12.0, "lt"), t(21.0, "=0"), t(200.0, "X")]);
        let v: Vec<&str> = m.iter().map(|t| t.value.as_str()).collect();
        assert_eq!(v, ["Tilt =0", "X"]);
    }

    #[test]
    fn lineweights_snap_to_standard_values() {
        assert_eq!(lineweight(0.0), 0);
        assert_eq!(lineweight(0.24), 9);
        assert_eq!(lineweight(1.2), 40);
    }

    /// The page's strokes joined as the reader joins them.
    fn joined(strokes: Vec<Stroke>) -> Vec<Stroke> {
        let apart = door_swings_apart(&strokes);
        join(strokes, &apart)
    }

    /// A room's inner face in one pen, with a door in its bottom side's gap (hinge `h`, the gap
    /// `w` wide): the swing as a flattened curve from the jamb across the gap to the open leaf.
    fn room_with_door(leaf: bool, w: f64) -> Vec<Stroke> {
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let st = |pts: Vec<(f64, f64)>| Stroke { pts, closed: false, pen, layer: None, curve_loop: false, curved_loop: false, order: 0 };
        let h = (40.0, 10.0);
        let mut v = vec![
            st(vec![(10.0, 10.0), h]),
            st(vec![(h.0 + w, 10.0), (110.0, 10.0)]),
            st(vec![(110.0, 10.0), (110.0, 90.0)]),
            st(vec![(110.0, 90.0), (10.0, 90.0)]),
            st(vec![(10.0, 90.0), (10.0, 10.0)]),
        ];
        let swing: Vec<(f64, f64)> =
            (0..=8).map(|i| (f64::from(i) * 11.25f64).to_radians()).map(|a| (h.0 + w * a.cos(), h.1 + w * a.sin())).collect();
        v.push(st(swing));
        if leaf {
            v.push(st(vec![h, (h.0, h.1 + w)]));
        }
        v
    }

    #[test]
    fn a_door_swing_and_its_leaf_stay_apart_from_the_walls_they_touch() {
        for leaf in [true, false] {
            let joined = joined(room_with_door(leaf, 30.0));
            // The faces join into one outline open at the door; the swing (and the leaf) stay
            // their own strokes: no closed outline runs round the swing.
            assert!(joined.iter().all(|s| !s.closed), "leaf {leaf}: {:?}", joined.iter().map(|s| s.pts.len()).collect::<Vec<_>>());
            assert_eq!(joined.iter().filter(|s| s.pts.len() == 9).count(), 1, "leaf {leaf}: the swing alone");
            assert_eq!(joined.len(), if leaf { 3 } else { 2 }, "leaf {leaf}");
            if leaf {
                assert!(joined.iter().any(|s| s.pts == vec![(40.0, 10.0), (40.0, 40.0)]), "the leaf alone");
            }
        }
    }

    #[test]
    fn a_round_corner_or_a_short_curve_still_joins() {
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let st = |pts: Vec<(f64, f64)>| Stroke { pts, closed: false, pen, layer: None, curve_loop: false, curved_loop: false, order: 0 };
        // A rounded corner: a quarter circle whose centre is no end of any line.
        let corner: Vec<(f64, f64)> =
            (0..=8).map(|i| (f64::from(i) * 11.25f64).to_radians()).map(|a| (90.0 + 10.0 * a.cos(), 90.0 + 10.0 * a.sin())).collect();
        let strokes = vec![
            st(vec![(0.0, 0.0), (100.0, 0.0)]),
            st(vec![(100.0, 0.0), (100.0, 90.0)]),
            st(corner),
            st(vec![(90.0, 100.0), (0.0, 100.0)]),
            st(vec![(0.0, 100.0), (0.0, 0.0)]),
        ];
        let joined = joined(strokes);
        assert_eq!(joined.len(), 1);
        assert!(joined.first().is_some_and(|s| s.closed));
        // Not a swing: a third of a circle, a wiggle, a line.
        let arc = |deg: f64| -> Vec<(f64, f64)> {
            (0..=8).map(|i| (f64::from(i) * deg / 8.0).to_radians()).map(|a| (10.0 * a.cos(), 10.0 * a.sin())).collect()
        };
        assert!(swing_arc(&st(arc(90.0))).is_some());
        assert!(swing_arc(&st(arc(120.0))).is_none());
        assert!(swing_arc(&st(arc(30.0))).is_none());
        assert!(swing_arc(&st(vec![(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)])).is_none());
    }

    #[test]
    fn touching_pieces_join_and_round_loops_become_circles() {
        let pen = Pen { rgb: [0, 0, 0], lw: 25, transp: 0 };
        // a circle drawn as 24 separate chords
        let pts: Vec<(f64, f64)> =
            (0..=24).map(|i| (f64::from(i) * std::f64::consts::TAU / 24.0).sin_cos()).map(|(s, c)| (10.0 + 5.0 * c, 10.0 + 5.0 * s)).collect();
        let strokes: Vec<Stroke> = pts
            .windows(2)
            .map(|w| Stroke { pts: w.to_vec(), closed: false, pen, layer: None, curve_loop: false, curved_loop: false, order: 0 })
            .collect();
        // a faceplate: two arcs of one circle and two short sides is not a circle
        let lens: Vec<(f64, f64)> = (0..=8)
            .map(|i| (f64::from(i) / 8.0 * 1.2 - 0.6 + std::f64::consts::FRAC_PI_2).sin_cos())
            .map(|(s, c)| (5.0 * c, 5.0 * s))
            .chain((0..=8).map(|i| (f64::from(i) / 8.0 * 1.2 - 0.6 - std::f64::consts::FRAC_PI_2).sin_cos()).map(|(s, c)| (5.0 * c, 5.0 * s)))
            .collect();
        assert!(as_circle(&Stroke { pts: lens, closed: true, pen, layer: None, curve_loop: false, curved_loop: false, order: 0 }).is_none());
        let joined = joined(strokes);
        assert_eq!(joined.len(), 1);
        let c = joined.first().and_then(as_circle);
        assert!(c.is_some_and(|((x, y), r)| (x - 10.0).abs() < 0.01 && (y - 10.0).abs() < 0.01 && (r - 5.0).abs() < 0.05), "{c:?}");
    }

    /// Q6972: a step that reads a page again (the build stage read one set's pages five times
    /// each) takes the reading kept: the same drawing and report, the file not read again. Other
    /// options are another reading; a read that draws images is never kept.
    #[test]
    fn a_page_read_again_with_the_same_options_is_not_read_again() {
        // a page of its own, so no other test has read this file
        let pdf = pdf_with(b"q 0 0 0 RG 1 w 72 72 m 333 77 l S BT /F1 12 Tf 90 300 Td (KEPT PAGE 7) Tj ET Q");
        let reads = || PAGE_READS.with(std::cell::Cell::get);
        let opts = serde_json::json!({"page": 1, "text": true, "images": false});
        let n = reads();
        let (first, report) = read_json(&pdf, &opts).expect("read");
        assert_eq!(reads() - n, 1);
        assert!(is_page_cached(&pdf, &opts));
        let (again, report_again) = read_json(&pdf, &opts).expect("read");
        assert_eq!(reads() - n, 1, "read once");
        assert_eq!(report_again, report);
        assert_eq!(again.model.len(), first.model.len());
        let texts = |d: &Drawing| -> Vec<String> {
            d.model
                .iter()
                .filter_map(|e| match &e.kind {
                    EntityKind::Text(t) => Some(t.value.clone()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(texts(&again), texts(&first));
        // each reader's drawing its own: no chunk shared with another reader's
        assert!(!again.model.same_as(&first.model));
        let chunks = |d: &Drawing| d.model.chunk_slices().map(|(k, _)| k).collect::<Vec<_>>();
        assert!(chunks(&again).iter().all(|k| !chunks(&first).contains(k)));
        let (third, _) = read_json(&pdf, &opts).expect("read");
        assert!(chunks(&third).iter().all(|k| !chunks(&again).contains(k)));
        assert_eq!(reads() - n, 1, "still read once");
        assert!(texts(&first).iter().any(|t| t == "KEPT PAGE 7"), "{:?}", texts(&first));
        // other options: read
        let (_, _) = read_json(&pdf, &serde_json::json!({"page": 1, "text": true, "images": false, "recoverText": false})).expect("read");
        assert_eq!(reads() - n, 2);
        // images drawn (and maybe written): read each time
        let with_images = serde_json::json!({"page": 1, "text": true, "images": true});
        let _ = read_json(&pdf, &with_images).expect("read");
        let _ = read_json(&pdf, &with_images).expect("read");
        assert_eq!(reads() - n, 4);
        assert!(!is_page_cached(&pdf, &with_images));
    }

    /// A hand-written one-page PDF: a stroked line, a rectangle, a white mask, text and a scale note.
    fn sample_pdf() -> Vec<u8> {
        pdf_with(b"q 0 0 0 RG 1.2 w 72 72 m 144 72 l S 0.5 0.5 0.5 RG 72 100 72 36 re S 0.1 0.1 0.1 RG 72 400 m 144 400 l S 1 1 1 rg 200 200 20 20 re f BT /F1 12 Tf 72 300 Td (PANEL A) Tj ET BT 3 Tr /F1 12 Tf 72 500 Td (SEARCH ONLY) Tj ET BT /F1 8 Tf 72 280 Td (SCALE: 1/4\" = 1'-0\") Tj ET Q")
    }

    /// A one-page 11×8.5 PDF around a content stream.
    fn pdf_with(content: &[u8]) -> Vec<u8> {
        let mut objs: Vec<String> = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 792 612] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".into(),
            String::new(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        ];
        objs[3] = format!("<< /Length {} >>\nstream\n{}\nendstream", content.len(), String::from_utf8_lossy(content));
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{}\nendobj\n", i + 1, o).as_bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for off in offsets {
            pdf.extend(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        pdf
    }

    #[test]
    fn reads_lines_text_scale_and_layout() {
        // Pen mode: the default Pdf-mode now falls back to Content for non-OCG PDFs, but this
        // test checks pen-based layer names like PDF-BLACK-0.40.
        let r = read(&sample_pdf(), &PdfOptions { layers: LayerMode::Pen, ..PdfOptions::default() });
        let r = match r {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        assert_eq!(r.scale, 48.0, "{}", r.scale_source);
        // What the user adds next is sized for the sheet's scale.
        let h = &r.drawing.header;
        assert_eq!((h.f64("DIMSCALE", 1.0), h.f64("TEXTSIZE", 0.0)), (48.0, 4.5));
        assert!(h.str("CANNOSCALE", "").starts_with("1/4\""), "{}", h.str("CANNOSCALE", ""));
        assert_eq!(r.sheet, (11.0, 8.5));
        let ents: Vec<_> = r.drawing.model.iter().collect();
        // the black line: 1"..2" at 1" up on the sheet, × 48
        assert!(ents.iter().any(
            |e| matches!(&e.kind, EntityKind::Line(l) if (l.a.x - 48.0).abs() < 1e-6 && (l.b.x - 96.0).abs() < 1e-6 && (l.a.y - 48.0).abs() < 1e-6)
        ));
        assert!(ents.iter().any(|e| matches!(&e.kind, EntityKind::LwPolyline(p) if p.closed && p.vertices.len() == 4)));
        assert!(ents.iter().any(|e| matches!(&e.kind, EntityKind::Text(t) if t.value == "PANEL A" && t.style == "PDF-Arial")));
        assert!(r.drawing.text_styles.iter().any(|st| st.name == "PDF-Arial" && st.font == "arial.ttf"));
        // invisible text is kept, on its own layer that is off
        assert!(
            r.drawing.model.iter().any(|e| e.common.layer == HIDDEN_TEXT_LAYER && matches!(&e.kind, EntityKind::Text(t) if t.value == "SEARCH ONLY"))
        );
        assert!(r.drawing.layers.iter().any(|l| l.name == HIDDEN_TEXT_LAYER && !l.on));
        // condensed and other families keep their own files, so the text keeps its width
        assert_eq!(ttf_style("KLEEBE+ArialNarrow,Bold"), Some(("PDF-ArialNarrow-Bold".into(), "arialnb.ttf".into())));
        assert_eq!(ttf_style("ArialNarrow"), Some(("PDF-ArialNarrow".into(), "arialn.ttf".into())));
        assert_eq!(ttf_style("Swiss721BT-Bold"), Some(("PDF-Arial-Bold".into(), "arialbd.ttf".into())));
        assert_eq!(ttf_style("TKHEYN+TwCenMT"), Some(("PDF-TwCenMT".into(), "tcm_____.ttf".into())));
        assert_eq!(ttf_style("BradleyHandITC"), Some(("PDF-BradleyHandITC".into(), "bradhitc.ttf".into())));
        assert!(!ents.iter().any(|e| matches!(e.kind, EntityKind::Hatch(_))), "the white mask is no solid fill");
        assert!(ents.iter().any(|e| matches!(&e.kind, EntityKind::Wipeout(w) if w.boundary.len() == 4)), "it is a wipeout");
        // black lines on a pen layer shown in colour 7
        assert!(r.drawing.layers.iter().any(|l| l.name == "PDF-BLACK-0.40" && l.color == Color::Index(7)));
        // near-black greys too, or they vanish on the dark screen
        assert!(r.drawing.layers.iter().any(|l| l.name.starts_with("PDF-GRAY10") && l.color == Color::Index(7)), "{:?}", r.drawing.layers);
        assert!(
            r.drawing.layers.iter().any(|l| l.name.starts_with("PDF-GRAY50") && l.color == Color::True(Rgb(128, 128, 128))),
            "{:?}",
            r.drawing.layers
        );
        assert!(r.drawing.layouts.first().is_some_and(|l| l.entities.iter().any(|e| matches!(e.kind, EntityKind::Viewport(_)))));
    }

    #[test]
    fn white_paper_images_become_wipeouts() {
        // two 2×2 RGB images: one near-white (JPEG-white 254), one with a black pixel
        let content = b"q 100 0 0 100 300 300 cm BI /W 2 /H 2 /CS /RGB /BPC 8 /F /AHx ID fefefefefefefefefefefefe> EI Q \
            q 100 0 0 100 500 300 cm BI /W 2 /H 2 /CS /RGB /BPC 8 /F /AHx ID 000000fefefefefefefefefe> EI Q";
        let r = match read(&pdf_with(content), &PdfOptions::default()) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        let images = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Image(_))).count();
        let masks = r.drawing.model.iter().filter(|e| matches!(&e.kind, EntityKind::Wipeout(w) if w.boundary.len() == 4)).count();
        assert_eq!((images, masks), (1, 1));
        assert!(blank_paper(&[254, 254, 254, 255]) && !blank_paper(&[254, 254, 254, 0]) && !blank_paper(&[]));
    }

    /// A white mask over the box `[x0, y0, x1, y1]`, painted `order`th.
    fn white_box(b: [f64; 4], order: usize) -> Fill {
        let loops = vec![vec![(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])]];
        Fill { loops, pen: Pen { rgb: [255, 255, 255], lw: 0, transp: 0 }, layer: None, order, even_odd: false, under: false }
    }

    fn mask_boxes(masks: &[Fill]) -> Vec<[f64; 4]> {
        let mut b: Vec<[f64; 4]> = masks.iter().filter_map(|m| bbox(&m.loops)).collect();
        b.sort_by(|p, q| p.iter().zip(q).map(|(x, y)| x.total_cmp(y)).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal));
        b
    }

    #[test]
    fn a_white_fill_far_bigger_than_the_page_reads_in_bounded_memory() {
        // One white fill ten million points across (each side 300,000 grid cells) once took a grid
        // entry for every cell it covered: gigabytes, then an allocation abort no guard can catch.
        let content = b"1 1 1 rg -5000000 -5000000 10000000 10000000 re f \
            0 0 0 RG 1 w 100 100 m 101 104 l S 200 100 m 201 104 l S 300 300 m 340 300 l S \
            1 1 1 rg -3000000 200 6000000 20 re f 400 -2000000 10 4000000 re f";
        let started = std::time::Instant::now();
        let r = match read(&pdf_with(content), &PdfOptions::default()) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        assert!(started.elapsed().as_secs() < 20, "took {:?}", started.elapsed());
        // the strokes stay and stay visible: they are painted over the whole-page fill and under
        // nothing, so it isn't merged with the two masks painted after them (Q6743)
        assert!(r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))).count() >= 3);
        assert_eq!(lines_hidden(&r.drawing), 0, "{:?}", r.stats);
        let wipeouts = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Wipeout(_))).count();
        assert_eq!(wipeouts, 3, "{:?}", r.stats);
    }

    #[test]
    fn oversized_masks_group_with_the_masks_they_share_a_cell_with() {
        // 11x8.5 page: grid cells 30.6 points, adjacency pad half a cell
        let (sheet, page) = ((11.0, 8.5), [0.0, 0.0, 792.0, 612.0]);
        // a huge fill takes in a small mask inside it
        let masks = vec![white_box([-5.0e6, -5.0e6, 5.0e6, 5.0e6], 1), white_box([100.0, 100.0, 110.0, 110.0], 2)];
        let (out, capped) = reduce_masks(masks, &[], &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!((mask_boxes(&out), capped), (vec![[-5.0e6, -5.0e6, 5.0e6, 5.0e6]], false));
        // a fill over 140 cells of the page (compared with every mask, not gridded) keeps the grid's
        // rule: a mask 5 points off but in the next cell column stays apart, as one far away does,
        // and one overlapping it joins it
        let big = [0.0, 0.0, 425.0, 300.0];
        let masks = vec![
            white_box(big, 1),
            white_box([430.0, 100.0, 440.0, 110.0], 2),
            white_box([700.0, 500.0, 710.0, 510.0], 3),
            white_box([420.0, 290.0, 424.0, 310.0], 4),
        ];
        let (out, capped) = reduce_masks(masks, &[], &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert!(!capped);
        assert_eq!(mask_boxes(&out), vec![[0.0, 0.0, 425.0, 310.0], [430.0, 100.0, 440.0, 110.0], [700.0, 500.0, 710.0, 510.0]]);
        // a mask whose box misses the page entirely still lands in a bounded set of cells
        let masks = vec![white_box([1.0e9, 1.0e9, 2.0e9, 2.0e9], 1), white_box([1.5e9, 1.5e9, 1.6e9, 1.6e9], 2)];
        let (out, _) = reduce_masks(masks, &[], &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!(mask_boxes(&out), vec![[1.0e9, 1.0e9, 2.0e9, 2.0e9]]);
    }

    #[test]
    fn mask_grouping_stops_at_its_pair_cap_and_keeps_the_rest_as_drawn() {
        let (sheet, page) = ((11.0, 8.5), [0.0, 0.0, 792.0, 612.0]);
        // 30 overlapping masks in one grid cell, beside a line so the group is worth keeping
        let masks = || (0..30).map(|i| white_box([100.0 + i as f64 * 0.5, 100.0, 104.0 + i as f64 * 0.5, 104.0], i)).collect::<Vec<_>>();
        let pen = Pen { rgb: [0, 0, 0], lw: 25, transp: 0 };
        let line =
            [Stroke { pts: vec![(100.0, 98.0), (120.0, 98.0)], closed: false, pen, layer: None, curve_loop: false, curved_loop: false, order: 99 }];
        let (all, capped) = reduce_masks(masks(), &line, &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!((mask_boxes(&all), capped), (vec![[100.0, 100.0, 118.5, 104.0]], false));
        let (some, capped) = reduce_masks(masks(), &line, &[], &[], &[], sheet, page, 10);
        assert!(capped);
        assert!(some.len() > 1 && some.len() < 30, "{}", some.len());
        // nothing the page hides is lost: every mask lies inside one that is kept
        for m in mask_boxes(&masks()) {
            assert!(mask_boxes(&some).iter().any(|k| k[0] <= m[0] && k[1] <= m[1] && k[2] >= m[2] && k[3] >= m[3]), "{m:?}");
        }
    }

    /// Lines and polylines a wipeout painted after them covers wholly (the drawing's object order
    /// is its painting order).
    fn lines_hidden(d: &Drawing) -> usize {
        let pts = |k: &EntityKind| -> Vec<Vec2> {
            match k {
                EntityKind::Line(l) => vec![Vec2::new(l.a.x, l.a.y), Vec2::new(l.b.x, l.b.y)],
                EntityKind::LwPolyline(p) => p.vertices.iter().map(|v| v.p).collect(),
                _ => Vec::new(),
            }
        };
        let ents: Vec<_> = d.model.iter().collect();
        let mut hidden = 0;
        for (i, e) in ents.iter().enumerate() {
            let p = pts(&e.kind);
            if p.is_empty() {
                continue;
            }
            let covered = ents.iter().skip(i + 1).any(|w| match &w.kind {
                EntityKind::Wipeout(w) => {
                    let (x0, x1) = w.boundary.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v.x), b.max(v.x)));
                    let (y0, y1) = w.boundary.iter().fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v.y), b.max(v.y)));
                    p.iter().all(|v| v.x >= x0 && v.x <= x1 && v.y >= y0 && v.y <= y1)
                }
                _ => false,
            });
            hidden += usize::from(covered);
        }
        hidden
    }

    #[test]
    fn a_white_background_the_size_of_the_view_never_covers_the_plan_painted_on_it() {
        // A plan view painted on a white box first (a background), then its ceiling grid and
        // fixtures, then small white masks behind two tags inside it. The masks are near the
        // background, so they were grouped with it into one box painted last: the whole interior
        // went blank (Q6743). Paint order rules: what is painted after a fill stays above it.
        let content = b"1 1 1 rg 100 100 500 350 re f             0 0 0 RG 1 w 120 150 m 580 150 l S 120 250 m 580 250 l S 120 350 m 580 350 l S             200 120 m 200 430 l S 400 120 m 400 430 l S 300 200 20 10 re S             1 1 1 rg 305 300 12 8 re f 505 300 12 8 re f             0 0 0 RG 306 302 m 316 306 l S 506 302 m 516 306 l S";
        let r = match read(&pdf_with(content), &PdfOptions::default()) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        let lines = r.drawing.model.iter().filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_))).count();
        assert!(lines >= 6, "{lines} {:?}", r.stats);
        assert_eq!(lines_hidden(&r.drawing), 0, "{:?}", r.stats);
    }

    #[test]
    fn masks_merge_only_when_the_merged_box_hides_nothing_the_page_shows() {
        let (sheet, page) = ((11.0, 8.5), [0.0, 0.0, 792.0, 612.0]);
        let pen = Pen { rgb: [0, 0, 0], lw: 25, transp: 0 };
        let line = |pts: Vec<(f64, f64)>, order: usize| Stroke { pts, closed: false, pen, layer: None, curve_loop: false, curved_loop: false, order };
        // two tags' masks 6 points apart, a wall painted before them running in the gap between
        // them: one box over both would hide the wall there, so they stay two masks
        let masks = vec![white_box([100.0, 100.0, 110.0, 106.0], 2), white_box([116.0, 100.0, 126.0, 106.0], 3)];
        let wall = [line(vec![(113.0, 90.0), (113.0, 120.0)], 1)];
        let (out, _) = reduce_masks(masks, &wall, &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!(mask_boxes(&out), vec![[100.0, 100.0, 110.0, 106.0], [116.0, 100.0, 126.0, 106.0]]);
        assert_eq!(out.iter().map(|m| m.order).collect::<Vec<_>>(), vec![2, 3], "each in its own place in the painting order");
        // the same wall painted after both masks is above any mask: they merge
        let masks = vec![white_box([100.0, 100.0, 110.0, 106.0], 2), white_box([116.0, 100.0, 126.0, 106.0], 3)];
        let wall = [line(vec![(113.0, 90.0), (113.0, 120.0)], 9)];
        let (out, _) = reduce_masks(masks, &wall, &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!(mask_boxes(&out), vec![[100.0, 100.0, 126.0, 106.0]]);
        // a line painted before the masks but wholly under the later one is hidden either way
        let masks = vec![white_box([100.0, 100.0, 110.0, 106.0], 2), white_box([108.0, 100.0, 126.0, 106.0], 4)];
        let under = [line(vec![(112.0, 102.0), (120.0, 102.0)], 3)];
        let (out, _) = reduce_masks(masks, &under, &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!(mask_boxes(&out), vec![[100.0, 100.0, 126.0, 106.0]]);
        // ...but not one painted after the earlier mask that only that mask lies over
        let masks = vec![white_box([100.0, 100.0, 110.0, 106.0], 2), white_box([108.0, 100.0, 126.0, 106.0], 4)];
        let over = [line(vec![(101.0, 102.0), (105.0, 102.0)], 3)];
        let (out, _) = reduce_masks(masks, &over, &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!(out.len(), 2);
        // a sheet border painted first: its box takes in the masks, its lines run nowhere near them
        let masks = vec![white_box([100.0, 100.0, 110.0, 106.0], 2), white_box([116.0, 100.0, 126.0, 106.0], 3)];
        let border = [Stroke {
            pts: vec![(10.0, 10.0), (780.0, 10.0), (780.0, 600.0), (10.0, 600.0)],
            closed: true,
            pen,
            layer: None,
            curve_loop: false,
            curved_loop: false,
            order: 1,
        }];
        let (out, _) = reduce_masks(masks, &border, &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!(mask_boxes(&out), vec![[100.0, 100.0, 126.0, 106.0]]);
        // a group that can't be one box still merges where nothing shows between its masks: a
        // wall between the second and third of three masks in a row keeps the third apart
        let masks =
            vec![white_box([100.0, 100.0, 110.0, 106.0], 2), white_box([111.0, 100.0, 121.0, 106.0], 3), white_box([126.0, 100.0, 136.0, 106.0], 4)];
        let wall = [line(vec![(123.5, 90.0), (123.5, 120.0)], 1)];
        let (out, _) = reduce_masks(masks, &wall, &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!(mask_boxes(&out), vec![[100.0, 100.0, 121.0, 106.0], [126.0, 100.0, 136.0, 106.0]]);
        // a picture painted as white pixel runs on bare paper (nothing painted under it) is a few
        // boxes, not one mask per run
        let masks: Vec<Fill> = (0..40)
            .flat_map(|row| {
                let y = 300.0 + f64::from(row);
                (0..10).map(move |k| (y, f64::from(k)))
            })
            .enumerate()
            .map(|(i, (y, k))| white_box([400.0 + k * 3.0 + (y % 2.0), y, 401.5 + k * 3.0 + (y % 2.0), y + 1.0], 10 + i))
            .collect();
        let (out, _) = reduce_masks(masks, &border, &[], &[], &[], sheet, page, MAX_MASK_PAIRS);
        assert_eq!(out.len(), 1, "{:?}", mask_boxes(&out));
        assert!(segment_meets_box((0.0, 5.0), (20.0, 5.0), [5.0, 0.0, 10.0, 10.0]));
        assert!(!segment_meets_box((0.0, 0.0), (20.0, 0.0), [5.0, 0.0, 10.0, 10.0]), "along an edge is outside");
        assert!(!segment_meets_box((0.0, 20.0), (20.0, 12.0), [5.0, 0.0, 10.0, 10.0]));
        assert!(segment_meets_box((7.0, 7.0), (7.0, 7.0), [5.0, 0.0, 10.0, 10.0]));
        // a round mask is not a box: what lies in its box's corners isn't under it
        let disc: Vec<(f64, f64)> =
            (0..32).map(|i| f64::from(i) * std::f64::consts::TAU / 32.0).map(|a| (105.0 + 5.0 * a.cos(), 105.0 + 5.0 * a.sin())).collect();
        assert!(!fills_its_box(std::slice::from_ref(&disc), [100.0, 100.0, 110.0, 110.0]));
        assert!(fills_its_box(&white_box([0.0, 0.0, 4.0, 2.0], 0).loops, [0.0, 0.0, 4.0, 2.0]));
    }

    #[test]
    fn hostile_input_is_an_error_not_a_crash() {
        assert!(read(b"%PDF-1.4 garbage", &PdfOptions::default()).is_err());
        assert!(read(&sample_pdf(), &PdfOptions { page: 7, ..PdfOptions::default() }).is_err());
    }

    #[test]
    fn dimension_and_note_words_are_never_tags() {
        // the shipped rule data reads, and each list says where its words come from
        let data: serde_json::Value = serde_json::from_str(include_str!("pdf_annotation_words.json")).unwrap_or_default();
        for list in ["words", "units"] {
            assert!(data[list]["source"].as_str().is_some_and(|s| !s.is_empty()), "{list} has a source");
            assert!(data[list]["words"].as_array().is_some_and(|w| !w.is_empty()), "{list} has words");
        }
        for t in ["EQ", "eq", " TYP ", "SIM", "NIC", "UNO", "12IN", "300mm", "45DEG", "120V"] {
            assert!(is_annotation_word(t), "{t}");
        }
        // device and type tags, a number with no unit, a unit with no number
        for t in ["A", "EQ1", "W2", "L4", "XA", "2A", "4W", "IN", "V", "12", "1A2"] {
            assert!(!is_annotation_word(t), "{t}");
        }
    }

    #[test]
    fn stroked_marks_that_can_tag_a_symbol() {
        for t in ["A", "F", "OS", "EF", "L4", "WAP", "XA12"] {
            assert!(is_ocr_device_tag(t), "{t}");
        }
        for t in ["I", "O", "X", "s", "Ef", "4", "4A", "ABCD", "A123", "A-1", "NO TE", ""] {
            assert!(!is_ocr_device_tag(t), "{t}");
        }
        // a mark alone; a letter split off a word (the rest one gap away); its own box ignored
        let boxes = [[100.0, 100.0, 106.0, 108.0], [300.0, 100.0, 330.0, 108.0], [331.0, 100.0, 337.0, 108.0], [f64::NAN; 4]];
        assert!(stands_alone(0, 8.0, &boxes));
        assert!(!stands_alone(2, 8.0, &boxes));
        assert!(!stands_alone(9, 8.0, &boxes));
    }
    /// The lines the OCR built before [`LineIndex`]: every glyph asked every line so far.
    fn lines_asking_every_line(matched: &mut [super::MatchedGlyph]) -> Vec<super::TextLine> {
        use super::*;
        matched.sort_by(|a, b| a.bb[0].total_cmp(&b.bb[0]));
        let mut lines: Vec<TextLine> = Vec::new();
        let mut small: Vec<usize> = Vec::new();
        for (gi, g) in matched.iter().enumerate() {
            if small_glyph(g.ch) {
                small.push(gi);
                continue;
            }
            let h = g.bb[3] - g.bb[1];
            let best = lines
                .iter()
                .enumerate()
                .filter(|(_, l)| {
                    let gap = g.bb[0] - l.x1;
                    l.pen == g.pen
                        && (g.bb[1] - l.bottom).abs() <= l.height * 0.3
                        && (0.7..=1.45).contains(&(h / l.height.max(1e-6)))
                        && gap <= l.height * 2.0
                        && gap >= -l.height * 0.3
                })
                .min_by(|a, b| (g.bb[0] - a.1.x1).total_cmp(&(g.bb[0] - b.1.x1)))
                .map(|(li, _)| li);
            match best.and_then(|li| lines.get_mut(li)) {
                Some(l) => {
                    l.x1 = l.x1.max(g.bb[2]);
                    l.members.push(gi);
                }
                None => lines.push(TextLine { pen: g.pen, bottom: g.bb[1], height: h, x1: g.bb[2], slant: g.slant, members: vec![gi] }),
            }
        }
        for gi in small {
            let Some(g) = matched.get(gi) else { continue };
            let on_oblique_line = |l: &TextLine| {
                let x0 = l.members.first().and_then(|&m| matched.get(m)).map_or(f64::MAX, |m| m.bb[0]);
                let rise = g.bb[1] - l.bottom;
                l.pen == g.pen
                    && l.slant.abs() >= 0.05
                    && (0.0..=l.height * 1.25).contains(&rise)
                    && g.bb[0] - l.slant * rise >= x0 - l.height * 1.2
                    && g.bb[2] - l.slant * rise <= l.x1 + l.height * 1.2
            };
            let shift = lines.iter().find(|l| on_oblique_line(l)).map(|l| l.slant * (g.bb[1] - l.bottom));
            if let Some(shift) = shift
                && let Some(g) = matched.get_mut(gi)
            {
                g.bb[0] -= shift;
                g.bb[2] -= shift;
            }
            let Some(g) = matched.get(gi) else { continue };
            let cy = (g.bb[1] + g.bb[3]) / 2.0;
            let line = lines.iter_mut().find(|l| {
                let x0 = l.members.first().and_then(|&m| matched.get(m)).map_or(f64::MAX, |m| m.bb[0]);
                l.pen == g.pen
                    && cy >= l.bottom - l.height * 0.25
                    && cy <= l.bottom + l.height * 1.25
                    && (g.bb[3] - g.bb[1]) <= l.height * if tall_glyph(g.ch) { 1.7 } else { 1.1 }
                    && g.bb[0] >= x0 - l.height * 1.2
                    && g.bb[2] <= l.x1 + l.height * 1.2
            });
            match line {
                Some(l) => {
                    l.x1 = l.x1.max(g.bb[2]);
                    l.members.push(gi);
                }
                None => lines.push(TextLine {
                    pen: g.pen,
                    bottom: g.bb[1],
                    height: (g.bb[3] - g.bb[1]).max(0.5),
                    x1: g.bb[2],
                    slant: 0.0,
                    members: vec![gi],
                }),
            }
        }
        let line_x0 = |l: &TextLine| l.members.iter().filter_map(|&m| matched.get(m)).map(|g| g.bb[0]).fold(f64::MAX, f64::min);
        lines.sort_by(|a, b| line_x0(a).total_cmp(&line_x0(b)));
        let mut joined: Vec<TextLine> = Vec::with_capacity(lines.len());
        for l in lines {
            let x0 = line_x0(&l);
            let into = joined.iter_mut().rev().find(|m| {
                let gap = x0 - m.x1;
                m.pen == l.pen
                    && (l.bottom - m.bottom).abs() <= m.height * 0.3
                    && (0.7..=1.45).contains(&(l.height / m.height.max(1e-6)))
                    && gap <= m.height * 2.0
                    && gap >= -m.height * 0.3
            });
            match into {
                Some(m) => {
                    m.x1 = m.x1.max(l.x1);
                    m.members.extend(l.members);
                }
                None => joined.push(l),
            }
        }
        joined
    }

    #[test]
    fn ocr_lines_by_baseline_are_the_lines_of_asking_every_line() {
        use super::*;
        // Dense lettering in every size a sheet uses, upright and oblique rows packed close,
        // punctuation, two pens, degenerate boxes and stray glyphs: the line index finds exactly
        // the lines (members, ends, punctuation shifts) that asking every line found.
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let pens = [Pen { rgb: [0, 0, 0], lw: 18, transp: 0 }, Pen { rgb: [0, 0, 255], lw: 35, transp: 0 }];
        let chars = ['A', 'E', 'M', '1', '4', '0', '-', '.', ',', '\'', '"', '(', ')', '/', '#'];
        for trial in 0..6 {
            let mut glyphs: Vec<MatchedGlyph> = Vec::new();
            let rows = 60 + trial * 40;
            for _ in 0..rows {
                let h = [2.5, 4.0, 4.5, 6.0, 9.0, 18.0, 36.0][(rnd() * 7.0) as usize % 7];
                let base = (rnd() * 300.0 * h).round() / 4.0;
                let slant = if rnd() < 0.25 { 0.21 } else { 0.0 };
                let pen = pens[usize::from(rnd() < 0.2)];
                let mut x = rnd() * 2000.0;
                for _ in 0..(3 + (rnd() * 30.0) as usize) {
                    let ch = chars[(rnd() * chars.len() as f64) as usize % chars.len()];
                    let (w, gh, dy) = match ch {
                        '-' => (h * 0.5, h * 0.05, h * 0.5),
                        '.' | ',' => (h * 0.1, h * 0.1, 0.0),
                        '\'' | '"' => (h * 0.15, h * 0.25, h * 0.75),
                        '(' | ')' | '/' | '#' => (h * 0.4, h * 1.3, -h * 0.15),
                        _ => (h * 0.67, h * (0.95 + rnd() * 0.1), (rnd() - 0.5) * h * 0.1),
                    };
                    let y = base + dy + slant * 0.0;
                    let bb = [x + slant * dy, y, x + w + slant * dy, y + gh];
                    glyphs.push(MatchedGlyph {
                        ch,
                        alt: None,
                        bb,
                        indices: vec![glyphs.len()],
                        pen,
                        confidence: 1.0,
                        straight: false,
                        ring: false,
                        slant,
                    });
                    x += w + h * if rnd() < 0.15 { 1.5 + rnd() * 2.0 } else { 0.2 };
                }
            }
            // strays: zero-height, huge, far off, and not a number at all
            for k in 0..40 {
                let (x, y) = (rnd() * 2400.0, rnd() * 1600.0);
                let bb = match k % 4 {
                    0 => [x, y, x + 3.0, y],
                    1 => [x, y, x + 50.0, y + 80.0],
                    2 => [x * 1e6, y * 1e6, x * 1e6 + 4.0, y * 1e6 + 4.0],
                    _ => [x, f64::NAN, x + 3.0, y],
                };
                let ch = chars[k % chars.len()];
                glyphs.push(MatchedGlyph {
                    ch,
                    alt: None,
                    bb,
                    indices: vec![],
                    pen: pens[0],
                    confidence: 0.5,
                    straight: true,
                    ring: false,
                    slant: 0.0,
                });
            }
            let mut a = glyphs.clone();
            let mut b = glyphs;
            let (fast, slow) = (ocr_lines(&mut a), lines_asking_every_line(&mut b));
            let key = |lines: &[TextLine], g: &[MatchedGlyph]| -> Vec<String> {
                lines
                    .iter()
                    .map(|l| {
                        let bbs: Vec<[u64; 2]> = l.members.iter().filter_map(|&m| g.get(m)).map(|g| [g.bb[0].to_bits(), g.bb[2].to_bits()]).collect();
                        format!("{:?} {} {} {} {} {:?} {bbs:?}", l.pen, l.bottom, l.height, l.x1, l.slant, l.members)
                    })
                    .collect()
            };
            assert!(slow.len() > rows, "the rows make lines, trial {trial}");
            assert_eq!(key(&fast, &a), key(&slow, &b), "trial {trial}");
        }
    }

    /// Runs `f` on its own thread; `None` when it hasn't returned within `secs` (a hang).
    fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        rx.recv_timeout(std::time::Duration::from_secs(secs)).ok()
    }

    /// 40 short pen strokes in a row, then invisible text `height` points high over them.
    fn hidden_text_over_strokes(height: &str) -> Vec<u8> {
        let mut content = String::from("0 0 0 RG 0.5 w ");
        for i in 0..40 {
            let x = 100 + 2 * i;
            content.push_str(&format!("{x} 100 m {} 104 l S ", x + 1));
        }
        content.push_str(&format!("BT 3 Tr /F1 {height} Tf 100 100 Td (ABCDE) Tj ET"));
        pdf_with(content.as_bytes())
    }

    #[test]
    fn a_huge_hidden_text_height_does_not_hang_the_read() {
        // Every height a damaged file can carry: the read returns at once and keeps the text
        // (a height that overflows the text matrix drops the text, as before).
        for height in ["1000000000", "100000", "1e300", "8"] {
            let pdf = hidden_text_over_strokes(height);
            let started = std::time::Instant::now();
            let r = within(60, move || read(&pdf, &PdfOptions::default()).map(|r| r.drawing));
            let Some(r) = r else { panic!("a hidden text {height} pt high hangs the read") };
            let d = match r {
                Ok(d) => d,
                Err(e) => panic!("{height}: {e}"),
            };
            assert!(started.elapsed().as_secs_f64() < 10.0, "{height}: {:?}", started.elapsed());
            let kept = d.model.iter().any(|e| e.common.layer == HIDDEN_TEXT_LAYER && matches!(&e.kind, EntityKind::Text(t) if t.value == "ABCDE"));
            assert!(kept || height == "1e300", "{height}: the hidden text is kept");
        }
    }

    #[test]
    fn the_grid_window_walk_is_bounded_by_the_grid() {
        let grid: HashMap<(i64, i64), usize> = [((3, 1), 31), ((-2, 5), 25), ((3, -4), 34), ((0, 0), 0)].into_iter().collect();
        // a window bigger than the grid: the grid's cells in walk order (x, then y)
        assert_eq!(grid_window(&grid, (i64::MIN, i64::MIN), (i64::MAX, i64::MAX)), vec![&25, &0, &34, &31]);
        assert_eq!(grid_window(&grid, (-1_000_000_000, 0), (1_000_000_000, 1_000_000_000)), vec![&25, &0, &31]);
        assert_eq!(grid_window(&grid, (0, -4), (3, 1)), vec![&0, &34, &31]);
        // a window no bigger than the grid walks its own cells: the same answers
        assert_eq!(grid_window(&grid, (3, 0), (3, 1)), vec![&31]);
        assert_eq!(grid_window(&grid, (0, 0), (0, 0)), vec![&0]);
        assert_eq!(grid_window(&grid, (-2, 5), (-1, 5)), vec![&25]);
        // an empty window, an empty grid
        assert!(grid_window(&grid, (5, 5), (4, 4)).is_empty());
        assert!(grid_window(&HashMap::<(i64, i64), usize>::new(), (i64::MIN, 0), (i64::MAX, 0)).is_empty());
        // the cell count saturates instead of overflowing
        assert_eq!(grid_window_cells((i64::MIN, i64::MIN), (i64::MAX, i64::MAX)), i64::MAX);
        assert_eq!(grid_window_cells((2, 2), (1, 9)), 0);
        assert_eq!(grid_window_cells((0, 0), (2, 3)), 12);
        // a text taller than the sheet (or not a number) is a damaged value
        assert!(damaged_text_height(1e9, (792.0, 612.0)));
        assert!(damaged_text_height(f64::NAN, (792.0, 612.0)));
        assert!(damaged_text_height(f64::INFINITY, (792.0, 612.0)));
        assert!(!damaged_text_height(12.0, (792.0, 612.0)));
        assert!(!damaged_text_height(600.0, (792.0, 612.0)));
    }

    fn short_strokes() -> Vec<Stroke> {
        (0..40)
            .map(|i| {
                let x = 100.0 + 2.0 * f64::from(i);
                Stroke {
                    pts: vec![(x, 100.0), (x + 1.0, 104.0)],
                    closed: false,
                    pen: Pen { rgb: [0, 0, 0], lw: 5, transp: 0 },
                    layer: None,
                    curve_loop: false,
                    curved_loop: false,
                    order: i as usize,
                }
            })
            .collect()
    }

    #[test]
    fn a_huge_tag_height_does_not_hang_the_symbol_search() {
        for height in [1e12, f64::INFINITY, f64::NAN, -1e12] {
            let found = within(60, move || {
                let strokes = short_strokes();
                let anchors = [TagAnchor { value: "A1", at: (110.0, 90.0), height, text_idx: Some(0), ocr_idx: None }];
                find_symbol_instances(&strokes, &[], &anchors, (11.0, 8.5), &HashSet::new(), false).len()
            });
            assert!(found.is_some(), "a tag {height} pt high hangs the symbol search");
        }
        // a tag of a usual height still finds the strokes round it
        let found = within(60, || {
            let strokes = short_strokes();
            let anchors = [TagAnchor { value: "A1", at: (110.0, 98.0), height: 6.0, text_idx: Some(0), ocr_idx: None }];
            find_symbol_instances(&strokes, &[], &anchors, (11.0, 8.5), &HashSet::new(), false).len()
        });
        assert_eq!(found, Some(1));
    }

    #[test]
    fn a_huge_mark_height_does_not_hang_the_lone_mark_check() {
        let found = within(60, || {
            let strokes = short_strokes();
            let mark = |height: f64| RecoveredText {
                at: (100.0, 100.0),
                height,
                value: "I".into(),
                stroke_indices: HashSet::from([0]),
                pen: Pen { rgb: [0, 0, 0], lw: 5, transp: 0 },
                layer: None,
                unconfirmed: true,
                confidence: Some(0.9),
                review: false,
                strokes_stay: false,
                rotation: 0.0,
                in_cell: false,
                read_as: None,
            };
            let words = [RecoveredText { value: "AB".into(), stroke_indices: HashSet::new(), ..mark(1e12) }];
            keep_lone_marks(vec![mark(1e12)], &words, &strokes, 2.0).1
        });
        assert!(found.is_some(), "a mark 1e12 pt high hangs the lone-mark check");
    }

    #[test]
    fn scale_notes_without_their_equals_sign() {
        // a paper length and a real length with no "=" between them (lettering read from its
        // shapes has no "="), in any of the ways a note spaces or dashes it
        assert_eq!(parse_scale("SCALE 1/8\" 1'-0\""), Some(96.0));
        assert_eq!(parse_scale("1/4\"1'-0\""), Some(48.0));
        assert_eq!(parse_scale("3/16\" - 1'-0\""), Some(64.0));
        assert_eq!(parse_scale("1 1/2\" 1'-0\""), Some(8.0));
        assert_eq!(parse_scale("1-1/2\" = 1'-0\""), Some(8.0));
        assert_eq!(parse_scale("1\" 20'"), Some(240.0));
        assert_eq!(parse_scale("1/8 1'-0\""), Some(96.0), "a fraction is a paper length without its inch mark");
        // a 0 the reader took for an O, and a space in the real length
        assert_eq!(parse_scale("1/8\" 1' -O\""), Some(96.0));
        assert_eq!(parse_scale_pair("1/4\" 1'-O\""), Some(48.0));
        // not a scale: lone lengths, two lengths in feet, words, a paper side bigger than the real one
        for not in ["12'-6\"", "3'-0\" 4'-0\"", "1/2\" PLYWOOD 2'-0\"", "NOT TO SCALE", "18\" 1'-0\"", "6 20'", "SCALE 1/8\""] {
            assert_eq!(parse_scale(not), None, "{not}");
        }
        // without "SCALE" or "=" a ratio isn't a scale (a time, a count)
        assert_eq!(parse_scale_pair("10:30"), None);
        assert_eq!(parse_scale_pair("1/8\" = 1'-0\""), None, "a note with its = is parse_scale's");
    }

    /// `text` as single-stroke plot lettering (the stroke font), its cap `cap` points tall at
    /// `at`: what a plotter's SHX lettering leaves in a PDF, open strokes and no text.
    fn stroked(text: &str, at: (f64, f64), cap: f64) -> String {
        let k = cap / 6.0;
        let mut out = String::from("0 0 0 RG 0.5 w\n");
        let mut x = at.0;
        for ch in text.chars() {
            let Some((w, spec)) = cadaddy_fonts::stroke::glyph(ch) else {
                x += 4.0 * k;
                continue;
            };
            for line in cadaddy_fonts::stroke::strokes(spec) {
                for (i, (px, py)) in line.iter().enumerate() {
                    out.push_str(&format!("{:.3} {:.3} {}\n", x + px * k, at.1 + py * k, if i == 0 { "m" } else { "l" }));
                }
                out.push_str("S\n");
            }
            x += (w + 2.0) * k;
        }
        out
    }

    /// [`stroked`] in a plot font of another shape: each `(letter, drawn)` letter is drawn as the
    /// stroke font draws `drawn` (the OCR's templates read it so), as a sheet lettered in a font
    /// other than the templates' reads.
    fn stroked_as(text: &str, at: (f64, f64), cap: f64, font: &[(char, char)]) -> String {
        let drawn: String = text.chars().map(|c| font.iter().find(|(l, _)| *l == c).map_or(c, |(_, d)| *d)).collect();
        stroked(&drawn, at, cap)
    }

    fn read_page(content: &str) -> PdfImport {
        match read(&pdf_with(content.as_bytes()), &PdfOptions::default()) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn a_scale_note_in_stroked_lettering_scales_the_sheet() {
        // The note is plotter lettering: the reader reads it without its "=" (no such
        // character), split at the gap the "=" leaves, a 0 perhaps as an O. It stands under
        // its view title (a note with no SCALE word needs one, or a SCALE label: Q6466).
        for (note, k) in [("SCALE 1/8\" = 1'-0\"", 96.0), ("1/4\" = 1'-0\"", 48.0), ("SCALE 3/16\"=1'-0\"", 64.0)] {
            let content =
                [stroked("PARTIAL PLAN", (500.0, 76.0), 9.0), stroked(note, (500.0, 60.0), 9.0), stroked("FLOOR PLAN", (100.0, 300.0), 9.0)].concat();
            let r = read_page(&content);
            assert_eq!(r.scale, k, "{note}: {} {:?}", r.scale_source, r.notes);
            assert!(r.scale_source.starts_with("scale note") && r.scale_source.contains("lettering"), "{}", r.scale_source);
            // the drawing is at that scale: the plan's lettering stands where the sheet shows it, times k
            let plan = r.drawing.model.iter().find_map(|e| match &e.kind {
                EntityKind::Text(t) if t.value == "FLOOR PLAN" => Some(t.insert),
                _ => None,
            });
            assert!(plan.is_some_and(|p| (p.y - 300.0 / 72.0 * k).abs() < 0.05 * k), "{plan:?}");
        }
        // Q6466: the same lettering with no SCALE word, title or SCALE label is a paper/real
        // pair on its position alone: no scale note, the sheet stays at paper size and says so
        let r = read_page(&[stroked("1/4\" = 1'-0\"", (500.0, 60.0), 9.0), stroked("FLOOR PLAN", (100.0, 300.0), 9.0)].concat());
        assert_eq!(r.scale, 1.0, "{} {:?}", r.scale_source, r.notes);
        assert!(r.notes.iter().any(|n| n.starts_with("scale not read")), "{:?}", r.notes);
        // A DO NOT SCALE sheet keeps sheet size, and says what it read.
        let content = [stroked("SCALE 1/8\" = 1'-0\"", (500.0, 60.0), 9.0), stroked("DO NOT SCALE", (100.0, 60.0), 9.0)].concat();
        let r = read_page(&content);
        assert_eq!(r.scale, 1.0, "{}", r.scale_source);
        assert!(r.scale_source.contains("DO NOT SCALE") && r.scale_source.contains("96x"), "{}", r.scale_source);
    }

    #[test]
    fn a_schedule_mark_column_reads_its_marks_by_family() {
        // Q6954: a schedule's mark column lettered in strokes, one of its marks read with a B
        // for its 8 (`KB` between `K7` and `K9`). The set prints KB as a word (a weight's unit),
        // so the set's words alone keep it; its neighbours in the column are one family's marks,
        // so it is K8. The same token alone elsewhere on the page stays as read.
        let mut content = stroked("FIXTURE SCHEDULE", (100.0, 520.0), 7.0);
        for (i, mark) in ["K2", "K3", "K4", "K7", "KB", "K9"].iter().enumerate() {
            content.push_str(&stroked(mark, (100.0, 500.0 - 16.0 * i as f64), 7.0));
            content.push_str(&stroked("RECESSED DOWNLIGHT", (160.0, 500.0 - 16.0 * i as f64), 7.0));
        }
        content.push_str(&stroked("KB", (500.0, 200.0), 7.0));
        let opts = PdfOptions { ocr_words: std::sync::Arc::new(vec!["WEIGHT 40 KB".to_string()]), ..PdfOptions::default() };
        let r = match read(&pdf_with(content.as_bytes()), &opts) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        let texts: Vec<(String, f64, f64)> = r
            .drawing
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Text(t) => Some((t.value.clone(), t.insert.x, t.insert.y)),
                _ => None,
            })
            .collect();
        // (sheet inches: the column stands an inch and a half in, the lone token seven)
        let column: Vec<&str> = {
            let mut c: Vec<&(String, f64, f64)> = texts.iter().filter(|(v, x, _)| v.starts_with('K') && *x < 3.0).collect();
            c.sort_by(|a, b| b.2.total_cmp(&a.2));
            c.iter().map(|(v, _, _)| v.as_str()).collect()
        };
        assert_eq!(column, ["K2", "K3", "K4", "K7", "K8", "K9"], "{texts:?}");
        assert!(texts.iter().any(|(v, x, _)| v == "KB" && *x > 5.0), "the lone KB stays: {texts:?}");
        assert!(r.ocr.words.iter().any(|w| w.value == "K8" && w.read_as.as_deref() == Some("KB")), "{:?}", r.ocr.words);
    }

    #[test]
    fn stroked_lettering_in_another_font_reads_as_the_sets_words() {
        // Q6905: the title block, the view title and the scale note are lettered in a font whose
        // I the OCR reads as `/`, N as `W`, S as `3`, E as `G`, and whose foot mark reads as `/`
        // (and the "=" not at all): `L/GHT/WG PLAW`, `SCALE: 1/4" 1/-0"`. The page prints no
        // text. The words are the rule data's: LIGHTING, PLAN, SHEET, NAME, ELECTRICAL.
        let font = [('I', '/'), ('N', 'W'), ('S', '3'), ('E', 'G'), ('\'', '/'), ('=', ' ')];
        let content = [
            stroked_as("SHEET NAME", (620.0, 140.0), 7.0, &font),
            stroked_as("LIGHTING", (620.0, 120.0), 10.0, &font),
            stroked_as("PLAN", (620.0, 104.0), 10.0, &font),
            stroked_as("ELECTRICAL LIGHTING PLAN", (200.0, 90.0), 12.0, &font),
            stroked_as("SCALE: 1/4\" = 1'-0\"", (200.0, 74.0), 7.0, &font),
            stroked("A1 A2 D4", (300.0, 400.0), 7.0),
        ]
        .concat();
        let r = read_page(&content);
        let texts: Vec<String> = r
            .drawing
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Text(t) => Some(t.value.clone()),
                _ => None,
            })
            .collect();
        for want in ["SHEET NAME", "LIGHTING", "PLAN", "ELECTRICAL LIGHTING PLAN"] {
            assert!(texts.iter().any(|t| t == want), "{want}: {texts:?}");
        }
        assert!(!texts.iter().any(|t| t.contains("PLAW") || t.contains("/GHT")), "{texts:?}");
        // each replacement is recorded with what the OCR read
        assert!(r.ocr.lexicon >= 4, "{} {texts:?}", r.ocr.lexicon);
        assert!(r.ocr.words.iter().any(|w| w.value == "LIGHTING" && w.read_as.as_deref() == Some("L/GHT/WG")), "{:?}", r.ocr.words);
        // the scale note's pieces join as one note: 1/4" = 1'-0"
        assert_eq!(r.scale, 48.0, "{} {:?} {texts:?}", r.scale_source, r.notes);
        // A view title over a scale note whose marks don't read at all (`1/4` and `1 O`, no
        // SCALE word): the note under its title still scales the sheet.
        let r = read_page(
            &[
                stroked_as("ELECTRICAL LIGHTING PLAN", (200.0, 90.0), 12.0, &font),
                stroked("1/4  1 O", (200.0, 74.0), 7.0),
                stroked("A1", (300.0, 400.0), 7.0),
            ]
            .concat(),
        );
        assert_eq!(r.scale, 48.0, "{} {:?}", r.scale_source, r.notes);
        for v in ["1 O", "12-0", "1 0"] {
            assert!(super::bare_feet_length(v), "{v}");
        }
        for v in ["1O", "1 é", "é", "", "123 0", "1 OO", "A 0"] {
            assert!(!super::bare_feet_length(v), "{v}");
        }
        // words read as drawn stay as read
        assert!(texts.iter().any(|t| t == "A1 A2 D4"), "{texts:?}");
        assert!(r.ocr.words.iter().filter(|w| w.value == "A1 A2 D4").all(|w| w.read_as.is_none()));

        // A page lettered in real text keeps its OCR readings as read (no lexicon there).
        let text: String = (0..60).map(|i| format!("BT /F1 8 Tf 72 {} Td (GENERAL NOTE NUMBER {i} READS HERE) Tj ET\n", 100 + i * 10)).collect();
        let r = read_page(&format!("{text}{}", stroked_as("PLAN", (620.0, 104.0), 10.0, &font)));
        assert_eq!(r.ocr.lexicon, 0);
    }

    #[test]
    fn a_scale_note_split_in_two_texts_reads_as_one() {
        // the page's own text: the paper length and the real one as two strings, no "="
        let r = read_page("BT /F1 8 Tf 600 60 Td (SCALE: 1/4\") Tj ET BT /F1 8 Tf 660 60 Td (1'-0\") Tj ET BT /F1 8 Tf 72 300 Td (PLAN) Tj ET");
        assert_eq!(r.scale, 48.0, "{}", r.scale_source);
        // pieces on different lines, or far apart, are not one note
        let r = read_page("BT /F1 8 Tf 600 60 Td (SCALE: 1/4\") Tj ET BT /F1 8 Tf 660 90 Td (1'-0\") Tj ET");
        assert_eq!(r.scale, 1.0, "{}", r.scale_source);
        let r = read_page("BT /F1 8 Tf 100 60 Td (SCALE: 1/4\") Tj ET BT /F1 8 Tf 600 60 Td (1'-0\") Tj ET");
        assert_eq!(r.scale, 1.0, "{}", r.scale_source);
    }

    /// A dimension: its line `len` points long at `at`, ticks at its ends, its string above it.
    fn dimension(at: (f64, f64), len: f64, value: &str, vertical: bool) -> String {
        let (x, y) = at;
        if vertical {
            format!(
                "0 0 0 RG 0.25 w {x} {y} m {x} {} l S {} {} m {} {} l S BT /F1 6 Tf 0 1 -1 0 {} {} Tm ({value}) Tj ET\n",
                y + len,
                x - 3.0,
                y - 3.0,
                x + 3.0,
                y + 3.0,
                x - 2.0,
                y + len / 2.0 - 12.0
            )
        } else {
            format!(
                "0 0 0 RG 0.25 w {x} {y} m {} {y} l S {} {} m {} {} l S BT /F1 6 Tf {} {} Td ({value}) Tj ET\n",
                x + len,
                x - 3.0,
                y - 3.0,
                x + 3.0,
                y + 3.0,
                x + len / 2.0 - 12.0,
                y + 2.0
            )
        }
    }

    #[test]
    fn a_sheet_with_no_scale_note_is_scaled_from_its_dimension_strings() {
        // 1/8" = 1'-0" (96x): 20'-0" is 2.5 in on the sheet (180 pt), 12'-6" is 112.5 pt, 8'-0"
        // is 72 pt; one string is off (a dimension "not to scale"), a line beside no string
        let content = [
            dimension((100.0, 100.0), 180.0, "20'-0\"", false),
            dimension((100.0, 200.0), 112.5, "12'-6\"", false),
            dimension((400.0, 100.0), 72.0, "8'-0\"", true),
            dimension((400.0, 300.0), 100.0, "40'-0\"", false),
            "0 0 0 RG 1 w 50 500 m 700 500 l S\n".to_string(),
        ]
        .concat();
        let r = read_page(&content);
        assert_eq!(r.scale, 96.0, "{} {:?}", r.scale_source, r.notes);
        assert!(r.scale_source.contains("dimension strings: 3 of 4"), "{}", r.scale_source);
        assert!(r.scale_source.contains("1/8\" = 1'-0\""), "the standard scale it is: {}", r.scale_source);
        assert!(r.notes.iter().any(|n| n.contains("measured from 3 of 4 dimension strings")), "{:?}", r.notes);
        // two that agree aren't enough: the sheet stays at paper size, and says so
        let content = [dimension((100.0, 100.0), 180.0, "20'-0\"", false), dimension((100.0, 200.0), 112.5, "12'-6\"", false)].concat();
        let r = read_page(&content);
        assert_eq!(r.scale, 1.0, "{}", r.scale_source);
        assert!(r.notes.iter().any(|n| n.starts_with("scale not read")), "{:?}", r.notes);
        // a scale note wins over the dimensions (they are only for a sheet whose note can't be read)
        let r =
            read_page(&[dimension((100.0, 100.0), 180.0, "20'-0\"", false), "BT /F1 8 Tf 600 60 Td (SCALE: 1/4\" = 1'-0\") Tj ET".into()].concat());
        assert_eq!(r.scale, 48.0, "{}", r.scale_source);
    }

    /// Q6518: a page read without its scale notes (a plan whose only notes are its details') is
    /// scaled from its dimension strings, else left at paper size, whatever its notes say.
    #[test]
    fn a_page_read_without_its_scale_notes_is_scaled_from_its_dimension_strings() {
        let note = "BT /F1 8 Tf 600 60 Td (SCALE: 3\" = 1'-0\") Tj ET";
        // the dimension strings of the sheet scaled from them above (96x)
        let dims = [
            dimension((100.0, 100.0), 180.0, "20'-0\"", false),
            dimension((100.0, 200.0), 112.5, "12'-6\"", false),
            dimension((400.0, 100.0), 72.0, "8'-0\"", true),
            dimension((400.0, 300.0), 100.0, "40'-0\"", false),
        ]
        .concat();
        let without = PdfOptions { scale_notes: false, ..PdfOptions::default() };
        let read_with = |content: &str, o: &PdfOptions| match read(&pdf_with(content.as_bytes()), o) {
            Ok(r) => r,
            Err(e) => panic!("{e}"),
        };
        // with its notes: the note's 4x
        assert_eq!(read_page(&[dims.as_str(), note].concat()).scale, 4.0);
        // without: its dimension strings' 96x
        let r = read_with(&[dims.as_str(), note].concat(), &without);
        assert_eq!(r.scale, 96.0, "{}", r.scale_source);
        assert!(r.scale_source.starts_with("dimension strings"), "{}", r.scale_source);
        // without, and no dimension strings: paper size
        let r = read_with(note, &without);
        assert_eq!(r.scale, 1.0, "{}", r.scale_source);
        assert!(r.scale_source.starts_with("none"), "{}", r.scale_source);
        // a scale given still stands
        let r = read_with(note, &PdfOptions { scale: Some(48.0), ..without });
        assert_eq!(r.scale, 48.0);
    }

    /// Q6468: dimension strings in feet and inches measure an imperial scale: the measured scale
    /// snaps only to the feet scales (never a metric ratio), and not at all when two of them are
    /// as close.
    #[test]
    fn a_scale_measured_from_feet_strings_snaps_only_to_feet_scales() {
        // four strings all about 98.1x (a 1/8" sheet measured 2 percent long): 96, not 1:100
        let content = [
            dimension((100.0, 100.0), 176.1, "20'-0\"", false),
            dimension((100.0, 200.0), 110.1, "12'-6\"", false),
            dimension((400.0, 100.0), 70.5, "8'-0\"", true),
            dimension((400.0, 400.0), 88.1, "10'-0\"", false),
        ]
        .concat();
        let r = read_page(&content);
        assert_eq!(r.scale, 96.0, "{}", r.scale_source);
        assert!(r.scale_source.contains("(1/8\" = 1'-0\")"), "{}", r.scale_source);
        assert!(!r.scale_source.contains("1:"), "no metric name: {}", r.scale_source);
        // about 49x (a 1/4" sheet measured long): 48, not 1:50
        let k = 49.0;
        let len = |inches: f64| inches / k * 72.0;
        let content = [
            dimension((100.0, 100.0), len(240.0), "20'-0\"", false),
            dimension((100.0, 300.0), len(150.0), "12'-6\"", false),
            dimension((450.0, 100.0), len(96.0), "8'-0\"", true),
            dimension((450.0, 450.0), len(120.0), "10'-0\"", false),
        ]
        .concat();
        let r = read_page(&content);
        assert_eq!(r.scale, 48.0, "{}", r.scale_source);
        assert!(r.scale_source.contains("(1/4\" = 1'-0\")"), "{}", r.scale_source);
        // exactly 16x: the feet name (3/4" = 1'-0"), not the metric 1:16 listed before it
        let k = 16.0;
        let len = |inches: f64| inches / k * 72.0;
        let content = [
            dimension((100.0, 100.0), len(60.0), "5'-0\"", false),
            dimension((100.0, 300.0), len(48.0), "4'-0\"", false),
            dimension((450.0, 100.0), len(36.0), "3'-0\"", true),
        ]
        .concat();
        let r = read_page(&content);
        assert_eq!(r.scale, 16.0, "{}", r.scale_source);
        assert!(r.scale_source.contains("(3/4\" = 1'-0\")"), "{}", r.scale_source);
    }

    /// Q6468: a measured scale with two standards within the tolerance is left as measured.
    #[test]
    fn a_measured_scale_between_two_close_standards_is_not_snapped() {
        let list = vec![(96.0, "A".to_string()), (100.0, "B".to_string()), (240.0, "C".to_string())];
        assert_eq!(nearest_standard(98.1, list.clone(), DIMENSION_AGREE), None, "96 and 100 both within 3 percent");
        assert_eq!(nearest_standard(95.0, list.clone(), DIMENSION_AGREE), Some((96.0, "A".to_string())), "only 96 is that close");
        assert_eq!(nearest_standard(238.0, list.clone(), DIMENSION_AGREE), Some((240.0, "C".to_string())));
        assert_eq!(nearest_standard(150.0, list, DIMENSION_AGREE), None, "none close");
        // the same ratio listed twice is one standard, not two
        let twice = vec![(12.0, "A".to_string()), (12.0, "B".to_string())];
        assert_eq!(nearest_standard(12.1, twice, DIMENSION_AGREE), Some((12.0, "A".to_string())));
        // the feet family has no two standards that close anywhere in its range
        let feet = standard_scales(true);
        for k in (1..=7000).map(f64::from) {
            let close = feet.iter().filter(|(s, _)| (s / k - 1.0).abs() <= DIMENSION_AGREE).count();
            assert!(close <= 1, "{k}: {close} feet standards within the tolerance");
        }
    }

    #[test]
    fn dimension_strings_read_as_lengths() {
        assert_eq!(dimension_length("12'-6\""), Some(150.0));
        assert_eq!(dimension_length("3' - 4 1/2\""), Some(40.5));
        assert_eq!(dimension_length("25'"), Some(300.0));
        assert_eq!(dimension_length("1O'-O\""), Some(120.0), "Os read for 0s");
        for not in ["6\"", "ROOM 12'", "12'-14\"", "1/8\" = 1'-0\"", "99999999'", "'", "-'-"] {
            assert_eq!(dimension_length(not), None, "{not}");
        }
    }

    #[test]
    fn hostile_dimension_strings_are_bounded() {
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let line = |a: (f64, f64), b: (f64, f64)| Stroke {
            pts: vec![a, b],
            closed: false,
            pen,
            layer: None,
            curve_loop: false,
            curved_loop: false,
            order: 0,
        };
        let text = |at: (f64, f64), height: f64| NoteText { value: "20'-0\"".into(), at, height, rotation: 0.0, layer: None };
        // a segment across the number range, a text 1e300 high and one at 1e300: nothing hangs or overflows
        let strokes = vec![line((-1e300, 0.0), (1e300, 0.0)), line((0.0, 0.0), (180.0, 0.0))];
        let texts = vec![text((60.0, 2.0), 1e300), text((1e300, 2.0), 6.0), text((60.0, 2.0), f64::NAN)];
        assert_eq!(scale_from_dimensions(&texts, &strokes), None);
    }

    /// A chain of dimension strings in the page's text, inside the drawing: an inch value set
    /// beside a feet-inch value on one line (`inch` then `feet`), with more of the chain around.
    fn dimension_pair_in_plan(inch: &str, feet: &str) -> String {
        [
            dimension((150.0, 330.0), 30.0, inch, false),
            dimension((176.0, 330.0), 40.0, feet, false),
            dimension((150.0, 360.0), 180.0, "15'-0\"", false),
            dimension((360.0, 330.0), 90.0, "7'-6\"", false),
        ]
        .concat()
    }

    #[test]
    fn two_dimension_strings_side_by_side_are_not_the_scale_note() {
        // Q6395: no scale in the page's text; the sheet's 1/8" = 1'-0" note is lettering drawn as
        // shapes under its view title; inside the plan an inch dimension stands beside a feet-inch
        // one. The pair is not a scale note (it isn't a standard scale, or it stands among the
        // plan's dimension strings, not as a note): the sheet comes in at its note's 1/8".
        let title = [stroked("FLOOR PLAN", (90.0, 120.0), 9.0), stroked("1/8\" = 1'-0\"", (90.0, 100.0), 9.0)].concat();
        // `8"` then `16'-8"` reads as 200/8 = 25x (no standard scale); `1"` then `4'-0"` reads as
        // 48x, the 1/4" scale, but stands among dimension strings with no title or SCALE word
        for (inch, feet) in [("8\"", "16'-8\""), ("10\"", "1'-9\""), ("1\"", "4'-0\"")] {
            let r = read_page(&[dimension_pair_in_plan(inch, feet), title.clone()].concat());
            assert_eq!(r.scale, 96.0, "{inch} {feet}: {} {:?}", r.scale_source, r.notes);
            assert!(r.scale_source.starts_with("scale note") && r.scale_source.contains("lettering"), "{}", r.scale_source);
        }
        // With no note at all, the same pairs go on to the dimension-string fallback (the chain's
        // strings measured along their lines), never to the pair's scale.
        let r = read_page(&dimension_pair_in_plan("8\"", "16'-8\""));
        assert_ne!(r.scale, 25.0, "{}", r.scale_source);
        assert!(!r.scale_source.starts_with("scale note"), "{}", r.scale_source);
        // A pair that is a standard scale and stands as a note still reads: under its view title,
        // after a SCALE word, or in the title block.
        let r = read_page("BT /F1 9 Tf 90 120 Td (ENLARGED PLAN) Tj ET BT /F1 6 Tf 90 108 Td (1/4\") Tj ET BT /F1 6 Tf 120 108 Td (1'-0\") Tj ET");
        assert_eq!(r.scale, 48.0, "under a title: {}", r.scale_source);
        let r = read_page("BT /F1 6 Tf 90 300 Td (SCALE 3/16\" 1'-0\") Tj ET");
        assert_eq!(r.scale, 64.0, "after SCALE: {}", r.scale_source);
        // a pair under a title that isn't a standard scale is no note, title or not
        let r = read_page("BT /F1 9 Tf 90 120 Td (ENLARGED PLAN) Tj ET BT /F1 6 Tf 90 108 Td (8\") Tj ET BT /F1 6 Tf 120 108 Td (16'-8\") Tj ET");
        assert_eq!(r.scale, 1.0, "{}", r.scale_source);
    }

    #[test]
    fn a_pair_on_position_alone_never_outranks_the_explicit_scale_note() {
        // Q6466: a sheet's real "SCALE: ... = ..." note under its view title at mid-sheet, and
        // in the sheet's bottom-right corner an inch string and a feet-inch string on one
        // baseline (`6"` then `4'-0"`, a standard 1-1/2" scale read as a pair) with no SCALE
        // word, title or title-block layer. The corner is no evidence: the explicit note wins.
        let note = |value: &str, at: (f64, f64), height: f64, layer: Option<&str>| NoteText {
            value: value.into(),
            at,
            height,
            rotation: 0.0,
            layer: layer.map(String::from),
        };
        for (sheet, explicit) in [((36.0, 24.0), "SCALE: 1/8\" = 1'-0\""), ((24.0, 36.0), "1/8\" = 1'-0\""), ((42.0, 30.0), "SCALE 1/8\" 1'-0\"")] {
            let (w, h) = (sheet.0 * 72.0, sheet.1 * 72.0);
            let mid = (w * 0.45, h * 0.5);
            let corner = (w * 0.85, h * 0.1);
            for (inch, feet) in [("6\"", "4'-0\""), ("1\"", "4'-0\""), ("1/2\"", "4'-0\"")] {
                let texts = vec![
                    note("FLOOR PLAN", (mid.0, mid.1 + 14.0), 9.0, None),
                    note(explicit, mid, 6.0, None),
                    note(inch, corner, 6.0, None),
                    note(feet, (corner.0 + 30.0, corner.1), 6.0, None),
                ];
                let got = detect_scale_note_in(&texts, &[], sheet);
                assert_eq!(got.as_ref().map(|g| g.0), Some(96.0), "{sheet:?} {explicit} beside {inch} {feet}: {got:?}");
                // in either order, and with the pieces as page text around lettering readings
                let mut rev = texts.clone();
                rev.reverse();
                assert_eq!(detect_scale_note_in(&rev, &[], sheet).map(|g| g.0), Some(96.0), "{sheet:?} reversed");
            }
        }
        // the corner pair alone, no SCALE word, title or title-block layer: no scale note at all
        let sheet = (36.0, 24.0);
        let corner = (36.0 * 72.0 * 0.85, 24.0 * 72.0 * 0.1);
        let lone = vec![note("6\"", corner, 6.0, None), note("4'-0\"", (corner.0 + 30.0, corner.1), 6.0, None)];
        assert_eq!(detect_scale_note_in(&lone, &[], sheet), None);
        // with positive evidence the pair still reads: a title-block layer, a SCALE label over it
        let on_layer = vec![note("1/4\"", (100.0, 100.0), 6.0, Some("TITLEBLOCK")), note("1'-0\"", (130.0, 100.0), 6.0, Some("TITLEBLOCK"))];
        assert_eq!(detect_scale_note_in(&on_layer, &[], sheet).map(|g| g.0), Some(48.0));
        let labelled = vec![
            note("SCALE", (corner.0, corner.1 + 10.0), 6.0, None),
            note("1/4\"", corner, 6.0, None),
            note("1'-0\"", (corner.0 + 30.0, corner.1), 6.0, None),
        ];
        assert_eq!(detect_scale_note_in(&labelled, &[], sheet).map(|g| g.0), Some(48.0));
        // and on a page: an explicit note mid-sheet beats the corner pair
        let r = read_page(
            "BT /F1 9 Tf 300 320 Td (FLOOR PLAN) Tj ET BT /F1 6 Tf 300 306 Td (SCALE: 1/8\" = 1'-0\") Tj ET BT /F1 6 Tf 640 60 Td (6\") Tj ET BT /F1 6 Tf 670 60 Td (4'-0\") Tj ET",
        );
        assert_eq!(r.scale, 96.0, "{} {:?}", r.scale_source, r.notes);
    }

    #[test]
    fn a_slash_between_digits_in_stroked_lettering_reads_as_a_slash() {
        // Q6395: in `1/8"` the 1 and the slash are the row's only straight strokes; the slash
        // leans by design and must not set the row's slant (it read as an oblique I, so `1/8"`
        // came in as `118"` and the note was lost)
        for (note, k) in [("1/8\" = 1'-0\"", 96.0), ("3/16\" = 1'-0\"", 64.0), ("3/32\" = 1'-0\"", 128.0)] {
            let r = read_page(&[stroked("FLOOR PLAN", (500.0, 76.0), 9.0), stroked(note, (500.0, 60.0), 9.0)].concat());
            assert_eq!(r.scale, k, "{note}: {} {:?}", r.scale_source, r.ocr.words.iter().map(|w| &w.value).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_pair_without_its_equals_sign_must_be_a_standard_scale() {
        // the architectural inch-to-foot and engineering inch-to-feet scales, nothing between
        for (pair, k) in [("1/8\" 1'-0\"", Some(96.0)), ("3/32\" 1'-0\"", Some(128.0)), ("1\" 20'", Some(240.0)), ("1\" 50'-0\"", Some(600.0))] {
            assert_eq!(standard_pair_scale(pair), k, "{pair}");
        }
        for pair in ["8\" 16'-8\"", "10\" 1'-9\"", "3\" 6'-2\"", "1/8\" 1'-1\"", "1\" 25'"] {
            assert_eq!(standard_pair_scale(pair), None, "{pair}");
        }
    }

    #[test]
    fn a_copys_own_lettering_left_by_its_symbol_is_filed_as_lettering_and_its_tag_read_once() {
        // Q6636: a copy's own lettering (drawn differently at each copy) is in no block. A copy
        // tagged R10 (its hidden text) whose cluster held the strokes spelling R10 and a stacked
        // second circuit (another hidden text) released them: a reading of those strokes is the
        // TAG the insert prints (not written again, loose: a door's tag read as a room number),
        // and every released stroke lying on a hidden text goes with the lettering. A reading of
        // the same string from strokes the symbol never held, and a released stroke on no text
        // (a leader), stay as they are.
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let st = |pts: Vec<(f64, f64)>| Stroke { pts, closed: false, pen, layer: None, curve_loop: false, curved_loop: false, order: 0 };
        let hidden = |value: &str, at: (f64, f64)| TextOut {
            at,
            end: (at.0 + 18.0, at.1),
            height: 6.0,
            rotation: 0.0,
            width_factor: 1.0,
            value: value.into(),
            pen,
            layer: Some(HIDDEN_TEXT_LAYER.into()),
            style: None,
            order: 0,
        };
        let texts = vec![hidden("R10", (100.0, 100.0)), hidden("R-74", (100.0, 92.0)), hidden("R10", (300.0, 100.0))];
        let strokes = vec![
            st(vec![(101.0, 100.5), (101.0, 105.0)]), // 0: the R of R10, on its tag
            st(vec![(108.0, 100.5), (111.0, 105.0)]), // 1: its 1
            st(vec![(104.0, 92.5), (107.0, 97.0)]),   // 2: the stacked circuit's lettering
            st(vec![(90.0, 90.0), (60.0, 60.0)]),     // 3: a leader, on no text
            st(vec![(301.0, 100.5), (301.0, 105.0)]), // 4: lettering of another R10, no symbol's
        ];
        let inst = SymbolInstance {
            center: (95.0, 100.0),
            stroke_indices: Vec::new(),
            fill_indices: Vec::new(),
            nearby_text: Some("R10".into()),
            nearby_text_idx: Some(0),
            nearby_text_at: Some(((100.0, 100.0), 6.0)),
            ocr_idx: None,
            device_type: Some("R".into()),
            released: vec![0, 1, 2, 3],
        };
        let groups = vec![vec![inst]];
        let reading = |v: &str, at: (f64, f64), of: &[usize]| RecoveredText {
            at,
            height: 6.0,
            value: v.into(),
            stroke_indices: of.iter().copied().collect(),
            pen,
            layer: None,
            unconfirmed: false,
            confidence: None,
            review: false,
            strokes_stay: false,
            rotation: 0.0,
            in_cell: false,
            read_as: None,
        };
        let readings = vec![
            reading("R10", (100.0, 100.0), &[0, 1]),
            reading("R10", (300.0, 100.0), &[4]),
            reading("R-74", (100.0, 92.0), &[2]),
            reading("R10", (100.0, 100.0), &[]),
        ];
        assert_eq!(tag_lettering_readings(&groups, &texts, &readings), vec![0], "only the tag read from the strokes its symbol left");
        let mut filed = released_lettering(&groups, &strokes, &texts);
        filed.sort_unstable();
        assert_eq!(filed, vec![0, 1, 2], "the released strokes on a hidden text are lettering; the leader is not");
        // with no hidden text on the page, nothing is filed as lettering
        let visible: Vec<TextOut> = texts.iter().map(|t| TextOut { layer: None, ..hidden(&t.value, t.at) }).collect();
        assert!(released_lettering(&groups, &strokes, &visible).is_empty());
    }

    #[test]
    fn a_line_drawn_in_pieces_runs_through_its_dashes_end_to_end() {
        // Q6636: the dashes of a grid or centre line (and a wall face drawn in runs) continue
        // past both ends along their own line; a symbol's bar, a dash at a line's end, or a
        // stroke beside a dashed line (off it by a point) does not.
        let pen = Pen { rgb: [0, 0, 0], lw: 0, transp: 0 };
        let st = |pts: Vec<(f64, f64)>| Stroke { pts, closed: false, pen, layer: None, curve_loop: false, curved_loop: false, order: 0 };
        let mut strokes: Vec<Stroke> = (0..6).map(|k| f64::from(k) * 20.0).map(|y| st(vec![(50.0, 200.0 + y), (50.0, 214.0 + y)])).collect();
        // the same line read the other way round, slanted at 30°
        let (c, s) = (30f64.to_radians().cos(), 30f64.to_radians().sin());
        strokes.extend(
            (0..3).map(|k| f64::from(k) * 16.0).map(|t| st(vec![(300.0 + (t + 12.0) * c, 100.0 + (t + 12.0) * s), (300.0 + t * c, 100.0 + t * s)])),
        );
        strokes.push(st(vec![(51.0, 242.0), (51.0, 252.0)])); // beside the line, a point off it
        strokes.push(st(vec![(120.0, 300.0), (132.0, 300.0)])); // a bar on its own
        let lines = LineRuns::new(&strokes);
        let runs: Vec<bool> = strokes.iter().map(|s| lines.continues_both_ways(s)).collect();
        assert_eq!(runs, [false, true, true, true, true, false, false, true, false, false, false]);
    }

    /// The operations of a content stream, as text to compare.
    fn ops_text(ops: impl IntoIterator<Item = lopdf::content::Operation>) -> Vec<String> {
        ops.into_iter().map(|op| format!("{op:?}")).collect()
    }

    #[test]
    fn a_content_stream_read_in_pieces_gives_the_operations_read_whole() {
        // Words that look like operators inside strings, arrays, dictionaries, names and
        // comments; operands that start like operators; every cut point tried (pieces of 1 byte).
        let stream: &[u8] = b"q 1 0 0 1 10 20 cm\n/OC <</MCID 3 /Name /S>> BDC\n0 0 m 10 10 l S\n\
            BT /F1 12 Tf (a \\( Q q ( S ) f) Tj [(b) -120 (c S) 40] TJ <48 65> Tj ET\n\
            % a comment: S f Q\n/GS0 gs true false null 3 ri\t1 1 1 rg 0 0 5 5 re f*\r\n\
            1 0 0 RG 2 w 5 5 m 15 5 l 15 15 l h B EMC Q\n";
        let whole = ops_text(Content::decode(stream).unwrap().operations);
        assert!(whole.len() > 25, "{whole:?}");
        for size in [1, 7, 40, 100_000] {
            assert_eq!(ops_text(Operations::new(stream, size)), whole, "pieces of {size} bytes");
        }
        assert!(content_pieces(stream, 1).len() > 20);
        // Damage half way: the operations before it, none after (as read whole).
        let damaged = b"0 0 m 1 1 l S\n2 2 m 3 3 l S\n4 4 m ) 5 5 l S\n6 6 m 7 7 l S\n";
        let whole = ops_text(Content::decode(damaged).unwrap().operations);
        assert_eq!(ops_text(Operations::new(damaged, 1)), whole);
        assert!(whole.len() < 9, "{whole:?}");
        // From an inline image on (binary data) the stream is not cut.
        let inline = b"0 0 m 1 1 l S\nBI /W 2 /H 1 /BPC 8 /CS /G ID \x00 S\nEI\n2 2 m 3 3 l S\n";
        assert_eq!(content_pieces(inline, 1).len(), 4);
        assert_eq!(ops_text(Operations::new(inline, 1)), ops_text(Content::decode(inline).unwrap().operations));
    }

    #[test]
    fn a_dense_pages_operations_are_decoded_a_piece_at_a_time() {
        // A dense sheet: 200,000 short strokes (600,000 operations, 4.6 MB of content).
        let mut stream = Vec::new();
        for i in 0..200_000u32 {
            let (x, y) = (f64::from(i % 400) * 2.0, f64::from(i / 400) * 1.5);
            stream.extend_from_slice(format!("{x} {y} m {} {} l S\n", x + 1.0, y + 1.0).as_bytes());
        }
        let doc = Document::with_version("1.5");
        let read = |piece_bytes: usize| {
            let mut it = Interp {
                doc: &doc,
                out: Out::default(),
                fonts: HashMap::new(),
                ocg_names: HashMap::new(),
                want_text: true,
                want_images: false,
                want_pictures: false,
                force_layer: None,
                piece_bytes,
            };
            it.run(&stream, None, Gs::default(), 0);
            it.out
        };
        let out = read(CONTENT_PIECE_BYTES);
        assert_eq!(out.ops, 600_000);
        assert_eq!(out.strokes.len(), 200_000);
        // Never more than a piece's operations held at once, not the page's.
        assert!(out.ops_held * 4 <= out.ops, "{} of {} operations held at once", out.ops_held, out.ops);
        // The drawing is the one the whole stream decoded at once gives.
        let whole = read(usize::MAX);
        assert_eq!(whole.ops_held, whole.ops);
        let pts = |o: &Out| o.strokes.iter().map(|s| (s.pts.clone(), s.closed, s.order)).collect::<Vec<_>>();
        assert!(pts(&out) == pts(&whole));
    }
}
