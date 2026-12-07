//! The drawing in .cdy chunks (schema v1): what each chunk holds, and the mapping both ways.
//!
//! | tag  | holds | encoding |
//! |------|-------|----------|
//! | MANI | manifest: format and writer versions, counts, units, extents, the thumbnail's chunk | JSON |
//! | HEAD | the header variables | tokens (postcard) |
//! | TABL | layers, linetypes, styles, views, viewports, UCSs, layer states, groups, plot style tables, constraints, parameters, scale list, handle seed, saved hidden objects | tokens |
//! | BLKS | block definitions, each `[name, block, objects]` (one per chunk) | tokens |
//! | ENTS | model space objects, a chunk of the drawing's object store (up to [`ENTITY_CHUNK`]) each, in draw order | tokens |
//! | LAYO | one layout with its paper space objects, `[layout, objects]` | tokens |
//! | FRGN | file data CADaddy keeps without modelling it | tokens |
//! | BSPC | the building spec | JSON text |
//! | TOUR | the camera tours | JSON text |
//! | BCFI | the BCF issues | JSON text |
//! | SCH4 | the 4D schedule | JSON text |
//! | PRTS | the parametric parts (parameters, feature trees) | JSON text |
//! | OVRD | the overrides of generated elements | JSON text |
//! | AGNT | the agent state (notes, review decisions, change log) | JSON text |
//! | IMCK | the import accuracy check results | JSON text |
//! | EMBD | one embedded file (a texture image, the baked lightmap): `name length u32, name, bytes` | raw |
//! | THMB | a PNG preview | raw |
//! | SHTI | a print set's sheet index: which ENTS chunks hold only one sheet's objects ([`super::sheets`]) | JSON |
//!
//! ENTS is schema v2 when it holds a mesh large enough for binary buffers ([`super::meshbuf`]).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cadaddy_doc::foreign::{Foreign, ForeignExtra, ForeignObject};
use cadaddy_doc::{Block, Drawing, Entity, EntityStore, Handle, Layout, RawTag};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use web_time::Instant;

use super::container::{self, Read};
use super::tokens;

/// Model space objects per ENTS chunk (as many as one `EntityStore` chunk holds).
pub const ENTITY_CHUNK: usize = 1024;
/// The schema version of each chunk type this reader and writer know.
const V1: u16 = 1;
/// Longest text part read (hostile files), and so the longest one written: a save never writes a
/// part this reader would refuse.
pub(super) const MAX_TEXT: usize = 64 << 20;
/// Longest overrides part read. The override store is written in parts of [`OVERRIDES_PART`]
/// bytes; this also takes the one long part an earlier writer made of a large store (Q6774).
pub(super) const MAX_OVERRIDES_TEXT: usize = 1 << 30;
/// About how long each part of a large override store is written.
pub(super) const OVERRIDES_PART: usize = 32 << 20;
/// The chunk types that are not text: structure, the embedded files and the preview.
const BINARY_PARTS: [&[u8; 4]; 10] = [b"MANI", b"HEAD", b"TABL", b"BLKS", b"ENTS", b"LAYO", b"FRGN", b"EMBD", b"THMB", b"SHTI"];
/// The text parts (JSON or plain text, one chunk each, rewritten when their bytes change) and what
/// each holds. The writer, the incremental save's `seed` and the reader all go through this one
/// table, so a new tag cannot be added to one and missed in another.
pub(super) const TEXT_PARTS: [(&[u8; 4], &str); 10] = [
    (b"BSPC", "building spec"),
    (b"TOUR", "camera tours"),
    (b"BCFI", "BCF issues"),
    (b"SCH4", "4D schedule"),
    (b"PRTS", "parametric parts"),
    (b"OVRD", "overrides"),
    (b"AGNT", "agent notes and review decisions"),
    (b"IMCK", "import check results"),
    (b"BIMT", "BIM types"),
    (b"PRUL", "project rules"),
];

/// A chunk type this version reads.
pub(super) fn is_known(tag: &[u8; 4]) -> bool {
    BINARY_PARTS.contains(&tag) || is_text(tag)
}

/// A text part's chunk type.
pub(super) fn is_text(tag: &[u8; 4]) -> bool {
    TEXT_PARTS.iter().any(|(t, _)| *t == tag)
}

/// The text a drawing keeps in the part `tag`; `None` when it has none (the part is left out).
pub(super) fn text_of<'a>(d: &'a Drawing, tag: &[u8; 4]) -> Option<std::borrow::Cow<'a, str>> {
    use std::borrow::Cow;
    let own = |t: &'a Option<String>| t.as_deref().map(Cow::Borrowed);
    match tag {
        b"BSPC" => own(&d.building_spec),
        b"TOUR" => own(&d.tours),
        b"BCFI" => own(&d.bcf),
        b"SCH4" => own(&d.schedule4d),
        b"PRTS" => own(&d.parts),
        b"OVRD" => own(&d.overrides),
        b"AGNT" => own(&d.agent),
        b"IMCK" => own(&d.import_check),
        b"BIMT" => d.bim_types.to_json().ok().filter(|_| !d.bim_types.is_empty()).map(Cow::Owned),
        b"PRUL" => d.project_rules.to_json().ok().filter(|_| !d.project_rules.is_empty()).map(Cow::Owned),
        _ => None,
    }
}

/// The text parts of `d` as written, in [`TEXT_PARTS`] order, each one chunk: the override store in
/// as many as it takes ([`overrides_parts`]). A part the reader would refuse is an error: the save
/// fails rather than write what the next open drops (Q6774).
pub(super) fn text_parts(d: &Drawing) -> Result<Vec<([u8; 4], std::borrow::Cow<'_, str>)>, String> {
    let mut out = Vec::new();
    for (tag, what) in TEXT_PARTS {
        let Some(t) = text_of(d, tag) else { continue };
        if tag == b"OVRD" {
            out.extend(overrides_parts(t)?.into_iter().map(|p| (*tag, p)));
            continue;
        }
        if t.len() > MAX_TEXT {
            return Err(too_long(what, t.len(), MAX_TEXT));
        }
        out.push((*tag, t));
    }
    Ok(out)
}

fn too_long(what: &str, len: usize, max: usize) -> String {
    format!(
        "the {what} take {} MB, more than a .cdy file holds in one part ({} MB): not saved, so nothing is lost at the next open",
        len >> 20,
        max >> 20
    )
}

/// The override store's text as the parts written: as it is when it fits in one part; else split
/// into stores of a run of items each ([`cadaddy_doc::overrides::Overrides::to_parts`]). A store
/// the reader couldn't read (kept as it was, [`read_overrides`]) is written back as it was read.
fn overrides_parts(t: std::borrow::Cow<'_, str>) -> Result<Vec<std::borrow::Cow<'_, str>>, String> {
    use std::borrow::Cow;
    // Unread parts kept side by side: each written back as it was.
    if t.starts_with('[')
        && let Ok(kept) = serde_json::from_str::<Vec<String>>(&t)
    {
        if let Some(long) = kept.iter().find(|p| p.len() > MAX_OVERRIDES_TEXT) {
            return Err(too_long("overrides", long.len(), MAX_OVERRIDES_TEXT));
        }
        return Ok(kept.into_iter().map(Cow::Owned).collect());
    }
    if t.len() <= OVERRIDES_PART {
        return Ok(vec![t]);
    }
    match cadaddy_doc::overrides::Overrides::from_json(&t) {
        Ok(o) => Ok(o.to_parts(OVERRIDES_PART, MAX_OVERRIDES_TEXT)?.into_iter().map(Cow::Owned).collect()),
        Err(_) if t.len() <= MAX_OVERRIDES_TEXT => Ok(vec![t]),
        Err(_) => Err(too_long("overrides", t.len(), MAX_OVERRIDES_TEXT)),
    }
}

/// Put the override store's parts (`parts`, in file order) into `d`: read and put together. When
/// they don't read (damaged, or a newer CADaddy's), they are kept as they were and noted: the
/// next save writes them back unchanged, and the engine refuses to change a store it can't read,
/// so they are never saved over (Q6774: they were dropped, and the next save kept only the
/// overrides made since).
fn read_overrides(d: &mut Drawing, parts: Vec<Vec<u8>>, notes: &mut Vec<String>) {
    if parts.is_empty() {
        return;
    }
    let mut texts = Vec::with_capacity(parts.len());
    for p in parts {
        match String::from_utf8(p).ok().filter(|t| t.len() <= MAX_OVERRIDES_TEXT) {
            Some(t) => texts.push(t),
            None => notes.push("a part of the overrides couldn't be read and was left out".into()),
        }
    }
    if texts.is_empty() {
        notes.push("the overrides couldn't be read".into());
        return;
    }
    match cadaddy_doc::overrides::Overrides::from_parts(&texts).and_then(|o| o.to_json().map_err(|e| format!("overrides: {e}"))) {
        Ok(t) => d.overrides = Some(t).into(),
        Err(e) => {
            notes.push(format!(
                "the overrides couldn't be read ({e}); they are kept as they are: saving keeps them, and they can't be changed until they read"
            ));
            let kept = match texts.len() {
                1 => texts.pop(),
                _ => serde_json::to_string(&texts).ok(),
            };
            d.overrides = kept.into();
        }
    }
}

/// Put the text of the part `tag` into `d`, checked as the DXF reader checks it; what doesn't read
/// is noted and left out.
fn set_text(d: &mut Drawing, tag: &[u8; 4], data: Vec<u8>, notes: &mut Vec<String>) {
    let what = TEXT_PARTS.iter().find(|(t, _)| *t == tag).map_or("a text part", |(_, w)| *w);
    let Some(text) = String::from_utf8(data).ok().filter(|t| t.len() <= MAX_TEXT) else {
        notes.push(format!("the {what} couldn't be read"));
        return;
    };
    let is_object = |t: &str| serde_json::from_str::<Value>(t).is_ok_and(|v| v.is_object());
    match tag {
        b"BSPC" => d.building_spec = Some(text).into(),
        b"TOUR" => d.tours = Some(text).into(),
        b"BCFI" => d.bcf = Some(text).into(),
        b"PRTS" => d.parts = Some(text).into(),
        b"SCH4" => match cadaddy_walk3d::fourd::Schedule4d::from_json(Some(&text)) {
            Ok(s) => d.schedule4d = s.to_json().into(),
            Err(e) => notes.push(format!("the {what} couldn't be read: {e}")),
        },
        // Any JSON object (the engine checks it when it reads it).
        b"AGNT" if is_object(&text) => d.agent = Some(text).into(),
        b"IMCK" if is_object(&text) => d.import_check = Some(text).into(),
        b"BIMT" => match cadaddy_doc::bimspec::BimTypes::from_json(&text) {
            Ok(t) => d.bim_types = t,
            Err(e) => notes.push(format!("the {what} couldn't be read: {e}")),
        },
        b"PRUL" => match cadaddy_doc::projrules::ProjectRules::from_json(&text) {
            Ok(r) => d.project_rules = r,
            Err(e) => notes.push(format!("the {what} couldn't be read: {e}")),
        },
        _ => notes.push(format!("the {what} couldn't be read")),
    }
}
/// Most files one drawing embeds.
const MAX_EMBEDDED: usize = 100_000;

/// The newest schema of a chunk type this version reads.
pub(super) fn max_version(tag: &[u8; 4]) -> u16 {
    if tag == b"ENTS" { 2 } else { V1 }
}

/// What the file was read with besides the drawing: notes about damaged or unread parts.
#[derive(Clone, Debug, Default)]
pub struct ReadReport {
    pub notes: Vec<String>,
    pub manifest: Option<Value>,
    pub thumbnail: Option<Vec<u8>>,
    /// Where the read's time went, and how much inflated data it held at once.
    pub profile: OpenProfile,
}

/// Where reading a .cdy file spends its time, and the inflated bytes it holds. The parts done
/// chunk by chunk on all cores are CPU time summed over the cores (`parallel` is their wall
/// time); `assemble` runs on one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenProfile {
    /// Wall time of the whole read.
    pub total: Duration,
    /// Wall time of the chunk-by-chunk part: checksums, inflating, decoding, building objects.
    pub parallel: Duration,
    /// Checking and inflating the chunks (summed over the cores).
    pub inflate: Duration,
    /// Model space chunks' binary mesh buffers split off their tokens (summed over the cores).
    pub decode: Duration,
    /// Model space objects built as their tokens are read (summed over the cores). Before Q6399
    /// the tokens were first decoded into a value tree, counted in `decode`.
    pub construct: Duration,
    /// The rest, in file order on one core: header, tables, blocks, layouts, the other parts, and
    /// the objects put into the drawing's store and its handle index.
    pub assemble: Duration,
    /// The chunks read and the bytes they inflate to.
    pub chunks: usize,
    pub raw_bytes: u64,
    /// The most inflated bytes held at once. A model space chunk's bytes are let go as soon as its
    /// objects are built, so this stays a few chunks however large the file is.
    pub raw_peak: u64,
}

/// [`OpenProfile`]'s counters, shared by the cores reading chunks.
#[derive(Default)]
pub(super) struct Meter {
    inflate: AtomicU64,
    decode: AtomicU64,
    construct: AtomicU64,
    raw: AtomicU64,
    held: AtomicU64,
    peak: AtomicU64,
}

impl Meter {
    fn time<T>(counter: &AtomicU64, f: impl FnOnce() -> T) -> T {
        let t = Instant::now();
        let r = f();
        counter.fetch_add(u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX), Ordering::Relaxed);
        r
    }
    /// `n` inflated bytes now held.
    fn hold(&self, n: usize) {
        let n = n as u64;
        self.raw.fetch_add(n, Ordering::Relaxed);
        let now = self.held.fetch_add(n, Ordering::Relaxed).saturating_add(n);
        self.peak.fetch_max(now, Ordering::Relaxed);
    }
    /// `n` inflated bytes let go.
    fn release(&self, n: usize) {
        // A compare-and-swap loop: `fetch_update` is deprecated on newer toolchains, and its new
        // name is missing on older ones.
        let mut h = self.held.load(Ordering::Relaxed);
        while let Err(now) = self.held.compare_exchange_weak(h, h.saturating_sub(n as u64), Ordering::Relaxed, Ordering::Relaxed) {
            h = now;
        }
    }
    fn nanos(counter: &AtomicU64) -> Duration {
        Duration::from_nanos(counter.load(Ordering::Relaxed))
    }
}

/// The inflated bytes a chunk read holds.
fn raw_len(r: &Read) -> usize {
    match r {
        Read::Ok(c) => c.data.len(),
        Read::Damaged { salvage, .. } => salvage.len(),
    }
}

/// A chunk as the chunk-by-chunk part leaves it: a model space chunk already turned into its
/// objects (its bytes let go), any other chunk as read.
enum Prepared {
    /// The objects and the notes about ones that couldn't be read; `None` when the chunk doesn't
    /// decode to a list.
    Objects(Option<(Vec<Entity>, Vec<String>)>),
    Chunk(Read),
}

fn prepare(r: Read, m: &Meter) -> Prepared {
    match r {
        Read::Ok(c) if &c.tag == b"ENTS" && c.version <= max_version(b"ENTS") => {
            let objects = entity_list(&c.data, c.version, m);
            m.release(c.data.len());
            Prepared::Objects(objects)
        }
        r => Prepared::Chunk(r),
    }
}

/// The tables chunk.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tables {
    layers: Value,
    linetypes: Value,
    text_styles: Value,
    dim_styles: Value,
    mleader_styles: Value,
    table_styles: Value,
    mline_styles: Value,
    views: Value,
    vports: Value,
    ucss: Value,
    layer_states: Value,
    groups: Value,
    plot_style_tables: Value,
    constraints: Value,
    parametric: Value,
    scales: Value,
    handseed: u64,
    hidden_saved: bool,
    hidden: Vec<u64>,
    // Added after the first files (keys a file lacks read as empty). They were left out, so a
    // .cdy file lost its materials, layer filters and field values (tester 0.7.7e).
    #[serde(default)]
    layer_filters: Value,
    #[serde(default)]
    materials: Value,
    /// The sun and render exposure (tester 0.7.7g: SUNPROPERTIES and RENDEREXPOSURE came back
    /// as defaults from .cdy).
    #[serde(default)]
    sun: Value,
    /// The plot stamp's settings (a layout's page setup says whether it plots it).
    #[serde(default)]
    plot_stamp: Value,
    /// Drawing properties (DWGPROPS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    properties: Option<cadaddy_doc::dwgprops::DwgProps>,
    /// The geographic location (GEOGRAPHICLOCATION).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    geo: Option<cadaddy_doc::geo::GeoLocation>,
    /// (object handle, its field values) in handle order.
    #[serde(default)]
    field_values: Vec<(u64, Vec<String>)>,
    /// Handles another program's file gave its table records and objects (`KIND/NAME`, handle),
    /// kept for when the drawing is saved as DXF or DWG again.
    #[serde(default)]
    kept_handles: Vec<(String, u64)>,
    /// The building spec and the saved viewpoints and tours (JSON text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    building_spec: Option<String>,
    /// Shape files loaded for SHAPE (LOAD).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    shape_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tours: Option<String>,
    /// The layout a file marks active (found missing by the field guard test).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    active_layout: Option<String>,
}

/// The unmodelled file data, as a stable mirror of [`Foreign`] (its tuple-keyed maps as lists).
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct ForeignV1 {
    classes: Vec<Vec<RawTag>>,
    objects: Vec<(u64, String, Vec<RawTag>)>,
    dictionary: Vec<(String, u64)>,
    entities: Vec<(u64, ExtraV1)>,
    records: Vec<((String, String), ExtraV1)>,
    targets: Vec<(u64, (String, String))>,
    data_store: Vec<RawTag>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    class_order: Vec<String>,
    /// The classes are the file's whole CLASSES ([`Foreign::complete_class_table`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    complete_class_table: bool,
    /// The `$ACADVER` of the file the data was read from ([`Foreign::version`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    version: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExtraV1 {
    xdict: Option<u64>,
    reactors: Vec<u64>,
    xdata: Vec<RawTag>,
    color_book: Option<(String, String)>,
    props: Vec<RawTag>,
}

impl From<&ForeignExtra> for ExtraV1 {
    fn from(x: &ForeignExtra) -> Self {
        ExtraV1 {
            xdict: x.xdict.map(|h| h.0),
            reactors: x.reactors.iter().map(|h| h.0).collect(),
            xdata: x.xdata.clone(),
            color_book: x.color_book.clone(),
            props: x.props.clone(),
        }
    }
}

impl From<ExtraV1> for ForeignExtra {
    fn from(x: ExtraV1) -> Self {
        ForeignExtra {
            xdict: x.xdict.map(Handle),
            reactors: x.reactors.into_iter().map(Handle).collect(),
            xdata: x.xdata,
            color_book: x.color_book,
            props: x.props,
        }
    }
}

pub(super) fn foreign_v1(f: &Foreign) -> ForeignV1 {
    ForeignV1 {
        classes: f.classes.clone(),
        complete_class_table: f.complete_class_table,
        objects: f.objects.iter().map(|o| (o.handle.0, o.kind.clone(), o.tags.clone())).collect(),
        dictionary: f.dictionary.iter().map(|(k, h)| (k.clone(), h.0)).collect(),
        entities: f.entities.iter().map(|(h, x)| (h.0, x.into())).collect(),
        records: f.records.iter().map(|(k, x)| (k.clone(), x.into())).collect(),
        targets: f.targets.iter().map(|(h, k)| (h.0, k.clone())).collect(),
        data_store: f.data_store.clone(),
        class_order: f.class_order.clone(),
        version: f.version.clone(),
    }
}

pub(super) fn foreign_from(v: ForeignV1) -> Foreign {
    Foreign {
        classes: v.classes,
        complete_class_table: v.complete_class_table,
        objects: v.objects.into_iter().map(|(h, kind, tags)| ForeignObject { handle: Handle(h), kind, tags }).collect(),
        dictionary: v.dictionary.into_iter().map(|(k, h)| (k, Handle(h))).collect(),
        entities: v.entities.into_iter().map(|(h, x)| (Handle(h), x.into())).collect::<BTreeMap<_, _>>(),
        records: v.records.into_iter().map(|(k, x)| (k, x.into())).collect::<BTreeMap<_, _>>(),
        targets: v.targets.into_iter().map(|(h, k)| (Handle(h), k)).collect::<BTreeMap<_, _>>(),
        data_store: v.data_store,
        class_order: v.class_order,
        version: v.version,
    }
}

fn value<T: Serialize>(t: &T) -> Result<Value, String> {
    serde_json::to_value(t).map_err(|e| e.to_string())
}

/// The objects of a block or layout (which their own serde form leaves out), in draw order.
fn objects(store: &EntityStore) -> Result<Value, String> {
    store.iter().map(|e| value(e.as_ref())).collect::<Result<Vec<_>, _>>().map(Value::Array)
}

/// The objects of a block or layout read back; damaged ones are noted and left out.
fn store_from(v: Value, notes: &mut Vec<String>) -> EntityStore {
    let mut store = EntityStore::new();
    if let Value::Array(list) = v {
        for item in list {
            if let Some(e) = take::<Entity>(item, "an object", notes) {
                store.push(e);
            }
        }
    } else {
        notes.push("a list of objects was damaged".into());
    }
    store
}

/// A `[record, objects]` or `[name, record, objects]` item split into its parts.
fn parts<const N: usize>(v: Value) -> Option<[Value; N]> {
    let Value::Array(list) = v else { return None };
    list.try_into().ok()
}

fn take<T: DeserializeOwned>(v: Value, what: &str, notes: &mut Vec<String>) -> Option<T> {
    match serde_json::from_value(v) {
        Ok(t) => Some(t),
        Err(e) => {
            notes.push(format!("{what} couldn't be read ({e})"));
            None
        }
    }
}

/// The manifest chunk's JSON: format and writer, units, extents, counts, the preview's chunk.
pub(super) fn manifest(d: &Drawing, thumbnail: bool) -> Vec<u8> {
    // The sheets out of memory are where the set says they are.
    let ext = d.sheet_store.parked.iter().filter(|p| !p.chunks.is_empty()).fold(d.extents(&cadaddy_doc::Space::Model), |b, p| b.union(&p.rect));
    let manifest = json!({
        "format": container::FORMAT_VERSION,
        "writer": format!("CADaddy {}", env!("CARGO_PKG_VERSION")),
        "insunits": d.header.i64("INSUNITS", 0),
        "measurement": d.header.i64("MEASUREMENT", 0),
        "extents": if ext.is_empty() { Value::Null } else { json!([ext.min.x, ext.min.y, ext.max.x, ext.max.y]) },
        "objects": d.model.len().saturating_add(d.sheet_store.parked_objects()),
        "blocks": d.blocks.len(),
        "layouts": d.layouts.iter().map(|l| l.name.clone()).collect::<Vec<_>>(),
        "thumbnail": thumbnail.then_some("THMB"),
        "buildingSpec": d.building_spec.is_some(),
        "tours": d.tours.is_some(),
        "bcf": d.bcf.is_some(),
        "schedule4d": d.schedule4d.is_some(),
        "parts": d.parts.is_some(),
        "bimTypes": d.bim_types.len(),
        "projectRules": !d.project_rules.is_empty(),
        "embedded": d.embedded.keys().collect::<Vec<_>>(),
        "importCheck": d.import_check.as_ref().and_then(|s| serde_json::from_str::<Value>(s).ok()),
    });
    serde_json::to_string_pretty(&manifest).unwrap_or_default().into_bytes()
}

/// The header chunk's payload.
pub(super) fn header(d: &Drawing) -> Result<Vec<u8>, String> {
    // A variable holding a NaN or infinite number would be written as null, which no variable
    // reads back (and used to make the whole header unreadable): it is left out.
    let finite = |v: &cadaddy_doc::HVal| match v {
        cadaddy_doc::HVal::Real(r) => r.is_finite(),
        cadaddy_doc::HVal::Point(p) => p.x.is_finite() && p.y.is_finite() && p.z.is_finite(),
        _ => true,
    };
    let kept = cadaddy_doc::Header { vars: d.header.vars.iter().filter(|(_, v)| finite(v)).map(|(k, v)| (k.clone(), v.clone())).collect() };
    Ok(tokens::encode(&value(&kept)?))
}

/// The header read variable by variable: one that doesn't read is named in a note and left at
/// its default, the others are kept.
fn header_from(v: Value, notes: &mut Vec<String>) -> Option<cadaddy_doc::Header> {
    let Value::Object(mut top) = v else {
        notes.push("the drawing settings (header) couldn't be read: not a list of settings".into());
        return None;
    };
    let Some(Value::Object(vars)) = top.remove("vars") else {
        notes.push("the drawing settings (header) couldn't be read: no list of settings in it".into());
        return None;
    };
    let mut h = cadaddy_doc::Header::default();
    let mut bad: Vec<String> = Vec::new();
    for (name, val) in vars {
        match serde_json::from_value::<cadaddy_doc::HVal>(val) {
            Ok(x) => {
                h.vars.insert(name, x);
            }
            Err(_) => bad.push(name),
        }
    }
    if !bad.is_empty() {
        let more = bad.len().saturating_sub(10);
        let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
        notes.push(format!(
            "the drawing settings (header) couldn't be read for {}{tail}: those stay at their defaults, the other settings were kept",
            bad.iter().take(10).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    Some(h)
}

/// Where each field of [`Drawing`] is persisted. The destructure names every field (no `..`), so
/// adding a field to `Drawing` stops compiling here until someone decides where .cdy keeps it, or
/// lists it as session-only. The test `every_persisted_field_round_trips` then proves it.
#[allow(dead_code)]
fn field_guard(d: &Drawing) {
    let Drawing {
        // HEAD
        header: _,
        // FRGN
        foreign: _,
        // TABL
        layers: _,
        linetypes: _,
        text_styles: _,
        shape_files: _,
        dim_styles: _,
        mleader_styles: _,
        table_styles: _,
        mline_styles: _,
        active_layout: _,
        views: _,
        vports: _,
        ucss: _,
        layer_states: _,
        layer_filters: _,
        groups: _,
        plot_style_tables: _,
        constraints: _,
        parametric: _,
        scales: _,
        handseed: _,
        hidden_objects: _,
        hidden_saved: _,
        materials: _,
        sun: _,
        geo: _,
        plot_stamp: _,
        properties: _,
        kept_handles: _,
        field_values: _,
        // ENTS (the parked sheets' chunks as stored) and SHTI (the sheets they are filed under)
        sheet_store: _,
        // BLKS, ENTS, LAYO
        blocks: _,
        model: _,
        layouts: _,
        // The text parts (TEXT_PARTS)
        bim_types: _,
        project_rules: _,
        building_spec: _,
        tours: _,
        bcf: _,
        schedule4d: _,
        parts: _,
        overrides: _,
        agent: _,
        import_check: _,
        // EMBD
        embedded: _,
        // Session only, never written: why the reader left things out, the REFEDIT in progress,
        // the records the reader skipped.
        read_notes: _,
        refedit: _,
        skipped_records: _,
        // A save option on the copy SAVEAS `portableFonts` writes (DWG/DXF only).
        portable_fonts: _,
    } = d;
}

/// The tables chunk's payload.
pub(super) fn tables(d: &Drawing) -> Result<Vec<u8>, String> {
    field_guard(d);
    let tables = Tables {
        layers: value(&d.layers)?,
        linetypes: value(&d.linetypes)?,
        text_styles: value(&d.text_styles)?,
        dim_styles: value(&d.dim_styles)?,
        mleader_styles: value(&d.mleader_styles)?,
        table_styles: value(&d.table_styles)?,
        mline_styles: value(&d.mline_styles)?,
        views: value(&d.views)?,
        vports: value(&d.vports)?,
        ucss: value(&d.ucss)?,
        layer_states: value(&d.layer_states)?,
        groups: value(&d.groups)?,
        plot_style_tables: value(&d.plot_style_tables)?,
        constraints: value(&d.constraints)?,
        parametric: value(&d.parametric)?,
        scales: value(&d.scales)?,
        handseed: d.handseed,
        hidden_saved: d.hidden_saved,
        hidden: if d.hidden_saved { d.hidden_objects.iter().map(|h| h.0).collect() } else { Vec::new() },
        layer_filters: value(&d.layer_filters)?,
        materials: value(&d.materials)?,
        sun: value(&d.sun)?,
        plot_stamp: value(&d.plot_stamp)?,
        properties: Some(d.properties.clone()).filter(|p| !p.is_empty()),
        geo: d.geo.clone(),
        field_values: d.field_values.iter().map(|(h, v)| (h.0, v.clone())).collect(),
        kept_handles: d.kept_handles.iter().map(|(k, h)| (k.clone(), *h)).collect(),
        // The BSPC and TOUR chunks hold these now (so a new tour appends only its chunk); the
        // fields are still read from files written before.
        building_spec: None,
        tours: None,
        shape_files: d.shape_files.clone(),
        active_layout: d.active_layout.clone(),
    };
    Ok(tokens::encode(&value(&tables)?))
}

/// A block chunk's payload: one `[name, block, objects]`.
pub(super) fn block(name: &str, b: &Block) -> Result<Vec<u8>, String> {
    Ok(tokens::encode(&json!([[name, value(b)?, objects(&b.entities)?]])))
}

/// A model space chunk's schema version and payload: one chunk of the store's objects.
pub(super) fn entities(items: &[Arc<Entity>]) -> Result<(u16, Vec<u8>), String> {
    super::meshbuf::encode(items)
}

/// An embedded file's payload.
pub(super) fn embedded(name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + name.len() + bytes.len());
    out.extend_from_slice(&(name.len() as u32).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(bytes);
    out
}

/// An embedded file's name and bytes; `None` when the payload is damaged.
pub(super) fn embedded_from(data: &[u8]) -> Option<(String, &[u8])> {
    let n = usize::try_from(u32::from_le_bytes(data.get(..4)?.try_into().ok()?)).ok()?;
    let name = std::str::from_utf8(data.get(4..4usize.checked_add(n)?)?).ok()?;
    Some((name.to_string(), data.get(4 + n..)?))
}

/// Whether an embedded file is already compressed (an image), so isn't deflated again.
pub(super) fn packed(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".webp", ".gif"].iter().any(|x| n.ends_with(x))
}

/// A layout chunk's payload.
pub(super) fn layout(l: &Layout) -> Result<Vec<u8>, String> {
    Ok(tokens::encode(&json!([value(l)?, objects(&l.entities)?])))
}

/// The kept file data's payload.
pub(super) fn foreign(f: &Foreign) -> Result<Vec<u8>, String> {
    Ok(tokens::encode(&value(&foreign_v1(f))?))
}

/// The drawing as a .cdy file; `thumbnail` a PNG preview to embed.
pub fn write(d: &Drawing, thumbnail: Option<&[u8]>) -> Result<Vec<u8>, String> {
    super::save::write_full(d, thumbnail.map(<[u8]>::to_vec)).map(|(bytes, _)| bytes)
}

/// A chunk tag as notes name it: its four letters, or "damaged" when they aren't letters (a
/// note printed "a ���� part").
fn tag_name(tag: &[u8; 4]) -> String {
    if tag.iter().all(u8::is_ascii_alphanumeric) { String::from_utf8_lossy(tag).into_owned() } else { "damaged".into() }
}

/// A model space chunk's objects, with notes about the ones that couldn't be read; `None` when
/// the chunk doesn't decode to a list.
pub(super) fn entity_list(data: &[u8], version: u16, m: &Meter) -> Option<(Vec<Entity>, Vec<String>)> {
    // Version 2 keeps mesh geometry in binary buffers after the objects (`meshbuf`).
    let (toks, mut meshes) = Meter::time(&m.decode, || if version == 2 { super::meshbuf::split(data) } else { Some((data, Default::default())) })?;
    // The objects are built as their tokens are read: no token list or value tree of the chunk
    // in between (they held ~12 times the chunk's bytes, and were most of the time; Q6399).
    Meter::time(&m.construct, || {
        let mut notes = Vec::new();
        let mut items = Vec::with_capacity(ENTITY_CHUNK);
        super::tokstream::each_in_list::<Entity>(toks, |i, r| match r {
            Ok(mut e) => {
                if let Some(m) = meshes.remove(&i) {
                    super::meshbuf::fill(&mut e, m);
                }
                items.push(e);
            }
            Err(why) => notes.push(format!("an object couldn't be read ({why})")),
        })?;
        items.shrink_to_fit();
        Some((items, notes))
    })
}

/// The draw-order place (a chunk id, [`cadaddy_doc::ChunkRef::order`]) of the model space chunk at
/// `place` among a file's ENTS chunks.
fn order_of(place: usize) -> u32 {
    u32::try_from(place).unwrap_or(u32::MAX / cadaddy_doc::CHUNK_STEP).saturating_mul(cadaddy_doc::CHUNK_STEP)
}

/// A model space chunk read: at its place in the draw order when it has one, else on top.
fn put_chunk(model: &mut EntityStore, order: Option<u32>, items: Vec<Entity>) {
    match order {
        Some(o) => {
            if let Err(items) = model.insert_chunk_at(o, items) {
                model.push_chunk(items);
            }
        }
        None => model.push_chunk(items),
    }
}

/// The drawing in a .cdy file, with notes about anything damaged that was left out. Errors only
/// when the file isn't a .cdy file this version can read.
pub fn read(bytes: &[u8]) -> Result<(Drawing, ReadReport), String> {
    read_with(bytes, false)
}

/// [`read`], with a print set's sheets left out of memory when `park` (the file's sheet index
/// says which chunks hold only one sheet's objects): those chunks are kept as stored, unread, in
/// the drawing's [`cadaddy_doc::sheetstore::SheetStore::parked`]. Anything else reads as [`read`].
pub fn read_with(bytes: &[u8], park: bool) -> Result<(Drawing, ReadReport), String> {
    let started = Instant::now();
    let meter = Meter::default();
    // Chunk by chunk on all cores (in order): each one checked and inflated, and a model space
    // chunk decoded into its objects and its bytes let go there and then. Inflating every chunk
    // first held the whole file inflated beside the objects built from it: opening a large model
    // peaked at twice the drawing's memory (Q6398).
    let mut parked: Vec<cadaddy_doc::sheetstore::ParkedSheet> = Vec::new();
    // With sheets parked: the place of each model space chunk read (among the file's ENTS
    // chunks), so it and the parked ones keep the file's draw order when loaded.
    let mut places: Option<std::vec::IntoIter<usize>> = None;
    let (prepared, indexed) = match container::plan(bytes)? {
        container::Plan::Indexed(mut entries) => {
            if park && let Some(f) = super::sheets::filing(bytes, &entries) {
                parked = f
                    .sheets
                    .iter()
                    .map(|(number, rect)| cadaddy_doc::sheetstore::ParkedSheet { number: number.clone(), rect: *rect, chunks: Vec::new() })
                    .collect();
                let mut place = 0usize;
                let mut kept = Vec::new();
                entries.retain(|e| {
                    if &e.tag != b"ENTS" {
                        return true;
                    }
                    let at = place;
                    place += 1;
                    let order = order_of(at);
                    let parked_here = f.by_place.get(&at).copied().and_then(|(k, objects, max)| {
                        let c = super::sheets::stored_at(bytes, e, objects, max, order)?;
                        parked.get_mut(k).map(|p| p.chunks.push(Arc::new(c)))
                    });
                    // A damaged chunk is read now, salvaging what it can.
                    if parked_here.is_none() {
                        kept.push(at);
                    }
                    parked_here.is_none()
                });
                places = Some(kept.into_iter());
            }
            let one = |e: &container::IndexEntry| {
                let r = Meter::time(&meter.inflate, || container::read_entry(bytes, e));
                meter.hold(raw_len(&r));
                prepare(r, &meter)
            };
            (crate::par_map(&entries, one), true)
        }
        container::Plan::Walked(list) => {
            list.iter().for_each(|r| meter.hold(raw_len(r)));
            (crate::par_map_owned(list, |r| prepare(r, &meter)), false)
        }
    };
    let parallel = started.elapsed();
    let mut rep = ReadReport::default();
    if !indexed {
        rep.notes.push("the file's index was damaged; its parts were found one by one".into());
    }
    let chunks = prepared.len();
    let mut d = Drawing::new_imperial();
    d.layouts.clear();
    let mut model = EntityStore::new();
    let mut have_tables = false;
    // The override store's parts, put together after the loop.
    let mut overrides: Vec<Vec<u8>> = Vec::new();
    for c in prepared {
        let c = match c {
            Prepared::Objects(objects) => {
                // One chunk of the store per chunk of the file, as it was saved (an incremental
                // save then finds them unchanged).
                let order = places.as_mut().and_then(Iterator::next).map(order_of);
                match objects {
                    Some((items, notes)) => {
                        rep.notes.extend(notes);
                        put_chunk(&mut model, order, items);
                    }
                    None => rep.notes.push("a model space part was damaged".into()),
                }
                continue;
            }
            Prepared::Chunk(c) => c,
        };
        // Its bytes are let go at the end of this pass.
        meter.release(raw_len(&c));
        let c = match c {
            Read::Ok(c) => c,
            Read::Damaged { tag, why, salvage } => {
                // Model space objects before the damage are kept (one bad spot cost every object in
                // its part: 2 of 14 survived, UI review 0.7.7c).
                let order = if &tag == b"ENTS" { places.as_mut().and_then(Iterator::next).map(order_of) } else { None };
                if &tag == b"ENTS"
                    && let Some(list) = tokens::salvage_list(&salvage)
                {
                    let mut items: Vec<Entity> = list.into_iter().filter_map(|item| take::<Entity>(item, "an object", &mut rep.notes)).collect();
                    // A mesh whose binary geometry was past the damage has none left: left out.
                    let before = items.len();
                    items.retain(|e| !matches!(&e.kind, cadaddy_doc::EntityKind::Mesh(m) if m.vertices.is_empty() && m.faces.is_empty()));
                    if items.len() < before {
                        rep.notes.push(format!("{} meshes whose geometry was in the damaged part were left out", before - items.len()));
                    }
                    rep.notes.push(format!(
                        "a model space part was damaged ({why}): {} objects before the damage were recovered, the ones after it left out",
                        items.len()
                    ));
                    if !items.is_empty() {
                        put_chunk(&mut model, order, items);
                    }
                    continue;
                }
                rep.notes.push(format!("a {} part was left out: {why}", tag_name(&tag)));
                continue;
            }
        };
        if !is_known(&c.tag) {
            // A part added by a newer CADaddy: skipped.
            continue;
        }
        if c.version > max_version(&c.tag) {
            return Err(format!(
                "made by a newer CADaddy: its {} data is version {} (this one reads version {})",
                String::from_utf8_lossy(&c.tag),
                c.version,
                max_version(&c.tag)
            ));
        }
        let what = String::from_utf8_lossy(&c.tag).into_owned();
        if &c.tag == b"THMB" {
            rep.thumbnail = Some(c.data);
            continue;
        }
        if &c.tag == b"MANI" {
            rep.manifest = serde_json::from_slice(&c.data).ok();
            continue;
        }
        if c.tag == super::sheets::TAG {
            // Used before the chunks were read (`read_with`).
            continue;
        }
        if &c.tag == b"OVRD" {
            overrides.push(c.data);
            continue;
        }
        if is_text(&c.tag) {
            set_text(&mut d, &c.tag, c.data, &mut rep.notes);
            continue;
        }
        if &c.tag == b"EMBD" {
            match embedded_from(&c.data) {
                Some(_) if d.embedded.len() >= MAX_EMBEDDED => rep.notes.push("too many embedded files; the rest were left out".into()),
                Some((name, bytes)) => {
                    d.embedded.insert(name, Arc::new(bytes.to_vec()));
                }
                None => rep.notes.push("an embedded file was damaged and left out".into()),
            }
            continue;
        }
        let Some(v) = tokens::decode(&c.data) else {
            rep.notes.push(format!("a {what} part couldn't be decoded and was left out"));
            continue;
        };
        match &c.tag {
            b"HEAD" => {
                if let Some(h) = header_from(v, &mut rep.notes) {
                    d.header = h;
                }
            }
            b"TABL" => {
                let Some(t) = take::<Tables>(v, "the tables", &mut rep.notes) else { continue };
                let n = &mut rep.notes;
                macro_rules! field {
                    ($f:ident, $name:expr) => {
                        if let Some(x) = take(t.$f, $name, n) {
                            d.$f = x;
                        }
                    };
                }
                field!(layers, "layers");
                field!(linetypes, "linetypes");
                field!(text_styles, "text styles");
                field!(dim_styles, "dimension styles");
                field!(mleader_styles, "multileader styles");
                field!(table_styles, "table styles");
                field!(mline_styles, "multiline styles");
                field!(views, "named views");
                field!(vports, "viewport configurations");
                field!(ucss, "UCSs");
                field!(layer_states, "layer states");
                field!(groups, "groups");
                field!(plot_style_tables, "plot style tables");
                field!(constraints, "constraints");
                field!(parametric, "parameters");
                field!(scales, "the scale list");
                if !t.layer_filters.is_null() {
                    field!(layer_filters, "layer filters");
                }
                if !t.materials.is_null() {
                    field!(materials, "materials");
                }
                if !t.sun.is_null() {
                    field!(sun, "the sun");
                }
                if !t.plot_stamp.is_null() {
                    field!(plot_stamp, "the plot stamp");
                }
                if let Some(mut p) = t.properties {
                    // What a file says is checked like any input: the same caps as setting it.
                    let custom = std::mem::take(&mut p.custom);
                    for (n, v) in custom.iter().take(cadaddy_doc::dwgprops::MAX_CUSTOM) {
                        p.set_custom(n, Some(v));
                    }
                    d.properties = p;
                }
                d.geo = t.geo.filter(|g| g.is_valid());
                d.shape_files = t.shape_files.into_iter().filter(|f| !f.trim().is_empty()).take(cadaddy_doc::MAX_SHAPE_FILES).collect();
                d.field_values = t.field_values.iter().map(|(h, v)| (cadaddy_doc::Handle(*h), v.clone())).collect();
                d.kept_handles = t.kept_handles.iter().take(10_000_000).map(|(k, h)| (k.clone(), *h)).collect();
                if let Some(spec) = t.building_spec.filter(|s| s.len() <= MAX_TEXT) {
                    d.building_spec = Some(spec).into();
                }
                if let Some(tours) = t.tours.filter(|s| s.len() <= MAX_TEXT) {
                    d.tours = Some(tours).into();
                }
                d.active_layout = t.active_layout;
                d.handseed = t.handseed;
                d.hidden_saved = t.hidden_saved;
                d.hidden_objects = t.hidden.into_iter().map(Handle).collect();
                have_tables = true;
            }
            b"BLKS" => {
                let Value::Array(list) = v else {
                    rep.notes.push("a block part was damaged".into());
                    continue;
                };
                for item in list {
                    let Some([name, b, objs]) = parts::<3>(item) else {
                        rep.notes.push("a block was damaged and left out".into());
                        continue;
                    };
                    let (Some(name), Some(mut b)) = (name.as_str().map(str::to_string), take::<Block>(b, "a block", &mut rep.notes)) else {
                        continue;
                    };
                    b.entities = store_from(objs, &mut rep.notes);
                    d.blocks.insert(name, Arc::new(b));
                }
            }

            b"LAYO" => {
                let Some([l, objs]) = parts::<2>(v) else {
                    rep.notes.push("a layout was damaged and left out".into());
                    continue;
                };
                if let Some(mut l) = take::<Layout>(l, "a layout", &mut rep.notes) {
                    l.entities = store_from(objs, &mut rep.notes);
                    d.layouts.push(l);
                }
            }
            b"FRGN" => {
                if let Some(f) = take::<ForeignV1>(v, "the kept file data", &mut rep.notes) {
                    d.foreign = Arc::new(foreign_from(f));
                }
            }
            _ => {}
        }
    }
    read_overrides(&mut d, overrides, &mut rep.notes);
    if !have_tables {
        rep.notes.push("the tables were missing; the standard ones are used".into());
    }
    d.model = model;
    if parked.iter().any(|p| !p.chunks.is_empty()) {
        d.sheet_store.parked = Arc::new(parked);
    }
    let held = d.model.len().saturating_add(d.sheet_store.parked_objects()) as u64;
    // How much of model space the damage cost, by the count the file's manifest kept at the save.
    let saved = rep.manifest.as_ref().and_then(|m| m.get("objects")).and_then(Value::as_u64);
    match saved {
        Some(n) if n > held => {
            let lost = n - held;
            rep.notes.push(if d.model.is_empty() {
                format!("all {n} model space objects could not be read")
            } else {
                format!("{lost} of {n} model space objects could not be read")
            });
        }
        None if !rep.notes.is_empty() => {
            rep.notes.push("how many model space objects could not be read is unknown (the file's manifest is damaged or missing)".into());
        }
        _ => {}
    }
    // Handles allocated from here on can't collide with the ones read.
    let blocks = d.blocks.values().flat_map(|b| b.entities.iter());
    let papers = d.layouts.iter().flat_map(|l| l.entities.iter());
    let top = d.model.iter().chain(blocks).chain(papers).map(|e| e.handle.0).max().unwrap_or(0);
    let top = top.max(d.sheet_store.parked_max_handle());
    d.handseed = d.handseed.max(top.saturating_add(1));
    rep.profile = OpenProfile {
        total: started.elapsed(),
        parallel,
        inflate: Meter::nanos(&meter.inflate),
        decode: Meter::nanos(&meter.decode),
        construct: Meter::nanos(&meter.construct),
        assemble: started.elapsed().saturating_sub(parallel),
        chunks,
        raw_bytes: meter.raw.load(Ordering::Relaxed),
        raw_peak: meter.peak.load(Ordering::Relaxed),
    };
    Ok((d, rep))
}
