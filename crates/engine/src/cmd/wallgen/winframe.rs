//! A window's body is its frame, set at the plane it is installed in (Q6828).
//!
//! A window doesn't fill its wall's depth: its frame is a few inches deep and stands where its
//! installation puts it. A flanged window's nailing fin laps onto the sheathing, so the frame's
//! outer face is on the sheathing's face and the rest of the wall's depth is the opening's
//! return (the interior jamb extension and the stool). The build makes the window's body that
//! frame, at that plane, from the documents first:
//!
//! 1. **the approved window submittal** (what is bought and installed: its cut sheet's frame
//!    depth and fin), then **the window details** (a detail note naming the frame's depth or its
//!    fin), the ones naming the window's type mark before the typical ones; where an approved
//!    product's depth differs from the detail's, the product is built and the detail's value is
//!    kept beside it as the design value (a correction, with its reason);
//! 2. else the **window's kind** by its schedule row's words (a storefront), trade practice;
//! 3. else the **trade default** (a flanged window, 3 1/4" deep, its fin on the sheathing),
//!    marked as assumed with its basis.
//!
//! The sheathing's face is the wall type's: its legend's layers from the outside face to the
//! sheathing (siding, furring), else, with no sheathing layer, the core's (framing or masonry)
//! outside face, else, with no layers, the wall's outside face. The outside of a wall is the side
//! no other wall stands beyond; a window in a wall with walls beyond both faces (or neither) is
//! centred, and says so. The words are rules data (`winframe.json`); nothing here names a job.

use std::sync::OnceLock;

use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{BuildingSpec, FamilyKind, LayerSide, Made, WallType};
use serde::{Deserialize, Serialize};
use serde_json::json;

const RULES: &str = include_str!("winframe.json");
/// The `kinds` entry a storefront assembly's frame is (Q6904).
const STOREFRONT_KIND: &str = "storefront";
/// Most statements kept (hostile sheets and submittals).
const MAX_SAID: usize = 256;
/// Most characters of a quote, a source or a basis kept.
const MAX_TEXT: usize = 160;
/// Most texts of one sheet, lines of one submittal and marks looked at.
const MAX_TEXTS: usize = 50_000;
const MAX_LINES: usize = 20_000;
const MAX_MARKS: usize = 2_000;
/// Most layers of a wall type summed (hostile legends).
const MAX_LAYERS: usize = cadaddy_walk3d::MAX_ASSEMBLY_LAYERS;
/// A frame's depth when the rules data can't be read, inches (a flanged window's).
const FALLBACK_DEPTH_IN: f64 = 3.25;
/// Where the statements are kept in the building spec (`trades`).
const KEY: &str = "window_frames";

/// The plane a window's frame is set at across its wall.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Plane {
    /// Its outer face on the sheathing's face (a nailing fin lapped onto the sheathing).
    Sheathing,
    /// Its outer face flush with the wall's outside face.
    ExteriorFace,
    /// In the middle of the wall.
    Centre,
    /// Its inner face flush with the wall's inside face.
    InteriorFace,
}

impl Plane {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Plane::Sheathing => "sheathing",
            Plane::ExteriorFace => "exterior_face",
            Plane::Centre => "centre",
            Plane::InteriorFace => "interior_face",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct PlaneWords {
    plane: Option<Plane>,
    words: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Kind {
    name: String,
    words: Vec<String>,
    depth_in: f64,
    plane: Option<Plane>,
    basis: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    window_words: Vec<String>,
    depth_words: Vec<String>,
    depth_reach_chars: usize,
    depth_range_in: [f64; 2],
    planes: Vec<PlaneWords>,
    mark_words: Vec<String>,
    submittal_name_words: Vec<String>,
    sent_back_words: Vec<String>,
    max_submittal_files: usize,
    max_submittal_pages: u32,
    kinds: Vec<Kind>,
    default: Kind,
}

/// The rules data (empty when it can't be read: no statements read, every frame
/// [`FALLBACK_DEPTH_IN`] deep on the sheathing).
pub(crate) fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// Where a statement was read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Origin {
    /// A window detail on the sheets.
    #[default]
    Detail,
    /// An approved window submittal (its cut sheet).
    Product,
}

/// What one detail or submittal says of a window's frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct FrameSaid {
    /// The window type marks it names; none: every window (a typical detail, the job's one
    /// window product).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_in: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plane: Option<Plane>,
    pub from: Origin,
    /// The sheet or the submittal file.
    pub source: String,
    /// The words it was read from.
    pub quote: String,
}

impl FrameSaid {
    fn names(&self, mark: Option<&str>) -> bool {
        mark.is_some_and(|m| self.marks.iter().any(|x| x.trim().eq_ignore_ascii_case(m.trim())))
    }

    fn cited(&self) -> String {
        let what = match self.from {
            Origin::Detail => "window detail",
            Origin::Product => "approved window submittal",
        };
        cut(&format!("{what} {}: {}", self.source, self.quote))
    }
}

/// What the documents say of the windows' frames (`trades.window_frames`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct WindowFrames {
    #[serde(default)]
    pub said: Vec<FrameSaid>,
}

impl WindowFrames {
    /// What a spec keeps.
    pub fn of(sp: &BuildingSpec) -> WindowFrames {
        sp.trades.get(KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
    }

    /// Keep them in the spec (replacing what an earlier read kept); none read: none kept.
    pub fn store(&self, sp: &mut BuildingSpec) {
        if !sp.trades.is_object() {
            sp.trades = json!({});
        }
        let Some(o) = sp.trades.as_object_mut() else { return };
        if self.said.is_empty() {
            o.remove(KEY);
        } else if let Ok(v) = serde_json::to_value(self) {
            o.insert(KEY.into(), v);
        }
    }

    pub fn extend(&mut self, more: Vec<FrameSaid>) {
        for s in more {
            if self.said.len() >= MAX_SAID {
                break;
            }
            if !self.said.contains(&s) {
                self.said.push(s);
            }
        }
    }

    /// One line for the job's progress.
    pub fn summary(&self) -> String {
        let n = |f: Origin| self.said.iter().filter(|s| s.from == f).count();
        format!("{} window frame statements from details, {} from approved submittals", n(Origin::Detail), n(Origin::Product))
    }
}

fn cut(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_TEXT).collect()
}

// ─── Reading ─────────────────────────────────────────────────────────────────

/// Whether `word` stands in `text` whole (its ends not letters or digits), and where first.
fn find_word(text: &str, word: &str) -> Option<usize> {
    let w = word.trim();
    if w.is_empty() {
        return None;
    }
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_ascii_alphanumeric());
    let mut from = 0;
    while let Some(i) = text.get(from..).and_then(|t| t.find(w)).map(|i| i + from) {
        let before = text.get(..i).and_then(|t| t.chars().next_back());
        let after = text.get(i + w.len()..).and_then(|t| t.chars().next());
        if edge(before) && edge(after) {
            return Some(i);
        }
        from = i + w.len().max(1);
    }
    None
}

fn any_word(text: &str, words: &[String]) -> bool {
    words.iter().any(|w| find_word(text, &w.to_ascii_uppercase()).is_some())
}

/// A number of inches written `3`, `3.25`, `1/4`, `3 1/4` or `3-1/4`.
fn mixed(s: &str) -> Option<f64> {
    let s = s.trim().trim_start_matches('-').trim();
    let frac = |f: &str| {
        let (a, b) = f.split_once('/')?;
        let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
        (b > 0.0).then_some(a / b)
    };
    let v = if let Some((whole, f)) = s.split_once([' ', '-']).filter(|(_, f)| f.contains('/')) {
        whole.trim().parse::<f64>().ok()? + frac(f)?
    } else if s.contains('/') {
        frac(s)?
    } else {
        s.parse::<f64>().ok()?
    };
    v.is_finite().then_some(v)
}

/// The inch values written in `text` (uppercase): where each starts and its value (`3 1/4"`,
/// `3-1/4"`, `3.25 IN`). A value written after feet (`3'-6"`) is a length in feet and inches,
/// not a frame's depth: left out.
fn inch_values(text: &str) -> Vec<(usize, f64)> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let numeric = |c: u8| c.is_ascii_digit() || matches!(c, b'.' | b'/' | b' ' | b'-');
    for (i, &c) in b.iter().enumerate() {
        let rest = text.get(i..).unwrap_or_default();
        let unit = c == b'"' || find_word(rest, "IN") == Some(0) || find_word(rest, "INCH") == Some(0) || find_word(rest, "INCHES") == Some(0);
        if !unit {
            continue;
        }
        let mut start = i;
        while start > 0 && b.get(start - 1).is_some_and(|c| numeric(*c)) {
            start -= 1;
        }
        let num = text.get(start..i).unwrap_or_default();
        // The longest run of it that reads as a number: from each digit that begins a word.
        let found = num.char_indices().filter(|(j, ch)| {
            (ch.is_ascii_digit() || *ch == '.')
                && (*j == 0 || num.get(..*j).and_then(|t| t.chars().next_back()).is_some_and(|p| p == ' ' || p == '-'))
        });
        let Some((at, v)) = found.filter_map(|(j, _)| num.get(j..).and_then(mixed).map(|v| (start + j, v))).next() else { continue };
        if text.get(..at).map(str::trim_end).is_some_and(|t| t.ends_with('\'') || t.ends_with("'-")) {
            continue;
        }
        out.push((at, v));
    }
    out
}

/// The frame depth `text` (uppercase) states: an inch value in the rules' range within reach of
/// a depth word (`3 1/4" FRAME`, `FRAME DEPTH: 3-1/4"`), the nearest.
fn depth_of(text: &str, r: &Rules) -> Option<f64> {
    let words: Vec<usize> = r.depth_words.iter().filter_map(|w| find_word(text, &w.to_ascii_uppercase())).collect();
    if words.is_empty() {
        return None;
    }
    let [lo, hi] = r.depth_range_in;
    let reach = r.depth_reach_chars.max(1);
    inch_values(text)
        .into_iter()
        .filter(|(_, v)| *v >= lo && *v <= hi)
        .filter_map(|(at, v)| words.iter().map(|w| w.abs_diff(at)).min().filter(|d| *d <= reach).map(|d| (d, v)))
        .min_by_key(|(d, _)| *d)
        .map(|(_, v)| v)
}

/// The plane `text` (uppercase) states: the first of the rules' planes whose words it has.
fn plane_of(text: &str, r: &Rules) -> Option<Plane> {
    r.planes.iter().find(|p| any_word(text, &p.words)).and_then(|p| p.plane)
}

/// The known window marks `text` (uppercase) names: a mark right after a mark word (`TYPE A`,
/// `WINDOW W2`, `TYPES A, B`).
fn marks_in(text: &str, known: &[String], r: &Rules) -> Vec<String> {
    let toks: Vec<&str> =
        text.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | ':' | '(' | ')' | '&')).filter(|t| !t.is_empty()).collect();
    let mark_word = |t: &str| r.mark_words.iter().any(|w| w.eq_ignore_ascii_case(t));
    let mut out: Vec<String> = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        let Some(m) = known.iter().find(|m| m.trim().eq_ignore_ascii_case(t)) else { continue };
        // After a mark word, or in a list that follows one (`TYPES A, B`).
        let led = toks.get(..i).unwrap_or_default().iter().rev().take(4).any(|p| mark_word(p));
        if led && !out.contains(m) {
            out.push(m.clone());
        }
    }
    out
}

/// What the window details on one sheet say of the frames: each note (a callout's lines joined)
/// that names a window and states a frame depth or a fin.
pub(crate) fn read_sheet(texts: &[TextItem], sheet: &str, known: &[String]) -> Vec<FrameSaid> {
    let r = rules();
    let texts: Vec<TextItem> = texts.iter().take(MAX_TEXTS).cloned().collect();
    let mut out = Vec::new();
    for b in super::super::doccheck::blocks(&texts) {
        let text = b.text.to_ascii_uppercase();
        if !any_word(&text, &r.window_words) {
            continue;
        }
        let (depth_in, plane) = (depth_of(&text, r), plane_of(&text, r));
        if depth_in.is_none() && plane.is_none() {
            continue;
        }
        out.push(FrameSaid { marks: marks_in(&text, known, r), depth_in, plane, from: Origin::Detail, source: cut(sheet), quote: cut(&b.text) });
        if out.len() >= MAX_SAID {
            break;
        }
    }
    out
}

/// Whether a submittal file is a window one by its name.
pub(crate) fn window_file(path: &str) -> bool {
    let name = std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string());
    let up = name.to_ascii_uppercase().replace(['_', '-', '.'], " ");
    any_word(&up, &rules().submittal_name_words)
}

/// What one window submittal's text says of the frame: its first line stating a frame depth and
/// its first naming a fin or a plane, for the marks it names (none: every window). A submittal
/// sent back (rejected, revise and resubmit) says nothing: it isn't what is installed.
pub(crate) fn read_product(text: &str, file: &str, known: &[String]) -> Option<FrameSaid> {
    let r = rules();
    let up = text.to_ascii_uppercase();
    if any_word(&up, &r.sent_back_words) || !any_word(&up, &r.window_words) {
        return None;
    }
    let lines: Vec<&str> = up.lines().map(str::trim).filter(|l| !l.is_empty()).take(MAX_LINES).collect();
    let depth = lines.iter().find_map(|l| depth_of(l, r).map(|v| (v, *l)));
    let plane = lines.iter().find_map(|l| plane_of(l, r).map(|p| (p, *l)));
    if depth.is_none() && plane.is_none() {
        return None;
    }
    let mut marks: Vec<String> = Vec::new();
    for l in &lines {
        for m in marks_in(l, known, r) {
            if !marks.contains(&m) && marks.len() < MAX_MARKS {
                marks.push(m);
            }
        }
    }
    let quote: Vec<&str> = [depth.map(|d| d.1), plane.map(|p| p.1)].into_iter().flatten().collect::<Vec<_>>();
    let mut quote = quote;
    quote.dedup();
    let name = std::path::Path::new(file).file_name().map_or_else(|| file.to_string(), |n| n.to_string_lossy().to_string());
    Some(FrameSaid {
        marks,
        depth_in: depth.map(|d| d.0),
        plane: plane.map(|p| p.0),
        from: Origin::Product,
        source: cut(&name),
        quote: cut(&quote.join(" / ")),
    })
}

/// The job's window submittals read: the PDFs under `roots` named as window ones.
pub(crate) fn read_submittals(roots: &[String], known: &[String]) -> Vec<FrameSaid> {
    let r = rules();
    let files: Vec<String> = super::super::submittals::pdf_files(roots).into_iter().filter(|f| window_file(f)).collect();
    let mut out = Vec::new();
    for f in files.iter().take(r.max_submittal_files) {
        let Ok(bytes) = crate::readfile::read(f) else { continue };
        let Ok(text) = super::super::spec_import::pdf_text_pages(&bytes, f, r.max_submittal_pages.max(1)) else { continue };
        out.extend(read_product(&text, f, known));
    }
    out
}

/// The window type marks of a spec's schedule.
pub(crate) fn window_marks(sp: &BuildingSpec) -> Vec<String> {
    sp.schedule.rows.iter().filter(|r| r.kind == FamilyKind::Window).map(|r| r.mark.trim().to_string()).take(MAX_MARKS).collect()
}

// ─── Resolving ───────────────────────────────────────────────────────────────

/// A window's frame as built: its depth (inches), its plane, what it is by the documents and
/// why, and the detail's depth where the approved product's differs (the design value).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Frame {
    pub depth_in: f64,
    pub plane: Plane,
    pub made: Made,
    pub basis: String,
    pub design: Option<(f64, String)>,
}

/// What the build sets each window's frame by: the documents' statements, the schedule rows'
/// words by mark, the wall types' sheathing faces.
#[derive(Clone, Debug, Default)]
pub(crate) struct Frames {
    said: Vec<FrameSaid>,
    rows: Vec<(String, String)>,
    /// Each wall type's sheathing face: how far in from its outside face, inches.
    sheathing: Vec<(String, Option<f64>)>,
}

/// How far in from a wall type's outside face (side 1) its sheathing's face is, inches: the
/// layers outside its sheathing, else outside its core; none with no layers.
fn sheathing_face(t: &WallType) -> Option<f64> {
    let layers: Vec<&cadaddy_walk3d::AssemblyLayer> =
        t.assembly.as_ref()?.layers.iter().take(MAX_LAYERS).filter(|l| !l.in_cavity && l.thickness_in.is_finite()).collect();
    if layers.is_empty() {
        return None;
    }
    let upto = |stop: &dyn Fn(&cadaddy_walk3d::AssemblyLayer) -> bool| -> Option<f64> {
        let i = layers.iter().position(|l| stop(l))?;
        Some(layers.get(..i).unwrap_or_default().iter().map(|l| l.thickness_in.max(0.0)).sum())
    };
    upto(&|l| l.category.trim().eq_ignore_ascii_case("sheathing")).or_else(|| upto(&|l| l.side != LayerSide::Side1))
}

impl Frames {
    pub fn of(sp: Option<&BuildingSpec>) -> Frames {
        let Some(sp) = sp else { return Frames::default() };
        Frames {
            said: WindowFrames::of(sp).said.into_iter().take(MAX_SAID).collect(),
            rows: sp
                .schedule
                .rows
                .iter()
                .filter(|r| r.kind == FamilyKind::Window)
                .take(MAX_MARKS)
                .map(|r| {
                    let words = [r.kind_type.as_deref(), r.frame.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
                    (r.mark.trim().to_string(), words.to_ascii_uppercase())
                })
                .collect(),
            sheathing: sp.wall_types.iter().take(MAX_MARKS).map(|t| (t.name.clone(), sheathing_face(t))).collect(),
        }
    }

    /// How far in from the outside face of a wall of type `wall_type` its sheathing's face is,
    /// inches; none: its type gives no layers.
    pub fn sheathing_in(&self, wall_type: Option<&str>) -> Option<f64> {
        let n = wall_type?.trim();
        self.sheathing.iter().find(|(t, _)| t.eq_ignore_ascii_case(n)).and_then(|(_, v)| *v)
    }

    /// The frame of a window of type `mark`.
    #[cfg(test)]
    pub fn frame(&self, mark: Option<&str>) -> Frame {
        self.frame_as(mark, false)
    }

    /// Whether `mark`'s schedule row names a storefront kind (`kinds` entry `storefront`).
    pub fn storefront(&self, mark: Option<&str>) -> bool {
        let words = mark.and_then(|m| self.rows.iter().find(|(x, _)| x.eq_ignore_ascii_case(m.trim()))).map(|(_, w)| w.as_str()).unwrap_or("");
        !words.is_empty() && rules().kinds.iter().any(|k| k.name == STOREFRONT_KIND && any_word(words, &k.words))
    }

    /// [`Self::frame`]; a window its row gives no kind is the storefront kind when `storefront`
    /// (a glazed opening built as a storefront assembly by its width, Q6904).
    pub fn frame_as(&self, mark: Option<&str>, storefront: bool) -> Frame {
        let r = rules();
        // The documents first: the type's own before the typical, the product before the detail.
        let rank = |s: &FrameSaid| (if s.names(mark) { 0 } else { 2 }) + usize::from(s.from == Origin::Detail);
        let mut docs: Vec<&FrameSaid> = self.said.iter().filter(|s| s.marks.is_empty() || s.names(mark)).collect();
        docs.sort_by_key(|s| rank(s));
        let [lo, hi] = r.depth_range_in;
        let fits = |v: f64| v.is_finite() && v >= lo && v <= hi;
        let depth = docs.iter().find_map(|s| s.depth_in.filter(|v| fits(*v)).map(|v| (v, *s)));
        let plane = docs.iter().find_map(|s| s.plane.map(|p| (p, *s)));
        // The window's kind by its row's words, else the default.
        let words = mark.and_then(|m| self.rows.iter().find(|(x, _)| x.eq_ignore_ascii_case(m.trim()))).map(|(_, w)| w.as_str()).unwrap_or("");
        let kind = r
            .kinds
            .iter()
            .find(|k| !words.is_empty() && any_word(words, &k.words))
            .or_else(|| r.kinds.iter().find(|k| storefront && k.name == STOREFRONT_KIND))
            .unwrap_or(&r.default);
        let kind_depth = if fits(kind.depth_in) { kind.depth_in } else { FALLBACK_DEPTH_IN };
        let kind_plane = kind.plane.unwrap_or(Plane::Sheathing);
        let made = if depth.is_some() || plane.is_some() { Made::Derived } else { Made::Inferred };
        let mut basis: Vec<String> = Vec::new();
        match (depth, plane) {
            (Some((_, d)), Some((_, p))) if std::ptr::eq(d, p) => basis.push(d.cited()),
            _ => {
                basis.extend(depth.map(|(_, s)| format!("depth: {}", s.cited())));
                basis.extend(plane.map(|(_, s)| format!("plane: {}", s.cited())));
            }
        }
        if depth.is_none() || plane.is_none() {
            let what = match (depth.is_none(), plane.is_none()) {
                (true, true) => "",
                (true, false) => "depth ",
                _ => "plane ",
            };
            basis.push(format!("{what}{}", kind.basis.trim()).trim().to_string());
        }
        // A detail's depth the approved product differs from: the product is built, the detail's
        // value kept beside it.
        let design = depth.filter(|(_, s)| s.from == Origin::Product).and_then(|(v, _)| {
            docs.iter()
                .filter(|s| s.from == Origin::Detail)
                .find_map(|s| s.depth_in.filter(|d| fits(*d) && (d - v).abs() > 0.125).map(|d| (d, s.cited())))
        });
        Frame { depth_in: depth.map_or(kind_depth, |d| d.0), plane: plane.map_or(kind_plane, |p| p.0), made, basis: cut(&basis.join("; ")), design }
    }
}

#[cfg(test)]
mod tests;
