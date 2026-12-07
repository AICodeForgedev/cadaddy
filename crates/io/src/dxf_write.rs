//! Drawing → DXF (AC1015 / R2000 structure, readable by every DXF consumer since 2000). Later
//! versions keep that structure and differ in `$ACADVER`, from 2004 in CLASS instance counts and
//! the newer DIMSTYLE groups, and from 2007 in UTF-8 text (the caller picks the text encoding) and
//! MULTILEADER entities (older files get LEADER + MTEXT).

use std::collections::HashMap;

use cadaddy_color::Color;
use cadaddy_doc::*;
use cadaddy_dxf::{Tag, Version};
use cadaddy_geom::{Bounds2, Vec2, Vec3};

use crate::dxf_ext::{self, DimVal, K};

/// Groups made between hand-overs to a streaming receiver ([`W::flush_some`]).
const FLUSH_GROUPS: usize = 1 << 16;

/// The receiver of a streamed write: the groups of whole records, in order; `false` when it
/// wants no more (writing the file failed).
pub(crate) type Records<'o> = &'o mut dyn FnMut(Vec<Tag>) -> bool;

struct W<'o> {
    t: Vec<Tag>,
    /// Streaming: records go here once nothing will patch them ([`W::flush`]), so the file is
    /// never held whole; `None` keeps every group in `t`.
    out: Option<Records<'o>>,
    /// The receiver wants no more: what is made is dropped and the big loops stop.
    stopped: bool,
    /// Handles whose records are noted as they are written (group members), and those written.
    watch: std::collections::HashSet<String>,
    seen: std::collections::HashSet<String>,
    next: u64,
    /// Where [`W::h`] started giving out handles, and the runs [`W::h_direct`] gave.
    start: u64,
    direct: Vec<(u64, u64)>,
    /// Upper-case plot style name → its `ACDBPLACEHOLDER` handle (group 390 of layers and objects).
    pstyles: HashMap<String, String>,
    /// Upper-case layer name → its LAYER table record handle (group 331 of viewports).
    layers: HashMap<String, String>,
    /// Persistent reactors of source geometry: the associative hatches and DIMASSOC objects
    /// that follow it (groups `{ACAD_REACTORS 330 …}`).
    reactors: HashMap<Handle, Vec<String>>,
    /// Upper-case material name → its MATERIAL object handle (group 347 of layers and objects).
    materials: HashMap<String, String>,
    /// Handles the drawing's file gave its table records and objects (`Drawing::kept_handles`),
    /// written again where they are free.
    kept: std::collections::BTreeMap<String, u64>,
    /// Handles taken (every object's, and kept ones already written).
    used: std::collections::HashSet<u64>,
    /// TEXT, attribute and dimension strings as they are, not with the file's `^ ` and `^I`
    /// escapes: the DWG bridge's DXF (its DXF reader takes carets and tabs as they are).
    plain_text: bool,
}

impl W<'_> {
    /// A single-line string (TEXT, ATTDEF/ATTRIB, DIMENSION) as this file writes it.
    fn line(&self, s: &str) -> String {
        if self.plain_text { s.to_string() } else { crate::dxf_read::mtext_dxf::encode_line(s) }
    }
}

impl W<'_> {
    /// A writer that keeps every group, handing out handles from `next`.
    fn new(next: u64) -> Self {
        W {
            t: Vec::new(),
            out: None,
            stopped: false,
            watch: std::collections::HashSet::new(),
            seen: std::collections::HashSet::new(),
            next,
            start: next,
            direct: Vec::new(),
            pstyles: HashMap::new(),
            layers: HashMap::new(),
            reactors: HashMap::new(),
            materials: HashMap::new(),
            kept: std::collections::BTreeMap::new(),
            used: std::collections::HashSet::new(),
            plain_text: false,
        }
    }
    /// Streaming: hand the records made so far to the receiver. Called between records, once
    /// nothing will patch them (from the BLOCKS section on).
    fn flush(&mut self) {
        let Some(out) = self.out.as_mut() else { return };
        if self.stopped {
            self.t.clear();
            return;
        }
        if !self.watch.is_empty() {
            for t in self.t.iter().filter(|t| t.code == 5) {
                let h = t.str();
                if self.watch.contains(&h) {
                    self.seen.insert(h);
                }
            }
        }
        if !self.t.is_empty() && !out(std::mem::take(&mut self.t)) {
            self.stopped = true;
        }
    }
    /// [`Self::flush`] once enough groups are made (between records).
    fn flush_some(&mut self) {
        if self.out.is_some() && self.t.len() >= FLUSH_GROUPS {
            self.flush();
        }
    }
    fn s(&mut self, c: i32, v: impl Into<cadaddy_dxf::SmolStr>) {
        self.t.push(Tag::s(c, v));
    }
    fn f(&mut self, c: i32, v: f64) {
        self.t.push(Tag::f(c, v));
    }
    fn i(&mut self, c: i32, v: i64) {
        self.t.push(Tag::i(c, v));
    }
    fn p(&mut self, c: i32, p: Vec3) {
        self.f(c, p.x);
        self.f(c + 10, p.y);
        self.f(c + 20, p.z);
    }
    fn p2(&mut self, c: i32, p: Vec2) {
        self.f(c, p.x);
        self.f(c + 10, p.y);
    }
    /// A new handle: one no object or kept handle has. [`Self::h_kept`] can't give it out again
    /// (a kept handle equal to one given here made two objects share it): every handle from
    /// [`W::start`] up to `next` is given out or was taken already ([`Self::given`]), so none is
    /// recorded (a large drawing's writer gives out millions).
    fn h(&mut self) -> String {
        while self.used.contains(&self.next) && self.next < u64::MAX {
            self.next += 1;
        }
        let n = self.next;
        self.next = n.saturating_add(1);
        format!("{n:X}")
    }
    /// The next handle as it is, for a generated entity: not one [`Self::h_kept`] counts as given.
    fn h_direct(&mut self) -> u64 {
        let n = self.next;
        self.next = n.saturating_add(1);
        match self.direct.last_mut() {
            Some((_, end)) if *end == n => *end = self.next,
            _ => self.direct.push((n, self.next)),
        }
        n
    }
    /// Whether [`Self::h`] gave out `k` or passed it as taken.
    fn given(&self, k: u64) -> bool {
        (self.start..self.next).contains(&k) && !self.direct.iter().any(|(a, b)| (*a..*b).contains(&k))
    }
    /// The handle the file gave the table record or object `key` (`LAYER/WALLS`, `DICT/ACAD_GROUP`…)
    /// when it is free, else a new one.
    fn h_kept(&mut self, key: &str) -> String {
        match self.kept.get(key).copied() {
            Some(k) if k > 0 && k < self.next && !self.given(k) && self.used.insert(k) => format!("{k:X}"),
            _ => self.h(),
        }
    }
    /// A `102 {NAME` … `102 }` group of handles.
    fn group(&mut self, name: &str, code: i32, handles: &[&str]) {
        self.s(102, format!("{{{name}"));
        for h in handles {
            self.s(code, *h);
        }
        self.s(102, "}");
    }
    /// A dimension variable as a group (DIMSTYLE records) or as an xdata value (DSTYLE).
    fn dimval(&mut self, code: i32, v: DimVal, xdata: bool) {
        match v {
            DimVal::Real(x) => self.f(if xdata { 1040 } else { code }, x),
            DimVal::Int(i) => self.i(if xdata { 1070 } else { code }, i),
            DimVal::Str(t) => {
                if xdata || !t.is_empty() {
                    self.s(if xdata { 1000 } else { code }, t);
                }
            }
            DimVal::Handle(h) => {
                if xdata {
                    self.s(1005, h);
                } else if h != "0" {
                    self.s(code, h);
                }
            }
        }
    }
    fn xdata(&mut self, tags: Vec<Tag>) {
        self.t.extend(tags);
    }
}

/// The objects an XCLIP boundary is written as: the reference's extension dictionary, its
/// `ACAD_FILTER` dictionary and the `SPATIAL` filter; for an inverted clip also the filter's
/// extension dictionary and its `ACAD_XREC_ROUNDTRIP` record.
struct XclipObj {
    xdict: String,
    filters: String,
    filter: String,
    inverted: Option<(String, String)>,
}

/// The `SPATIAL_FILTER` of each clipped block reference, with its two dictionaries. The boundary
/// is written in block coordinates with an identity inverse block transform, which every reader
/// takes the same way.
fn write_xclips(w: &mut W, plan: &HashMap<Handle, XclipObj>, every: &[&Entity]) {
    let mut refs: Vec<(&Entity, &XclipObj)> = every.iter().filter_map(|e| plan.get(&e.handle).map(|x| (*e, x))).collect();
    refs.sort_by_key(|(e, _)| e.handle);
    for (e, x) in refs {
        w.flush_some();
        let EntityKind::Insert(ins) = &e.kind else { continue };
        let Some(clip) = &ins.clip else { continue };
        let eh = e.handle.hex();
        w.s(0, "DICTIONARY");
        w.s(5, x.xdict.clone());
        w.group("ACAD_REACTORS", 330, &[&eh]);
        w.s(330, eh.clone());
        w.s(100, "AcDbDictionary");
        w.i(280, 1);
        w.i(281, 1);
        w.s(3, "ACAD_FILTER");
        w.s(360, x.filters.clone());
        w.s(0, "DICTIONARY");
        w.s(5, x.filters.clone());
        w.group("ACAD_REACTORS", 330, &[&x.xdict]);
        w.s(330, x.xdict.clone());
        w.s(100, "AcDbDictionary");
        w.i(280, 1);
        w.i(281, 1);
        w.s(3, "SPATIAL");
        w.s(360, x.filter.clone());
        w.s(0, "SPATIAL_FILTER");
        w.s(5, x.filter.clone());
        w.group("ACAD_REACTORS", 330, &[&x.filters]);
        if let Some((fx, _)) = &x.inverted {
            w.group("ACAD_XDICTIONARY", 360, &[fx]);
        }
        w.s(330, x.filters.clone());
        w.s(100, "AcDbFilter");
        w.s(100, "AcDbSpatialFilter");
        let pts: Vec<Vec2> = clip.boundary.iter().copied().filter(|p| p.is_finite()).collect();
        w.i(70, pts.len() as i64);
        for p in &pts {
            w.f(10, p.x);
            w.f(20, p.y);
        }
        w.f(210, 0.0);
        w.f(220, 0.0);
        w.f(230, 1.0);
        w.f(11, 0.0);
        w.f(21, 0.0);
        w.f(31, 0.0);
        w.i(71, i64::from(clip.enabled));
        // Clipping planes (XCLIP Clipdepth): front (72 on, 40 distance), back (73 on, 41).
        let front = clip.front.filter(|v| v.is_finite());
        let back = clip.back.filter(|v| v.is_finite());
        w.i(72, i64::from(front.is_some()));
        if let Some(f) = front {
            w.f(40, f);
        }
        w.i(73, i64::from(back.is_some()));
        if let Some(b) = back {
            w.f(41, b);
        }
        // The inverse block transform, then the clip transform: identities (4×3, column major).
        for _ in 0..2 {
            for v in [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
                w.f(40, v);
            }
        }
        // An inverted clip: flagged in a round-trip record of the filter, as AutoCAD keeps it.
        if let Some((fx, rec)) = &x.inverted {
            w.s(0, "DICTIONARY");
            w.s(5, fx.clone());
            w.group("ACAD_REACTORS", 330, &[&x.filter]);
            w.s(330, x.filter.clone());
            w.s(100, "AcDbDictionary");
            w.i(280, 1);
            w.i(281, 1);
            w.s(3, "ACAD_XREC_ROUNDTRIP");
            w.s(360, rec.clone());
            w.s(0, "XRECORD");
            w.s(5, rec.clone());
            w.group("ACAD_REACTORS", 330, &[fx]);
            w.s(330, fx.clone());
            w.s(100, "AcDbXrecord");
            w.i(280, 1);
            w.s(102, "ACAD_INVERTEDCLIP_ROUNDTRIP");
            w.i(290, 1);
        }
    }
}

/// The `DIMASSOC` object of an associative dimension (stored in the dimension's extension
/// dictionary under `ACAD_DIMASSOC`).
struct AssocObj {
    xdict: String,
    handle: String,
    /// Associativity flag (bit per point reference).
    flags: i64,
    refs: Vec<OsnapRef>,
}

/// An `AcDbOsnapPointRef` of a DIMASSOC object.
struct OsnapRef {
    osnap: i64,
    main: Handle,
    /// The 1-based segment of a polyline the point is an end of (group 91, with subentity type
    /// 73 = 2, edge); 0 for an object made of one curve.
    segment: i64,
    param: f64,
    point: Vec3,
    other: Option<Handle>,
}

/// Handles and names the entity writer needs from the rest of the file.
#[derive(Default)]
struct Ctx {
    /// A VIEWPORT's frozen layers in group 341, as an R2000 DXF has them; otherwise 331 (DXF 2004
    /// and later, and the DWG bridge, which reads only 331).
    frozen_341: bool,
    /// MTEXT columns as the legacy groups 75..79 even from R2018 (the groups AutoLISP lists).
    legacy_columns: bool,
    /// Write texts' fields as FIELD objects (a whole drawing; entity records alone keep the codes).
    write_fields: bool,
    /// The FIELD objects of the texts written so far, for the OBJECTS section.
    field_plans: std::cell::RefCell<Vec<crate::dxf_field::Plan>>,
    /// Multiline styles: MLINESTYLE handles and their dictionary.
    mlines: crate::dxf_mline::Plan,
    /// First viewport of each layout that has no paper-space viewport (id 1) → the layout's index;
    /// [`paper_view`] writes that layout's paper-space viewport ahead of it.
    paper_views: HashMap<Handle, usize>,
    /// Dimension → anonymous `*D` block name.
    dim_blocks: HashMap<Handle, String>,
    /// Upper-case text style name → STYLE record handle.
    styles: HashMap<String, String>,
    /// Upper-case arrow name (as stored in styles/overrides) → BLOCK_RECORD handle.
    arrows: HashMap<String, String>,
    /// Upper-case linetype name → LTYPE record handle (DIMLTYPE, DIMLTEX1, DIMLTEX2).
    ltypes: HashMap<String, String>,
    /// Associative dimension → its DIMASSOC object.
    assoc: HashMap<Handle, AssocObj>,
    /// XCLIP boundaries: the extension dictionary, filter dictionary and SPATIAL_FILTER of each
    /// clipped block reference.
    xclips: HashMap<Handle, XclipObj>,
    /// Table → (anonymous `*T` block name, BLOCK_RECORD handle).
    tables: HashMap<Handle, (String, String)>,
    /// Table → the FIELD objects of its formula cells.
    fields: HashMap<Handle, Vec<crate::dxf_table::CellField>>,
    /// Table style name → TABLESTYLE handle (the first is the fallback).
    table_styles: Vec<(String, String)>,
    /// Multileader style name → MLEADERSTYLE handle (the first is the fallback).
    mleader_styles: Vec<(String, String)>,
    /// Upper-case block name → BLOCK_RECORD handle (multileader block content).
    block_records: HashMap<String, String>,
    /// Raster images' IMAGEDEF, IMAGEDEF_REACTOR and dictionary handles.
    images: crate::dxf_image::Plan,
    /// PDF underlays' PDFDEFINITION and dictionary handles.
    underlays: crate::dxf_underlay::Plan,
    /// The version the file ends up in (the DWG version for a DWG save): it decides which
    /// entity types exist (MULTILEADER from 2007).
    target: Version,
    /// The tags become a DWG: a pre-2007 DWG has no fields for the newer style variables (DIMFXL
    /// and the like), so they go in the style's xdata, even at their default (read back as 0).
    dwg: bool,
    /// The tags go to the DWG bridge (acadrust), which writes a spline with fit points in the
    /// fit-point form before R2013, closed or not.
    bridge: bool,
}

impl Ctx {
    /// Whether multileaders are written as MULTILEADER (AutoCAD 2007 / AC1021 and later);
    /// older files get LEADER + MTEXT/INSERT.
    fn native_mleader(&self) -> bool {
        self.target >= Version::R2007
    }
    fn style(&self, name: &str) -> Option<String> {
        self.styles.get(&name.to_ascii_uppercase()).cloned()
    }
    fn arrow(&self, name: &str) -> Option<String> {
        self.arrows.get(&name.trim().to_ascii_uppercase()).cloned()
    }
    fn table_style(&self, name: &str) -> String {
        Self::named(&self.table_styles, name)
    }
    fn mleader_style(&self, name: &str) -> String {
        Self::named(&self.mleader_styles, name)
    }
    /// The handle of the style `name` in `styles`, or of the first one.
    fn named(styles: &[(String, String)], name: &str) -> String {
        styles.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).or_else(|| styles.first()).map(|(_, h)| h.clone()).unwrap_or_else(|| "0".into())
    }
    /// A dimension variable encoded with this file's handles; integers outside the 16-bit
    /// range of their groups are dropped.
    fn encode(&self, kind: K, v: &serde_json::Value) -> Option<DimVal> {
        let ltype = |n: &str| self.ltypes.get(&n.trim().to_ascii_uppercase()).cloned();
        dxf_ext::encode(kind, v, &|n| self.style(n), &|n| self.arrow(n), &ltype)
            .filter(|x| !matches!(x, DimVal::Int(i) if i16::try_from(*i).is_err()))
    }
}

/// The persistent reactors of boundary objects: each source object of an associative hatch in
/// the same space or block → the hatches it bounds (AutoCAD links the two both ways; without the
/// reactor the hatch no longer follows its boundary there).
fn hatch_reactors(d: &Drawing) -> HashMap<Handle, Vec<String>> {
    let mut out: HashMap<Handle, Vec<String>> = HashMap::new();
    let stores = std::iter::once(&d.model).chain(d.layouts.iter().map(|l| &l.entities)).chain(d.blocks.values().map(|b| &b.entities));
    for st in stores {
        for e in st.iter() {
            let EntityKind::Hatch(h) = &e.kind else { continue };
            if !h.associative {
                continue;
            }
            for s in h.loops.iter().flat_map(|l| &l.sources) {
                if *s != e.handle && st.contains(*s) {
                    let r = out.entry(*s).or_default();
                    let own = e.handle.hex();
                    if !r.contains(&own) {
                        r.push(own);
                    }
                }
            }
        }
    }
    out
}

/// `AcadAnnotative` xdata marking an annotative style.
fn annotative_xdata(w: &mut W) {
    w.s(1001, "AcadAnnotative");
    w.s(1000, "AnnotativeData");
    w.s(1002, "{");
    w.i(1070, 1);
    w.i(1070, 1);
    w.s(1002, "}");
}

/// Override (`ACAD` DSTYLE) and associativity (`CADADDY` ASSOC) xdata of a dimension.
fn dim_xdata(w: &mut W, dm: &Dimension, cx: &Ctx) {
    let mut ov = W::new(0);
    let mut sah = false;
    for (k, v) in &dm.overrides {
        let Some(field) = DimStyle::field_name(k) else { continue };
        let Some((code, kind)) = dxf_ext::dim_code(field).filter(|(c, _)| !dxf_ext::XDATA_ONLY.contains(c)) else { continue };
        let Some(val) = dxf_ext::canonical(field, v) else { continue };
        let Some(enc) = cx.encode(kind, &val) else { continue };
        sah |= matches!(code, 343 | 344);
        ov.i(1070, i64::from(code));
        ov.dimval(code, enc, true);
    }
    if sah {
        ov.i(1070, i64::from(dxf_ext::DIMSAH));
        ov.i(1070, 1);
    }
    if !ov.t.is_empty() {
        w.s(1001, "ACAD");
        w.s(1000, "DSTYLE");
        w.s(1002, "{");
        w.xdata(ov.t);
        w.s(1002, "}");
    }
    let mut ours = Vec::new();
    if matches!(dm.kind, DimKind::ArcLength) {
        ours.extend(dxf_ext::arclen_xdata(dm.p15));
    }
    if !dm.assoc.is_empty() {
        ours.extend(dxf_ext::assoc_xdata(&dm.assoc));
    }
    ours.extend(dxf_ext::marks_xdata(&dm.marks));
    if !ours.is_empty() {
        w.s(1001, dxf_ext::APP);
        w.xdata(ours);
    }
}

/// Group 52 of a linear or aligned dimension with oblique extension lines: their angle less the
/// dimension line's (`base`), in degrees.
fn oblique_52(w: &mut W, dm: &Dimension, base: f64) {
    if let Some(a) = dm.marks.oblique.filter(|a| a.is_finite()) {
        w.f(52, cadaddy_geom::norm_angle(a - base).to_degrees());
    }
}

/// Header variables we write, with their group codes (DXF Reference, HEADER section).
/// `P2`/`P3` = 2D/3D point.
const HEADER_VARS: &[(&str, i32)] = &[
    ("INSBASE", -3),
    ("LIMMIN", -2),
    ("LIMMAX", -2),
    ("SNAPUNIT", -2),
    ("GRIDUNIT", -2),
    ("ORTHOMODE", 70),
    ("FILLMODE", 70),
    ("MIRRTEXT", 70),
    ("LTSCALE", 40),
    ("ATTMODE", 70),
    ("TEXTSIZE", 40),
    ("TRACEWID", 40),
    ("CMLSTYLE", 2),
    ("CMLJUST", 70),
    ("CMLSCALE", 40),
    ("TEXTSTYLE", 7),
    ("CTABLESTYLE", 7),
    ("CLAYER", 8),
    ("CELTYPE", 6),
    ("CECOLOR", 62),
    ("CELTSCALE", 40),
    ("DIMSCALE", 40),
    ("DIMSTYLE", 2),
    ("LUNITS", 70),
    ("LUPREC", 70),
    ("AUNITS", 70),
    ("AUPREC", 70),
    ("ELEVATION", 40),
    ("THICKNESS", 40),
    ("FILLETRAD", 40),
    ("CHAMFERA", 40),
    ("CHAMFERB", 40),
    ("ANGBASE", 50),
    ("ANGDIR", 70),
    ("PDMODE", 70),
    ("PDSIZE", 40),
    ("STEPSIZE", 40),
    ("STEPSPERSEC", 40),
    ("PLINEWID", 40),
    ("CELWEIGHT", 370),
    ("LWDISPLAY", 290),
    ("PSTYLEMODE", 290),
    ("INSUNITS", 70),
    ("MEASUREMENT", 70),
    ("PSLTSCALE", 70),
    ("UCSNAME", 2),
    ("UCSORG", -3),
    ("UCSXDIR", -3),
    ("UCSYDIR", -3),
    ("FIELDEVAL", 70),
    ("TDCREATE", 40),
    ("TDUPDATE", 40),
    ("HYPERLINKBASE", 1),
    ("FINGERPRINTGUID", 2),
    ("VERSIONGUID", 2),
];

fn header_vars(w: &mut W, d: &Drawing) {
    for (name, code) in HEADER_VARS {
        let Some(v) = d.header.get(name) else { continue };
        match (*code, v) {
            (-2 | -3, HVal::Point(p)) => {
                let p = match *name {
                    "SNAPUNIT" => d.header.snap_unit().to3(0.0),
                    "GRIDUNIT" => d.header.grid_unit().to3(0.0),
                    _ => *p,
                };
                w.s(9, format!("${name}"));
                w.f(10, p.x);
                w.f(20, p.y);
                if *code == -3 {
                    w.f(30, p.z);
                }
            }
            (-2 | -3, _) => {}
            (c @ (40 | 50), v) => {
                if let Some(f) = v.as_f64() {
                    // ANGBASE is held in radians; `$ANGBASE` is in degrees.
                    let f = if *name == "ANGBASE" { f.to_degrees() } else { f };
                    w.s(9, format!("${name}"));
                    w.f(c, f);
                }
            }
            (c @ (62 | 70 | 290 | 370), v) => {
                if let Some(i) = v.as_i64() {
                    w.s(9, format!("${name}"));
                    w.i(c, i);
                }
            }
            (c, v) => {
                if let Some(t) = v.as_str() {
                    w.s(9, format!("${name}"));
                    w.s(c, t);
                }
            }
        }
    }
    dim_header_vars(w, d);
}

/// The DIM* variables the header carries (the current dimension style's settings, with any
/// overrides new dimensions take on), with their DXF group codes. DIMSTYLE and DIMSCALE are in
/// [`HEADER_VARS`].
fn dim_header_vars(w: &mut W, d: &Drawing) {
    // A variable the header doesn't hold is the current style's value: written all the same, as
    // AutoCAD does, so a reader that fills in its own defaults (the DWG converter) doesn't
    // override the style (an architectural style reopening with decimal units).
    let style = d.dim_style(&d.header.str("DIMSTYLE", "Standard")).and_then(|s| serde_json::to_value(s).ok());
    let from_style = |field: &str| -> Option<HVal> {
        let value = style.as_ref()?.get(field)?;
        // A colour is an object in the style, an ACI number in the header (DIMCLRD, DIMCLRE, DIMCLRT).
        if dxf_ext::DIM_CODES.iter().any(|(f, _, k)| *f == field && *k == K::Color) {
            let none = |_: &str| None;
            return match dxf_ext::encode(K::Color, value, &none, &none, &none)? {
                DimVal::Int(i) => Some(HVal::Int(i)),
                _ => None,
            };
        }
        match value {
            serde_json::Value::Bool(b) => Some(HVal::Int(i64::from(*b))),
            serde_json::Value::Number(n) if n.is_i64() || n.is_u64() => n.as_i64().map(HVal::Int),
            serde_json::Value::Number(n) => n.as_f64().map(HVal::Real),
            serde_json::Value::String(t) => Some(HVal::Str(t.clone())),
            _ => None,
        }
    };
    for (name, field) in cadaddy_doc::DIMVARS {
        if HEADER_VARS.iter().any(|(n, _)| n == name) {
            continue;
        }
        let owned = d.header.get(name).cloned().or_else(|| from_style(field));
        let Some(v) = owned.as_ref() else { continue };
        match (*name, v) {
            // The decimal separator is a character code in the header.
            ("DIMDSEP", HVal::Str(c)) => {
                if let Some(ch) = c.chars().next() {
                    w.s(9, format!("${name}"));
                    w.i(70, i64::from(u32::from(ch)));
                }
            }
            // The jog angle is in radians in the header, degrees in the variable.
            ("DIMJOGANG", v) => {
                if let Some(f) = v.as_f64().filter(|f| f.is_finite()) {
                    w.s(9, format!("${name}"));
                    w.f(40, f.to_radians());
                }
            }
            (_, HVal::Str(t)) => {
                let code = match *name {
                    "DIMTXSTY" => 7,
                    "DIMLTYPE" | "DIMLTEX1" | "DIMLTEX2" => 6,
                    _ => 1,
                };
                w.s(9, format!("${name}"));
                w.s(code, t);
            }
            (_, HVal::Int(i)) => {
                let code = match *name {
                    "DIMTFILLCLR" => 62,
                    "DIMASSOC" => 280,
                    "DIMFXLON" | "DIMTXTDIRECTION" => 290,
                    _ => 70,
                };
                w.s(9, format!("${name}"));
                w.i(code, *i);
            }
            (_, HVal::Real(f)) if f.is_finite() => {
                w.s(9, format!("${name}"));
                w.f(40, *f);
            }
            _ => {}
        }
    }
}

/// An entity's group 440 (DXF Reference): ByBlock is `0x01000000`, a fixed transparency its alpha
/// with the "by alpha" flag `0x02000000` (the alpha mapping layers use). ByLayer writes nothing.
fn transparency_440(t: Transparency) -> Option<i64> {
    match t {
        Transparency::ByLayer => None,
        Transparency::ByBlock => Some(0x0100_0000),
        Transparency::Percent(p) => Some(i64::from(0x0200_0000 | ((100 - u32::from(p.min(90))) * 255 / 100))),
    }
}

fn common(w: &mut W, e: &Entity, owner: &str, paper: bool, subclass: &str) {
    common_x(w, e, owner, paper, subclass, None, None);
}

/// Common entity groups; `reactor` adds a reactor (a DIMASSOC) and `xdict` the entity's extension
/// dictionary (a DIMASSOC's, an XCLIP's).
fn common_x(w: &mut W, e: &Entity, owner: &str, paper: bool, subclass: &str, reactor: Option<&str>, xdict: Option<&str>) {
    w.s(5, e.handle.hex());
    let mut reactors: Vec<String> = reactor.map(str::to_string).into_iter().collect();
    reactors.extend(w.reactors.get(&e.handle).into_iter().flatten().cloned());
    if !reactors.is_empty() {
        let rs: Vec<&str> = reactors.iter().map(String::as_str).collect();
        w.group("ACAD_REACTORS", 330, &rs);
    }
    if let Some(x) = xdict {
        w.group("ACAD_XDICTIONARY", 360, &[x]);
    }
    w.s(330, owner);
    w.s(100, "AcDbEntity");
    if paper {
        w.i(67, 1);
    }
    layer_and_props(w, &e.common, None);
    if (e.common.ltscale - 1.0).abs() > 1e-12 {
        w.f(48, e.common.ltscale);
    }
    if !e.common.visible {
        w.i(60, 1);
    }
    if let Some(v) = transparency_440(e.common.transparency) {
        w.i(440, v);
    }
    // ByBlock is the plot style name type 1 (ByLayer, 0, is the default and left out).
    if e.common.plot_style.trim().eq_ignore_ascii_case("byblock") {
        w.i(380, 1);
    }
    // A material other than ByLayer: its MATERIAL object.
    if let Some(h) = e.common.material.as_deref().and_then(|m| w.materials.get(&m.trim().to_ascii_uppercase())).cloned() {
        w.s(347, h);
    }
    // A named plot style (not ByLayer/ByBlock): its placeholder object.
    if let Some(h) = w.pstyles.get(&e.common.plot_style.trim().to_ascii_uppercase()).cloned() {
        w.s(390, h);
    }
    if !subclass.is_empty() {
        w.s(100, subclass);
    }
}

/// Layer, linetype, colour and lineweight groups (8, 6, 62/420, 370). ByLayer is left out, unless
/// it replaces something else in `base` (an attribute's definition).
fn layer_and_props(w: &mut W, c: &Common, base: Option<&Common>) {
    let write = |by_layer: bool, base_by_layer: fn(&Common) -> bool| !by_layer || base.is_some_and(|b| !base_by_layer(b));
    w.s(8, c.layer.as_str());
    if write(c.linetype.eq_ignore_ascii_case("bylayer"), |b| b.linetype.eq_ignore_ascii_case("bylayer")) {
        w.s(6, c.linetype.as_str());
    }
    match c.color {
        Color::ByLayer if write(true, |b| b.color == Color::ByLayer) => w.i(62, 256),
        Color::ByLayer => {}
        Color::True(rgb) => {
            w.i(62, i64::from(cadaddy_color::nearest_aci(rgb)));
            w.i(420, i64::from(rgb.to_u32()));
        }
        c => w.i(62, i64::from(c.to_aci())),
    }
    if write(c.lineweight == Lineweight::ByLayer, |b| b.lineweight == Lineweight::ByLayer) {
        w.i(370, i64::from(c.lineweight.to_dxf()));
    }
}

/// The properties attribute `a` of block reference `e` (of `ins`) is drawn with: its own, else its
/// definition's; an attribute defined on layer 0 is on the reference's layer. Also the
/// definition's properties.
fn attrib_common(d: &Drawing, e: &Entity, ins: &Insert, a: &Attrib) -> (Common, Common) {
    let def = d
        .block(&ins.block)
        .and_then(|b| b.entities.iter().find(|be| matches!(&be.kind, EntityKind::AttDef(ad) if ad.tag.eq_ignore_ascii_case(&a.tag))));
    let base = def.map(|de| de.common.clone()).unwrap_or_default();
    let mut c = a.props.over(&base);
    // A definition on layer 0 puts the attribute on the reference's layer; an attribute the
    // file put on layer 0 itself stays there.
    if a.props.layer.is_none() && c.layer == "0" {
        c.layer.clone_from(&e.common.layer);
    }
    (c, base)
}

/// A multiline attribute's groups after its own (DXF 2007 and later): attribute type 2 (ATTRIB)
/// or 4 (ATTDEF), its alignment point, then its text as embedded MTEXT (`101 Embedded Object`).
/// Only what differs from unrotated text goes in the embedded object, as AutoCAD writes it.
fn multiline_tags(w: &mut W, a: &Attrib, attdef: bool) {
    let Some(m) = a.multiline_text() else { return };
    w.i(71, if attdef { 4 } else { 2 });
    w.i(72, if attdef { 0 } else { 1 });
    w.p(11, a.text.align_pt.unwrap_or(a.text.insert));
    w.s(101, "Embedded Object");
    w.p(10, m.insert);
    w.f(40, m.height);
    w.f(41, m.width);
    w.f(46, 0.0);
    w.i(71, i64::from(m.attach));
    w.i(72, 5);
    let chunks = crate::dxf_read::mtext_dxf::chunks(&crate::dxf_read::mtext_dxf::encode_contents(&m.contents));
    let n = chunks.len();
    for (i, c) in chunks.iter().enumerate() {
        w.s(if i + 1 == n { 1 } else { 3 }, c.clone());
    }
    if n == 0 {
        w.s(1, "");
    }
    w.s(7, &m.style);
    if m.rotation != 0.0 {
        w.p(11, Vec3::new(m.rotation.cos(), m.rotation.sin(), 0.0));
    }
    w.i(73, if m.line_spacing_exact { 2 } else { 1 });
    w.f(44, m.line_spacing);
}

/// ATTRIB/ATTDEF flags (group 70): 1 invisible, 2 constant, 4 verify, 8 preset.
fn attrib_flags(a: &Attrib) -> i64 {
    i64::from(a.invisible) | if a.constant { 2 } else { 0 } | if a.modes.verify { 4 } else { 0 } | if a.modes.preset { 8 } else { 0 }
}

/// A TEXT's groups, or an attribute's (`attrib`, in a file of version `target`) with its
/// subclass: the subclass version (`280 0`, 2010 and later), prompt, tag, flags and alignment,
/// then Lock position (`280`, 2007 and later; readers take the 280 after the tag as it).
/// The field values of text `slot` of `e` (its attributes are slots 0, 1, …).
fn slot_values(d: &Drawing, e: &Entity, slot: usize) -> Vec<String> {
    let all = d.field_values.get(&e.handle);
    let texts = cadaddy_doc::field::texts(&e.kind);
    let start: usize = texts.iter().take(slot).map(|t| cadaddy_doc::field::codes(t).len()).sum();
    let n = texts.get(slot).map_or(0, |t| cadaddy_doc::field::codes(t).len());
    (start..start + n).map(|i| all.and_then(|v| v.get(i)).cloned().unwrap_or_else(|| cadaddy_doc::field::NO_VALUE.into())).collect()
}

/// The FIELD objects of `text` (text `slot` of `e`, written with handle `owner`), noted for the
/// OBJECTS section: the text as it shows, and its extension dictionary's handle.
fn plan_fields(w: &mut W, d: &Drawing, cx: &Ctx, owner: &str, e: &Entity, slot: usize, text: &str) -> Option<(String, String)> {
    if !cx.write_fields || !cadaddy_doc::field::has_fields(text) {
        return None;
    }
    let values = slot_values(d, e, slot);
    let (plan, shown) = crate::dxf_field::plan(text, &values, owner.to_string(), || w.h())?;
    let x = plan.xdict.clone();
    cx.field_plans.borrow_mut().push(plan);
    Some((shown, x))
}

/// One text's field objects (DXF Reference, FIELD), laid out as AutoCAD writes them.
fn write_fields(w: &mut W, p: &crate::dxf_field::Plan) {
    let dict = |w: &mut W, h: &str, owner: &str, key: &str, entry: &str| {
        w.s(0, "DICTIONARY");
        w.s(5, h);
        w.group("ACAD_REACTORS", 330, &[owner]);
        w.s(330, owner);
        w.s(100, "AcDbDictionary");
        w.i(280, 1);
        w.i(281, 1);
        w.s(3, key);
        w.s(360, entry);
    };
    dict(w, &p.xdict, &p.owner, "ACAD_FIELD", &p.dict);
    dict(w, &p.dict, &p.xdict, "TEXT", &p.root);
    let code = |w: &mut W, c: &str| {
        for (i, part) in crate::dxf_field::chunks(c).into_iter().enumerate() {
            w.s(if i == 0 { 2 } else { 3 }, part);
        }
    };
    let value = |w: &mut W, flags: i64, data: Option<(&str, &str)>, shown: &str| {
        w.s(7, "ACFD_FIELD_VALUE");
        w.i(93, flags);
        match data {
            Some((v, fmt)) => {
                w.i(90, 4);
                w.s(1, v);
                w.i(94, 0);
                w.s(300, fmt);
                w.s(302, v);
            }
            None => {
                w.i(90, 0);
                w.i(94, 0);
                w.s(300, "");
                w.s(302, "");
            }
        }
        w.s(304, "ACVALUE_END");
        for (i, part) in crate::dxf_field::chunks(shown).into_iter().enumerate() {
            w.s(if i == 0 { 301 } else { 9 }, part);
        }
        w.i(98, i64::try_from(shown.len()).unwrap_or(0));
    };
    // The text, with each field as %<\_FldIdx i>%.
    w.s(0, "FIELD");
    w.s(5, &p.root);
    w.s(330, &p.dict);
    w.s(100, "AcDbField");
    w.s(1, "_text");
    code(w, &p.template);
    w.i(90, i64::try_from(p.children.len()).unwrap_or(0));
    for c in &p.children {
        w.s(360, &c.handle);
    }
    w.i(97, 0);
    w.i(91, 63);
    w.i(92, 0);
    w.i(94, 9);
    w.i(95, 2);
    w.i(96, 0);
    w.s(300, "");
    w.i(93, 0);
    value(w, 3, None, "");
    for c in &p.children {
        w.s(0, "FIELD");
        w.s(5, &c.handle);
        w.s(330, &p.root);
        w.s(100, "AcDbField");
        w.s(1, &c.evaluator);
        code(w, &c.code);
        w.i(90, 0);
        w.i(97, i64::try_from(c.objects.len()).unwrap_or(0));
        for o in &c.objects {
            w.s(331, o.hex());
        }
        w.i(91, 63);
        w.i(92, 0);
        w.i(94, 59);
        w.i(95, 2);
        w.i(96, 0);
        w.s(300, "");
        w.i(93, 0);
        value(w, 4, Some((&c.value, &c.format)), &c.value);
    }
}

/// A mesh (DXF Reference, MESH and POLYLINE): a MESH entity from AutoCAD 2010 (its base level,
/// no creases), else a polyface mesh; an M×N polygon mesh stays one.
/// A mesh; `ours` is CADaddy xdata to attach (a solid's definition).
fn mesh(w: &mut W, e: &Entity, m: &Mesh, owner: &str, paper: bool, target: Version, ours: &[String]) {
    let ours = |w: &mut W| {
        if !ours.is_empty() {
            w.s(1001, dxf_ext::APP);
            for x in ours {
                w.s(1000, x);
            }
        }
    };
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    match m.kind {
        MeshKind::Subd if target >= Version::R2010 => {
            w.s(0, "MESH");
            common(w, e, owner, paper, "AcDbSubDMesh");
            w.i(71, 2);
            w.i(72, 0);
            w.i(91, 0);
            w.i(92, count(m.vertices.len()));
            for v in &m.vertices {
                w.p(10, *v);
            }
            let faces: Vec<&MeshFace> = m.faces.iter().filter(|f| f.v.len() >= 3 && f.v.iter().all(|i| (*i as usize) < m.vertices.len())).collect();
            w.i(93, count(faces.iter().map(|f| f.v.len() + 1).sum()));
            for f in faces {
                w.i(90, count(f.v.len()));
                for i in &f.v {
                    w.i(90, i64::from(*i));
                }
            }
            w.i(94, 0);
            w.i(95, 0);
            w.i(90, 0);
            ours(w);
        }
        MeshKind::Polygon { m: rows, n: cols, closed_m, closed_n }
            if (rows as usize).checked_mul(cols as usize) == Some(m.vertices.len()) && rows >= 2 && cols >= 2 =>
        {
            w.s(0, "POLYLINE");
            common(w, e, owner, paper, "AcDbPolygonMesh");
            w.i(66, 1);
            w.p(10, Vec3::ZERO);
            w.i(70, 16 | i64::from(closed_m) | if closed_n { 32 } else { 0 });
            w.i(71, i64::from(rows));
            w.i(72, i64::from(cols));
            for v in &m.vertices {
                let vh = w.h();
                w.s(0, "VERTEX");
                w.s(5, vh);
                w.s(330, e.handle.hex());
                w.s(100, "AcDbEntity");
                w.s(8, e.common.layer.as_str());
                w.s(100, "AcDbVertex");
                w.s(100, "AcDbPolygonMeshVertex");
                w.p(10, *v);
                w.i(70, 64);
            }
            seqend(w, e);
        }
        _ => {
            // Polyface: faces of three or four vertices; a larger face is fanned, the fan's
            // inner edges hidden.
            let mut records: Vec<[i64; 4]> = Vec::new();
            for f in &m.faces {
                let n = f.v.len();
                if n < 3 || f.v.iter().any(|i| (*i as usize) >= m.vertices.len()) {
                    continue;
                }
                let idx = |k: usize, hide: bool| -> i64 {
                    let i = i64::from(f.v.get(k).copied().unwrap_or(0)) + 1;
                    if hide { -i } else { i }
                };
                let hidden = |k: usize| k < 64 && f.hidden & (1 << k) != 0;
                if n <= 4 {
                    let mut r = [0i64; 4];
                    for (k, slot) in r.iter_mut().enumerate().take(n) {
                        *slot = idx(k, hidden(k));
                    }
                    records.push(r);
                } else {
                    for k in 1..n - 1 {
                        // Triangle 0, k, k+1: its edges 0→k (inner unless k = 1), k→k+1 (the
                        // face's own), k+1→0 (inner unless k+1 = n-1).
                        records.push([idx(0, k != 1 || hidden(0)), idx(k, hidden(k)), idx(k + 1, k + 1 != n - 1 || hidden(n - 1)), 0]);
                    }
                }
            }
            w.s(0, "POLYLINE");
            common(w, e, owner, paper, "AcDbPolyFaceMesh");
            w.i(66, 1);
            w.p(10, Vec3::ZERO);
            w.i(70, 64);
            w.i(71, count(m.vertices.len()));
            w.i(72, count(records.len()));
            ours(w);
            for v in &m.vertices {
                let vh = w.h();
                w.s(0, "VERTEX");
                w.s(5, vh);
                w.s(330, e.handle.hex());
                w.s(100, "AcDbEntity");
                w.s(8, e.common.layer.as_str());
                w.s(100, "AcDbVertex");
                w.s(100, "AcDbPolyFaceMeshVertex");
                w.p(10, *v);
                w.i(70, 192);
            }
            for r in records {
                let vh = w.h();
                w.s(0, "VERTEX");
                w.s(5, vh);
                w.s(330, e.handle.hex());
                w.s(100, "AcDbEntity");
                w.s(8, e.common.layer.as_str());
                w.s(100, "AcDbFaceRecord");
                w.p(10, Vec3::ZERO);
                w.i(70, 128);
                for (k, i) in r.iter().enumerate() {
                    if *i != 0 {
                        w.i(71 + k as i32, *i);
                    }
                }
            }
            seqend(w, e);
        }
    }
}

fn seqend(w: &mut W, e: &Entity) {
    let sh = w.h();
    w.s(0, "SEQEND");
    w.s(5, sh);
    w.s(330, e.handle.hex());
    w.s(100, "AcDbEntity");
    w.s(8, e.common.layer.as_str());
}

/// The insertion point (group 10) to write for `t`. A justified text is placed by its alignment
/// point (group 11), and its insertion point is the start of its baseline, which AutoCAD reads
/// from DWG as is (it recomputes it only for DXF): writing the alignment point there drew centred
/// and right-aligned text from the wrong end in AutoCAD (#1050).
///
/// The stored point is kept when it is close to where CADaddy's font puts the baseline start:
/// then it is AutoCAD's own (exact for its fonts). It is replaced when it is clearly stale: the
/// alignment point itself (text made here) or a text whose length changed since. Close means
/// along the baseline within a tenth of the text's width plus half its height (AutoCAD's fonts,
/// or the ones CADaddy substitutes for them, differ most in width, and most on short texts) and
/// across it within a fifth of its height: Left Middle and Left Bottom text made here, whose
/// alignment point is only half or a third of a height from the baseline start, must not pass
/// for AutoCAD's.
fn text_insert(d: &Drawing, t: &Text) -> Vec3 {
    let computed = computed_text_insert(d, t);
    if t.align_pt.is_some_and(|a| a.xy() == t.insert.xy()) {
        return computed;
    }
    let h = t.height.abs();
    let off = (t.insert.xy() - computed.xy()).rotate(-t.rotation);
    let close = if t.value.contains('\n') {
        // A multiline attribute's lines are placed by its embedded MTEXT: a one-line baseline
        // start says little about them, so only the distance counts.
        let width = t.align_pt.map_or(0.0, |a| 2.0 * a.xy().dist(computed.xy()));
        off.len() <= 0.1 * width + 0.5 * h
    } else {
        let width = cadaddy_fonts::line_width(&t.value, h, t.width_factor.abs());
        off.x.abs() <= 0.1 * width + 0.5 * h && off.y.abs() <= 0.2 * h
    };
    if close { t.insert } else { computed }
}

fn computed_text_insert(d: &Drawing, t: &Text) -> Vec3 {
    let justified = !matches!((t.halign, t.valign), (HAlign::Left, VAlign::Baseline) | (HAlign::Aligned | HAlign::Fit, _));
    let Some(a) = t.align_pt.filter(|_| justified) else { return t.insert };
    let ts = d.text_style(&t.style).cloned().unwrap_or_default();
    let (h, v) = cadaddy_render::text_align(t.halign, t.valign);
    let p = cadaddy_fonts::TextParams {
        insert: t.insert.xy(),
        align_pt: Some(a.xy()),
        height: t.height,
        rotation: t.rotation,
        width_factor: t.width_factor,
        oblique: t.oblique,
        h,
        v,
        backwards: ts.backwards,
        upside_down: ts.upside_down,
        vertical: ts.vertical,
    };
    let q = cadaddy_fonts::baseline_start(&cadaddy_fonts::TextFont::resolve(&ts.font), &t.value, &p);
    // Justification recalculates the baseline in XY; group 10 keeps its own elevation.
    if q.is_finite() { Vec3::new(q.x, q.y, t.insert.z) } else { t.insert }
}

/// `t` as a DWG holds it, which always stores an alignment point (group 11): text that has none
/// gets the point it is drawn by. Justified text is placed by its insertion point
/// ([`Text::justify_point`]), so that point becomes its alignment point; aligned and fit text span
/// their baseline from the insertion point, so the baseline's end as drawn (its natural width along
/// its rotation) becomes it. Written without one, the text went to the origin in the DWG, or was
/// stretched to it (the bridge's default alignment point). A DXF keeps such text as it was read.
fn placed_by_alignment<'t>(d: &Drawing, t: &'t Text) -> std::borrow::Cow<'t, Text> {
    use std::borrow::Cow;
    let point = match (t.align_pt, t.halign, t.valign) {
        (Some(_), ..) | (None, HAlign::Left, VAlign::Baseline) => return Cow::Borrowed(t),
        (None, HAlign::Aligned | HAlign::Fit, _) => {
            let ts = d.text_style(&t.style).cloned().unwrap_or_default();
            let w = cadaddy_fonts::text_width(&cadaddy_fonts::TextFont::resolve(&ts.font), &t.value, t.height, t.width_factor);
            if !(w.is_finite() && w > 1e-12 && t.rotation.is_finite()) {
                return Cow::Borrowed(t);
            }
            t.insert + Vec3::new(w * t.rotation.cos(), w * t.rotation.sin(), 0.0)
        }
        (None, ..) => t.insert,
    };
    Cow::Owned(Text { align_pt: Some(point), ..t.clone() })
}

/// A TEXT, ATTDEF or ATTRIB record's text groups; `tilt`: its extrusion direction when the reader
/// kept it in a tilted plane ([`kept_tilt`]); `dwg`: the tags become a DWG ([`placed_by_alignment`]).
fn text_tags(w: &mut W, d: &Drawing, t: &Text, attrib: Option<(&Attrib, Version)>, attdef_prompt: Option<&str>, tilt: Option<Vec3>, dwg: bool) {
    let t = if dwg { placed_by_alignment(d, t) } else { std::borrow::Cow::Borrowed(t) };
    let t = &*t;
    let attdef = attdef_prompt.is_some();
    // An attribute definition with no default value is drawn as its tag, whatever its prompt: the
    // baseline start AutoCAD stored is judged against the tag's width too. A stored point that is
    // close to the empty text's own start is kept as it is, so the font's width of the tag never
    // moves it.
    let own = text_insert(d, t);
    let insert = match attrib {
        Some((a, _)) if attdef && t.value.is_empty() && own != t.insert => text_insert(d, &Text { value: a.tag.clone(), ..t.clone() }),
        _ => own,
    };
    w.p(10, insert);
    w.f(40, t.height);
    let value = w.line(&t.value);
    w.s(1, value);
    if t.rotation != 0.0 {
        w.f(50, t.rotation.to_degrees());
    }
    if (t.width_factor - 1.0).abs() > 1e-12 {
        w.f(41, t.width_factor);
    }
    if t.oblique != 0.0 {
        w.f(51, t.oblique.to_degrees());
    }
    w.s(7, &t.style);
    let h = match t.halign {
        HAlign::Left => 0,
        HAlign::Center => 1,
        HAlign::Right => 2,
        HAlign::Aligned => 3,
        HAlign::Middle => 4,
        HAlign::Fit => 5,
    };
    let v = match t.valign {
        VAlign::Baseline => 0,
        VAlign::Bottom => 1,
        VAlign::Middle => 2,
        VAlign::Top => 3,
    };
    if h != 0 {
        w.i(72, h);
    }
    if let Some(a) = t.align_pt {
        w.p(11, a);
    }
    if let Some(n) = tilt {
        w.p(210, n);
    }
    match attrib {
        Some((a, target)) => {
            w.s(100, if attdef { "AcDbAttributeDefinition" } else { "AcDbAttribute" });
            if target >= Version::R2010 {
                w.i(280, 0);
            }
            if let Some(prompt) = attdef_prompt {
                let prompt = w.line(prompt);
                w.s(3, prompt);
            }
            w.s(2, &a.tag);
            w.i(70, attrib_flags(a));
            if v != 0 {
                w.i(74, v);
            }
            if target >= Version::R2007 {
                w.i(280, i64::from(a.modes.lock_position));
            }
        }
        None => {
            w.s(100, "AcDbText");
            if v != 0 {
                w.i(73, v);
            }
        }
    }
}

fn entity(w: &mut W, d: &Drawing, e: &Entity, owner: &str, paper: bool, cx: &Ctx) {
    match &e.kind {
        EntityKind::Line(l) => {
            w.s(0, "LINE");
            common(w, e, owner, paper, "AcDbLine");
            thickness(w, e);
            w.p(10, l.a);
            w.p(11, l.b);
            world_extrusion(w, e);
        }
        EntityKind::Point(p) => {
            w.s(0, "POINT");
            common(w, e, owner, paper, "AcDbPoint");
            w.p(10, p.p);
            thickness(w, e);
            if let Some(n) = kept_tilt(e) {
                w.p(210, n);
            }
            if p.angle != 0.0 {
                w.f(50, p.angle.to_degrees());
            }
        }
        EntityKind::Circle(c) => {
            w.s(0, "CIRCLE");
            common(w, e, owner, paper, "AcDbCircle");
            thickness(w, e);
            let n = extrusion_of(e);
            w.p(10, to_ocs(n, c.center));
            w.f(40, c.radius);
            extrusion(w, n);
        }
        EntityKind::Arc(a) => {
            w.s(0, "ARC");
            common(w, e, owner, paper, "AcDbCircle");
            thickness(w, e);
            let n = extrusion_of(e);
            w.p(10, to_ocs(n, a.center));
            w.f(40, a.radius);
            w.s(100, "AcDbArc");
            // The reader turns the angles of an arc under a mirrored OCS (the same step undoes it).
            let (s, en) = if n.z < 0.0 {
                (cadaddy_geom::norm_angle(std::f64::consts::PI - a.end), cadaddy_geom::norm_angle(std::f64::consts::PI - a.start))
            } else {
                (a.start, a.end)
            };
            w.f(50, s.to_degrees());
            w.f(51, en.to_degrees());
            extrusion(w, n);
        }
        EntityKind::Ellipse(el) => {
            w.s(0, "ELLIPSE");
            common(w, e, owner, paper, "AcDbEllipse");
            w.p(10, el.center);
            w.p(11, el.major);
            if let Some(n) = kept_tilt(e) {
                w.p(210, n);
            }
            w.f(40, el.ratio);
            w.f(41, el.start);
            w.f(42, el.end);
        }
        EntityKind::LwPolyline(p) => {
            w.s(0, "LWPOLYLINE");
            common(w, e, owner, paper, "AcDbPolyline");
            w.i(90, p.vertices.len() as i64);
            w.i(70, i64::from(p.closed) | if p.plinegen { 128 } else { 0 });
            if p.const_width > 0.0 {
                w.f(43, p.const_width);
            }
            if p.elevation != 0.0 {
                w.f(38, p.elevation);
            }
            thickness(w, e);
            for v in &p.vertices {
                w.p2(10, v.p);
                if v.start_width != 0.0 || v.end_width != 0.0 {
                    w.f(40, v.start_width);
                    w.f(41, v.end_width);
                }
                if v.bulge != 0.0 {
                    w.f(42, v.bulge);
                }
            }
            if let Some(n) = kept_tilt(e) {
                w.p(210, n);
            }
        }
        EntityKind::MLine(m) => {
            w.s(0, "MLINE");
            common(w, e, owner, paper, "AcDbMline");
            w.t.extend(crate::dxf_mline::entity_tags(m, &cx.mlines.handle(&m.style)));
        }
        EntityKind::Polyline3d(p) => {
            w.s(0, "POLYLINE");
            common(w, e, owner, paper, "AcDb3dPolyline");
            w.i(66, 1);
            w.p(10, Vec3::ZERO);
            thickness(w, e);
            w.i(70, 8 | i64::from(p.closed));
            for q in &p.points {
                let vh = w.h();
                w.s(0, "VERTEX");
                w.s(5, vh);
                w.s(330, e.handle.hex());
                w.s(100, "AcDbEntity");
                w.s(8, e.common.layer.as_str());
                w.s(100, "AcDbVertex");
                w.s(100, "AcDb3dPolylineVertex");
                w.p(10, *q);
                w.i(70, 32);
            }
            let sh = w.h();
            w.s(0, "SEQEND");
            w.s(5, sh);
            w.s(330, e.handle.hex());
            w.s(100, "AcDbEntity");
            w.s(8, e.common.layer.as_str());
        }
        EntityKind::Spline(s) => {
            w.s(0, "SPLINE");
            common(w, e, owner, paper, "AcDbSpline");
            let flags = 8 | i64::from(s.closed) | if s.is_periodic() { 2 } else { 0 } | if s.weights.is_empty() { 0 } else { 4 };
            w.i(70, flags);
            w.i(71, s.degree as i64);
            w.i(72, s.knots.len() as i64);
            w.i(73, s.control.len() as i64);
            // Before R2013 the bridge writes any spline with fit points in the fit-point form, which
            // reopens a closed or periodic one open: the control points and knots carry its shape.
            let fit: &[_] = if cx.bridge && cx.target < Version::R2013 && (s.closed || s.is_periodic()) { &[] } else { &s.fit };
            w.i(74, fit.len() as i64);
            w.f(42, 1e-10);
            w.f(43, 1e-10);
            // Fit data: tolerance and end tangents (the knot parametrisation is implied by the knots).
            if !fit.is_empty() {
                w.f(44, s.fit_opts.tolerance);
                if let Some(t) = s.fit_opts.start_tangent {
                    w.p(12, t.to3(0.0));
                }
                if let Some(t) = s.fit_opts.end_tangent {
                    w.p(13, t.to3(0.0));
                }
            }
            for k in &s.knots {
                w.f(40, *k);
            }
            for (i, c) in s.control.iter().enumerate() {
                w.p(10, c.to3(0.0));
                if let Some(wt) = s.weights.get(i) {
                    w.f(41, *wt);
                }
            }
            for f in fit {
                w.p(11, f.to3(0.0));
            }
        }
        EntityKind::Helix(h) => {
            // A cubic spline through points on the helix, then the helix data (DXF Reference).
            w.s(0, "HELIX");
            common(w, e, owner, paper, "AcDbSpline");
            let (s, z) = h.spline3();
            w.i(70, 0);
            w.i(71, s.degree as i64);
            w.i(72, s.knots.len() as i64);
            w.i(73, s.control.len() as i64);
            w.i(74, 0);
            w.f(42, 1e-10);
            w.f(43, 1e-10);
            for k in &s.knots {
                w.f(40, *k);
            }
            for (c, z) in s.control.iter().zip(&z) {
                w.p(10, c.to3(*z));
            }
            w.s(100, "AcDbHelix");
            w.i(90, 29);
            w.i(91, 63);
            w.p(10, h.center);
            w.p(11, h.start_point());
            w.p(12, Vec3::Z);
            w.f(40, h.base_radius);
            w.f(41, h.turns);
            w.f(42, h.turn_height());
            w.i(290, i64::from(h.ccw));
            w.i(280, h.constrain.to_dxf());
        }
        EntityKind::Ray(r) | EntityKind::XLine(r) => {
            let ray = matches!(e.kind, EntityKind::Ray(_));
            w.s(0, if ray { "RAY" } else { "XLINE" });
            common(w, e, owner, paper, if ray { "AcDbRay" } else { "AcDbXline" });
            w.p(10, r.base);
            w.p(11, r.dir);
        }
        EntityKind::Text(t) => {
            w.s(0, "TEXT");
            let f = plan_fields(w, d, cx, &e.handle.hex(), e, 0, &t.value);
            common_x(w, e, owner, paper, "AcDbText", None, f.as_ref().map(|f| f.1.as_str()));
            thickness(w, e);
            match &f {
                Some((shown, _)) => text_tags(w, d, &Text { value: shown.clone(), ..t.clone() }, None, None, kept_tilt(e), cx.dwg),
                None => text_tags(w, d, t, None, None, kept_tilt(e), cx.dwg),
            }
        }
        // Closed polylines, one per loop (`dxf_region`): REGION's own data is ACIS.
        EntityKind::Region(r) => {
            for (i, tags) in crate::dxf_region::polylines(r).into_iter().enumerate() {
                w.s(0, "LWPOLYLINE");
                if i == 0 {
                    common(w, e, owner, paper, "AcDbPolyline");
                } else {
                    // The other loops get handles of their own (only the handle and properties are written).
                    let h = Handle::parse_hex(&w.h()).unwrap_or(e.handle);
                    let part = Entity { handle: h, common: e.common.clone(), kind: EntityKind::Point(Point { p: Vec3::ZERO, angle: 0.0 }) };
                    common(w, &part, owner, paper, "AcDbPolyline");
                }
                w.t.extend(tags);
            }
        }
        EntityKind::AttDef(a) => {
            w.s(0, "ATTDEF");
            let f = plan_fields(w, d, cx, &e.handle.hex(), e, 0, &a.text.value);
            common_x(w, e, owner, paper, "AcDbText", None, f.as_ref().map(|f| f.1.as_str()));
            match &f {
                Some((shown, _)) => {
                    text_tags(w, d, &Text { value: shown.clone(), ..a.text.clone() }, Some((a, cx.target)), Some(&a.prompt), kept_tilt(e), cx.dwg)
                }
                None => text_tags(w, d, &a.text, Some((a, cx.target)), Some(&a.prompt), kept_tilt(e), cx.dwg),
            }
            if cx.target >= Version::R2007 {
                multiline_tags(w, a, true);
            }
        }
        EntityKind::MText(t) => {
            w.s(0, "MTEXT");
            let f = plan_fields(w, d, cx, &e.handle.hex(), e, 0, &t.contents);
            common_x(w, e, owner, paper, "AcDbMText", None, f.as_ref().map(|f| f.1.as_str()));
            w.p(10, t.insert);
            w.f(40, t.height);
            w.f(41, t.width);
            w.i(71, i64::from(t.attach));
            // Drawing direction: 5, by style.
            w.i(72, 5);
            // Long contents go in 250-char 3-chunks, the remainder in 1. Fields show their values.
            let contents = f.as_ref().map_or(t.contents.as_str(), |f| f.0.as_str());
            let chunks = crate::dxf_read::mtext_dxf::chunks(&crate::dxf_read::mtext_dxf::encode_contents(contents));
            let n = chunks.len();
            for (i, c) in chunks.iter().enumerate() {
                w.s(if i + 1 == n { 1 } else { 3 }, c.clone());
            }
            if n == 0 {
                w.s(1, "");
            }
            w.s(7, &t.style);
            if let Some(n) = kept_tilt(e) {
                w.p(210, n);
            }
            if t.rotation != 0.0 {
                w.f(50, t.rotation.to_degrees());
            }
            // Line spacing style: 1 = at least, 2 = exactly.
            w.i(73, if t.line_spacing_exact { 2 } else { 1 });
            w.f(44, t.line_spacing);
            // Background mask: 90 = 1 (fill colour) or 3 (the drawing's background colour), then
            // its colour, border scale and transparency.
            if let Some(bg) = &t.background {
                w.i(90, if bg.color.is_none() { 3 } else { 1 });
                match bg.color {
                    Some(Color::True(rgb)) => {
                        w.i(63, i64::from(cadaddy_color::nearest_aci(rgb)));
                        w.i(421, i64::from(rgb.to_u32()));
                    }
                    Some(c) => w.i(63, i64::from(c.to_aci())),
                    None => w.i(63, 256),
                }
                w.f(45, bg.scale);
                w.i(441, bg.transparency);
            }
            w.t.extend(crate::dxf_read::mtext_dxf::column_tags(t, cx.target >= Version::R2018 && !cx.legacy_columns));
        }
        EntityKind::Insert(i) => {
            w.s(0, "INSERT");
            let xclip = cx.xclips.get(&e.handle).map(|x| x.xdict.as_str());
            common_x(w, e, owner, paper, "AcDbBlockReference", None, xclip);
            if !i.attribs.is_empty() {
                w.i(66, 1);
            }
            w.s(2, &i.block);
            w.p(10, i.insert);
            w.f(41, i.scale.x);
            w.f(42, i.scale.y);
            w.f(43, i.scale.z);
            w.f(50, i.rotation.to_degrees());
            if i.cols > 1 || i.rows > 1 {
                w.i(70, i64::from(i.cols));
                w.i(71, i64::from(i.rows));
                w.f(44, i.col_spacing);
                w.f(45, i.row_spacing);
            }
            if let Some(n) = kept_tilt(e) {
                w.p(210, n);
            }
            if !i.attribs.is_empty() {
                for (ai, a) in i.attribs.iter().enumerate() {
                    let ah = w.h();
                    let f = plan_fields(w, d, cx, &ah, e, ai, &a.text.value);
                    w.s(0, "ATTRIB");
                    w.s(5, ah);
                    if let Some((_, x)) = &f {
                        w.group("ACAD_XDICTIONARY", 360, &[x]);
                    }
                    w.s(330, e.handle.hex());
                    w.s(100, "AcDbEntity");
                    let (c, base) = attrib_common(d, e, i, a);
                    layer_and_props(w, &c, Some(&base));
                    // Hidden with its definition (a dynamic block's visibility state hides it).
                    if !base.visible {
                        w.i(60, 1);
                    }
                    w.s(100, "AcDbText");
                    match &f {
                        Some((shown, _)) => {
                            text_tags(w, d, &Text { value: shown.clone(), ..a.text.clone() }, Some((a, cx.target)), None, None, cx.dwg)
                        }
                        None => text_tags(w, d, &a.text, Some((a, cx.target)), None, None, cx.dwg),
                    }
                    if cx.target >= Version::R2007 {
                        multiline_tags(w, a, false);
                    }
                }
                let sh = w.h();
                w.s(0, "SEQEND");
                w.s(5, sh);
                w.s(330, e.handle.hex());
                w.s(100, "AcDbEntity");
                w.s(8, e.common.layer.as_str());
            }
        }
        EntityKind::Dimension(dm) => {
            w.s(0, "DIMENSION");
            let a = cx.assoc.get(&e.handle);
            common_x(w, e, owner, paper, "AcDbDimension", a.map(|a| a.handle.as_str()), a.map(|a| a.xdict.as_str()));
            let bname = cx.dim_blocks.get(&e.handle).cloned().or_else(|| dm.block.clone()).unwrap_or_default();
            w.s(2, bname);
            w.p(10, dm.defpt);
            let style = d.dim_style(&dm.style).cloned().unwrap_or_default();
            let g = cadaddy_render::dimension_geometry(dm, &style, d.header.f64("DIMSCALE", 1.0));
            // The text's middle as the file gave it, also when the text is not placed by hand: the
            // program that drew it knows its text style better than the dimension's geometry here.
            // (A dimension made here has no block yet, and its middle is not set: calculated.)
            // Group 12: a block read from a file keeps the dimension's moved-by offset (AutoCAD
            // draws the block translated by it); regenerated geometry already sits where the
            // definition points place it, so it writes no offset.
            if dm.block.is_some() && dm.insertion_point.is_finite() && dm.insertion_point != Vec3::ZERO {
                w.p(12, dm.insertion_point);
            }
            let stored = dm.block.is_some() && dm.text_mid.is_finite() && dm.text_mid != Vec3::ZERO;
            w.p(11, if dm.user_text_pos || stored { dm.text_mid } else { g.text_pos.to3(0.0) });
            let ty: i64 = match dm.kind {
                DimKind::Linear { .. } => 0,
                DimKind::Aligned => 1,
                DimKind::Angular => 2,
                DimKind::Diameter => 3,
                DimKind::Radius => 4,
                DimKind::Angular3P => 5,
                DimKind::Ordinate { x_type } => 6 | if x_type { 64 } else { 0 },
                // Written as aligned, marked by CADaddy xdata (see `dim_xdata`).
                DimKind::ArcLength => 1,
            };
            w.i(70, ty | 32 | if dm.user_text_pos { 128 } else { 0 });
            // The actual measurement (read-only in DXF): AutoLISP's entget shows it.
            // (the stored one is the file's, or worked out when the dimension last changed: it
            // counts what the geometry here leaves out, a linear factor on a radius)
            let measured = if dm.measurement.is_finite() && dm.measurement >= 0.0 { dm.measurement } else { g.measurement };
            w.f(42, measured);
            if !dm.text.is_empty() {
                // A line break is `\P` in a DXF string (a raw one would end the line).
                let text = w.line(&dm.text.replace('\n', "\\P"));
                w.s(1, text);
            }
            w.s(3, &dm.style);
            if dm.text_rotation != 0.0 {
                w.f(53, dm.text_rotation.to_degrees());
            }
            match dm.kind {
                DimKind::Linear { rotation } => {
                    w.s(100, "AcDbAlignedDimension");
                    w.p(13, dm.p13);
                    w.p(14, dm.p14);
                    w.f(50, rotation.to_degrees());
                    oblique_52(w, dm, rotation);
                    w.s(100, "AcDbRotatedDimension");
                }
                DimKind::Aligned | DimKind::ArcLength => {
                    w.s(100, "AcDbAlignedDimension");
                    w.p(13, dm.p13);
                    w.p(14, dm.p14);
                    if matches!(dm.kind, DimKind::Aligned) {
                        oblique_52(w, dm, (dm.p14.xy() - dm.p13.xy()).angle());
                    }
                }
                DimKind::Radius => {
                    w.s(100, "AcDbRadialDimension");
                    w.p(15, dm.p15);
                    w.f(40, 0.0);
                }
                DimKind::Diameter => {
                    w.s(100, "AcDbDiametricDimension");
                    w.p(15, dm.p15);
                    w.f(40, 0.0);
                }
                DimKind::Angular => {
                    w.s(100, "AcDb2LineAngularDimension");
                    w.p(13, dm.p13);
                    w.p(14, dm.p14);
                    w.p(15, dm.p15);
                    w.p(16, dm.p16);
                }
                DimKind::Angular3P => {
                    w.s(100, "AcDb3PointAngularDimension");
                    w.p(13, dm.p13);
                    w.p(14, dm.p14);
                    w.p(15, dm.p15);
                }
                DimKind::Ordinate { .. } => {
                    w.s(100, "AcDbOrdinateDimension");
                    w.p(13, dm.p13);
                    w.p(14, dm.p14);
                }
            }
            dim_xdata(w, dm, cx);
        }
        EntityKind::Table(t) => {
            // Tables without a generated block (none expected) are not written.
            let Some((bname, brh)) = cx.tables.get(&e.handle) else { return };
            w.s(0, "ACAD_TABLE");
            common(w, e, owner, paper, "AcDbBlockReference");
            w.s(2, bname);
            w.p(10, t.insert);
            w.s(100, "AcDbTable");
            w.i(280, 0);
            w.s(342, cx.table_style(&t.style));
            w.s(343, brh);
            w.p(11, Vec3::new(1.0, 0.0, 0.0));
            w.i(90, 0);
            let (rows, cols) = table_size(t);
            w.i(91, rows as i64);
            w.i(92, cols as i64);
            for c in [93, 94, 95, 96] {
                w.i(c, 0);
            }
            for h in t.row_heights.iter().take(rows) {
                w.f(141, *h);
            }
            for c in t.col_widths.iter().take(cols) {
                w.f(142, *c);
            }
            let cov = cadaddy_render::table_covered(t);
            let span = |v: u32| i64::from(v.min(i16::MAX as u32));
            for r in 0..rows {
                for c in 0..cols {
                    let cell = t.cells.get(r).and_then(|x| x.get(c));
                    let covered = cov.get(r).and_then(|x| x.get(c)).copied().unwrap_or(false);
                    let merge = cell.and_then(|x| x.merged).filter(|&(a, b)| a >= 1 && b >= 1 && (a, b) != (1, 1));
                    w.i(171, 1);
                    w.i(172, 0);
                    w.i(173, i64::from(covered || merge.is_some()));
                    w.i(174, 0);
                    let (rs, cs) = if covered { (0, 0) } else { merge.map(|(a, b)| (span(a), span(b))).unwrap_or((1, 1)) };
                    w.i(175, cs);
                    w.i(176, rs);
                    w.i(91, 0);
                    w.i(178, 0);
                    w.f(145, 0.0);
                    if let Some(h) = cell.and_then(|x| x.text_height).filter(|h| h.is_finite() && *h > 0.0) {
                        w.f(140, h);
                    }
                    // Long text: 250-character code-2 chunks, the rest in code 1.
                    let chars: Vec<char> = cell.map(|x| x.text.chars().collect()).unwrap_or_default();
                    let chunks: Vec<String> = chars.chunks(250).map(|c| c.iter().collect()).collect();
                    let n = chunks.len();
                    for (i, ch) in chunks.into_iter().enumerate() {
                        w.s(if i + 1 == n { 1 } else { 2 }, ch);
                    }
                    if n == 0 {
                        w.s(1, "");
                    }
                    // A formula: its FIELD (other programs read the formula from it).
                    if let Some(f) = cx.fields.get(&e.handle).and_then(|fs| fs.iter().find(|f| f.row == r && f.col == c)) {
                        w.s(344, &f.text);
                    }
                }
            }
            w.s(1001, dxf_ext::APP);
            w.s(1000, "TABLE");
            w.i(1070, i64::from(t.title));
            w.i(1070, i64::from(t.header));
            w.f(1040, t.text_height);
            w.s(1000, &t.style);
            for c in crate::dxf_table::table_xdata(t) {
                w.s(1000, c);
            }
        }
        EntityKind::MLeader(m) if !cx.native_mleader() => mleader_fallback(w, d, e, m, owner, paper, cx),
        EntityKind::MLeader(m) => {
            w.s(0, "MULTILEADER");
            common(w, e, owner, paper, "AcDbMLeader");
            let refs = crate::dxf_mleader::Refs {
                style: cx.mleader_style(&m.style),
                text_style: m.text.as_ref().and_then(|t| cx.style(&t.style)),
                block: m.block.as_ref().and_then(|b| cx.block_records.get(&b.block.to_ascii_uppercase()).cloned()),
                ltype: m.leader_linetype.as_ref().and_then(|l| cx.ltypes.get(&l.trim().to_ascii_uppercase()).cloned()),
                arrow: m.arrow.as_ref().and_then(|a| cx.arrows.get(&a.trim().to_ascii_uppercase()).cloned()),
            };
            w.t.extend(crate::dxf_mleader::entity_tags(d, m, &refs));
        }
        EntityKind::Leader(l) => {
            w.s(0, "LEADER");
            common(w, e, owner, paper, "AcDbLeader");
            w.s(3, &l.style);
            w.i(71, i64::from(l.arrow));
            w.i(72, i64::from(l.spline));
            w.i(76, l.vertices.len() as i64);
            for v in &l.vertices {
                w.p(10, *v);
            }
        }
        EntityKind::Underlay(u) => {
            // Every underlay has its PDFDEFINITION (planned in `write`).
            let Some(def) = cx.underlays.by_entity.get(&e.handle) else { return };
            w.s(0, crate::dxf_underlay::Kind::of(u).entity());
            common(w, e, owner, paper, "AcDbUnderlayReference");
            w.t.extend(crate::dxf_underlay::entity_tags(u, def).into_iter().skip(1));
        }
        EntityKind::Image(i) => {
            // Every image has its IMAGEDEF (planned in `write`); the fallback never happens.
            let Some((def, reactor)) = cx.images.by_entity.get(&e.handle) else { return };
            w.s(0, "IMAGE");
            common(w, e, owner, paper, "AcDbRasterImage");
            w.t.extend(crate::dxf_image::entity_tags(i, def, reactor));
        }
        EntityKind::Solid(s) | EntityKind::Trace(s) => {
            let solid = matches!(e.kind, EntityKind::Solid(_));
            w.s(0, if solid { "SOLID" } else { "TRACE" });
            common(w, e, owner, paper, "AcDbTrace");
            let n = extrusion_of(e);
            for (k, c) in s.corners.iter().enumerate() {
                w.p(10 + k as i32, to_ocs(n, *c));
            }
            thickness(w, e);
            extrusion(w, n);
        }
        EntityKind::Mesh(m) => mesh(w, e, m, owner, paper, cx.target, &[]),
        EntityKind::SectionPlane(sp) => {
            // Other programs see the plane's lower edge; CADaddy reads the plane from the xdata.
            let c = sp.corners();
            w.s(0, "LINE");
            common(w, e, owner, paper, "AcDbLine");
            w.p(10, c[0]);
            w.p(11, c[1]);
            w.s(1001, dxf_ext::APP);
            for x in crate::dxf_solid::section_xdata(sp) {
                w.s(1000, x);
            }
        }
        EntityKind::Solid3d(so) => {
            let m = cadaddy_render::solid_mesh(so, so.mesh_tol());
            mesh(w, e, &m, owner, paper, cx.target, &crate::dxf_solid::solid_xdata(so));
        }
        EntityKind::Surface(sf) => {
            let m = sf.mesh(sf.size() / 4000.0);
            mesh(w, e, &m, owner, paper, cx.target, &crate::dxf_solid::surface_xdata(sf));
        }
        EntityKind::Face3d(f) => {
            w.s(0, "3DFACE");
            common(w, e, owner, paper, "AcDbFace");
            w.p(10, f.corners[0]);
            w.p(11, f.corners[1]);
            w.p(12, f.corners[2]);
            w.p(13, f.corners[3]);
            w.i(70, i64::from(f.hidden_edges));
        }
        EntityKind::Hatch(h) => {
            w.s(0, "HATCH");
            common(w, e, owner, paper, "AcDbHatch");
            w.p(10, Vec3::new(0.0, 0.0, h.elevation));
            w.p(210, kept_tilt(e).unwrap_or(Vec3::Z));
            w.s(2, &h.pattern);
            w.i(70, i64::from(h.solid));
            w.i(71, i64::from(h.associative));
            w.i(91, h.loops.len() as i64);
            for l in &h.loops {
                if l.curves.is_empty() {
                    w.i(92, 2 | if l.outer { 1 } else { 0 });
                    let has_bulge = l.vertices.iter().any(|v| v.bulge != 0.0);
                    w.i(72, i64::from(has_bulge));
                    w.i(73, 1);
                    w.i(93, l.vertices.len() as i64);
                    for v in &l.vertices {
                        w.p2(10, v.p);
                        if has_bulge {
                            w.f(42, v.bulge);
                        }
                    }
                } else {
                    // Exact edges (DXF Reference hatch edge data): 72 type 1 line, 2 circular arc,
                    // 3 elliptic arc, 4 spline.
                    w.i(92, if l.outer { 1 } else { 0 });
                    w.i(93, l.curves.len() as i64);
                    for c in &l.curves {
                        hatch_edge(w, c);
                    }
                }
                // Source boundary objects of an associative hatch (the ones still beside it, in
                // its space or block, which carry the hatch as a reactor).
                let own = e.handle.hex();
                let sources: Vec<String> =
                    l.sources.iter().filter(|s| h.associative && w.reactors.get(*s).is_some_and(|r| r.contains(&own))).map(|s| s.hex()).collect();
                w.i(97, sources.len() as i64);
                for s in &sources {
                    w.s(330, s);
                }
            }
            w.i(75, i64::from(h.style));
            w.i(76, 1);
            // Angle, scale and double flag are written for solid fills too, as read (AutoCAD and
            // other writers keep them on SOLID hatches; readers ignore them there).
            w.f(52, h.angle.to_degrees());
            w.f(41, h.scale);
            w.i(77, 0);
            if !h.solid {
                // The lines read from the file, else the library's pattern of that name.
                let lines = if h.pattern_lines.is_empty() {
                    cadaddy_doc::library::pattern_for(d, &h.pattern).map(|p| p.lines).unwrap_or_default()
                } else {
                    h.pattern_lines.clone()
                };
                w.i(78, lines.len() as i64);
                for pl in lines {
                    let ang = pl.angle.to_radians() + h.angle;
                    w.f(53, ang.to_degrees());
                    let o = h.origin + Vec2::new(pl.origin.0, pl.origin.1).rotate(h.angle) * h.scale;
                    w.f(43, o.x);
                    w.f(44, o.y);
                    let dl = Vec2::new(pl.delta.0, pl.delta.1).rotate(ang) * h.scale;
                    w.f(45, dl.x);
                    w.f(46, dl.y);
                    w.i(79, pl.dashes.len() as i64);
                    for dsh in pl.dashes {
                        w.f(49, dsh * h.scale);
                    }
                }
            }
            w.i(98, 0);
            if let Some(g) = &h.gradient {
                gradient(w, g);
            }
            hatch_xdata(w, h);
        }
        EntityKind::Viewport(v) => {
            paper_view(w, d, e, owner, cx);
            w.s(0, "VIEWPORT");
            common(w, e, owner, paper, "AcDbViewport");
            w.p(10, v.center);
            w.f(40, v.width);
            w.f(41, v.height);
            // Status 68: a positive value is "on" (the stacking order; 1 is the active viewport), 0 off.
            w.i(68, if v.on { i64::from(v.id.clamp(1, 32767)) } else { 0 });
            w.i(69, i64::from(v.id));
            // The view centre is in display coordinates (the target is the origin), which the
            // twist turns.
            // Within one turn, so a hostile twist (from JSON or MCP) writes a sane angle.
            let twist = cadaddy_geom::norm_angle(v.twist);
            w.p2(12, v.view_center.rotate(twist));
            w.f(45, v.view_height);
            if twist != 0.0 {
                w.f(51, twist.to_degrees());
            }
            // Status flags: 16384 = display locked, 32768 = always set, 65536 = clipped by the
            // 340 entity, 131072 = off.
            let clip = v.clip.filter(|h| *h != e.handle && d.entity(*h).is_some());
            let flags = 32768 | if v.locked { 16384 } else { 0 } | if clip.is_some() { 65536 } else { 0 } | if v.on { 0 } else { 131072 };
            // AutoCAD's frozen-layer list, before group 90 as in the DXF Reference: one pointer per
            // layer, to its LAYER record (331; 341 in an R2000 DXF). A name with no record goes in
            // CADaddy's xdata below, so no stale copy of the list outlives an edit in AutoCAD.
            let mut unrecorded: Vec<String> = Vec::new();
            for name in &v.frozen_layers {
                match w.layers.get(&name.to_ascii_uppercase()).cloned() {
                    Some(h) => w.s(if cx.frozen_341 { 341 } else { 331 }, h),
                    None => unrecorded.push(name.clone()),
                }
            }
            w.i(90, flags);
            if let Some(h) = clip {
                w.s(340, h.hex());
            }
            // One CADaddy xdata group holds the lists: readers stop at the first group of an app.
            if !unrecorded.is_empty() || !v.layer_colors.is_empty() || !v.layer_linetypes.is_empty() || !v.layer_lineweights.is_empty() {
                w.s(1001, dxf_ext::APP);
                if !unrecorded.is_empty() {
                    w.xdata(dxf_ext::frozen_xdata(&unrecorded));
                }
                if !v.layer_colors.is_empty() {
                    w.xdata(dxf_ext::layer_colors_xdata(&v.layer_colors));
                }
                w.xdata(dxf_ext::layer_style_xdata(&v.layer_linetypes, &v.layer_lineweights));
            }
        }
        EntityKind::Wipeout(wo) => {
            // A 1x1 image spanning the boundary's extents. Clip vertices are in pixel space, whose origin is
            // the image's top-left corner with y pointing down: the reader maps each vertex back through
            // insert + u * (x + 0.5) + v * (0.5 - y).
            // Polygonal clip boundaries are closed, so the first vertex is repeated when needed.
            let b = Bounds2::from_points(wo.boundary.iter().copied());
            let o = if b.is_empty() { Vec2::ZERO } else { b.min };
            let (sx, sy) = (if b.width() > 0.0 { b.width() } else { 1.0 }, if b.height() > 0.0 { b.height() } else { 1.0 });
            w.s(0, "WIPEOUT");
            common(w, e, owner, paper, "AcDbWipeout");
            w.i(90, 0);
            w.p(10, Vec3::new(o.x, o.y, 0.0));
            w.p(11, Vec3::new(sx, 0.0, 0.0));
            w.p(12, Vec3::new(0.0, sy, 0.0));
            w.p2(13, Vec2::new(1.0, 1.0));
            // Display flags 7 = show image, show unaligned, use clipping boundary; clipping on; default brightness/contrast/fade.
            w.i(70, 7);
            w.i(280, 1);
            w.i(281, 50);
            w.i(282, 50);
            w.i(283, 0);
            w.i(71, 2);
            let pts = wo.closed_boundary();
            w.i(91, pts.len() as i64);
            for q in pts.iter() {
                w.p2(14, Vec2::new((q.x - o.x) / sx - 0.5, 0.5 - (q.y - o.y) / sy));
            }
        }
        EntityKind::Shape(sh) => {
            w.s(0, "SHAPE");
            common(w, e, owner, paper, "AcDbShape");
            thickness(w, e);
            // The reader turned the insertion point into the world system: back into its OCS.
            let n = extrusion_of(e);
            w.p(10, to_ocs(n, sh.insert));
            w.f(40, sh.size);
            w.s(2, &sh.name);
            w.f(50, sh.rotation.to_degrees());
            w.f(41, sh.width_factor);
            w.f(51, sh.oblique.to_degrees());
            extrusion(w, n);
        }
        EntityKind::Tolerance(t) => {
            w.s(0, "TOLERANCE");
            common(w, e, owner, paper, "AcDbFcf");
            w.s(3, &t.style);
            w.p(10, t.insert);
            w.s(1, &t.text);
            w.p(11, t.dir);
        }
        // LIGHT (DXF Reference): its colour is the entity's (62/420). An area light is written as
        // a spot aimed along its face, its cone the face's half-power spread, with `CADADDY`
        // xdata saying what it is (read back by `dxf_read::light`).
        EntityKind::Light(l) => {
            let area = l.kind == cadaddy_doc::lighting::LightKind::Area;
            w.s(0, "LIGHT");
            common(w, e, owner, paper, "AcDbLight");
            w.i(90, 1);
            w.s(1, dxf_ext::xdata_str(&l.name));
            w.i(70, l.kind.dxf());
            w.i(290, i64::from(l.on));
            w.i(291, 0);
            w.f(40, l.intensity);
            w.p(10, l.position);
            w.p(11, l.target);
            w.i(72, l.attenuation.dxf());
            w.i(292, 0);
            w.f(41, 0.0);
            w.f(42, 0.0);
            w.f(50, if area { 120.0 } else { l.hotspot });
            w.f(51, if area { 160.0 } else { l.falloff });
            w.i(293, i64::from(l.shadows));
            w.i(73, 1);
            w.i(91, 1024);
            w.i(280, 1);
            if area {
                w.s(1001, dxf_ext::APP);
                w.s(1000, "AREALIGHT");
                for v in [l.width, l.length, l.intensity, l.twist] {
                    w.f(1040, v);
                }
            }
        }
        // Entity types CADaddy doesn't model aren't written; the save command reports them.
        // A point cloud has no DXF form CADaddy writes: a POINT at its insertion point carrying the
        // object as `CADADDY` xdata (`1000 POINTCLOUD`, then its JSON in 1000 strings), which
        // CADaddy reads back as the point cloud and other programs show as a point.
        EntityKind::PointCloud(pc) => {
            w.s(0, "POINT");
            common(w, e, owner, paper, "AcDbPoint");
            w.p(10, pc.insert);
            w.s(1001, dxf_ext::APP);
            w.s(1000, "POINTCLOUD");
            for chunk in serde_json::to_string(pc).map(|j| dxf_ext::json_chunks(&j)).unwrap_or_default() {
                w.s(1000, chunk);
            }
        }
        EntityKind::Unknown(_) => {}
    }
}

/// `$DWGCODEPAGE`: before 2007 the code page read from the file when CADaddy knows it, in which
/// a saved file's text is written (characters outside it as `\U+XXXX` escapes); otherwise, and
/// from 2007 (UTF-8 text), `ANSI_1252`.
pub(crate) fn code_page(d: &Drawing, version: Version) -> String {
    let read = d.header.get("DWGCODEPAGE").and_then(HVal::as_str).map(str::trim).unwrap_or_default();
    let known = read.is_ascii() && read.len() <= 32 && cadaddy_dxf::decode_code_page(b"", read).is_some();
    if version < Version::R2007 && known { read.to_string() } else { "ANSI_1252".into() }
}

/// A multileader for a file older than 2007 (no MULTILEADER): a LEADER per leader line, ending
/// at the landing, plus its MTEXT or its block's INSERT, with the multileader's properties.
fn mleader_fallback(w: &mut W, d: &Drawing, e: &Entity, m: &MLeader, owner: &str, paper: bool, cx: &Ctx) {
    let part = |w: &mut W, kind: EntityKind| Entity { handle: Handle::parse_hex(&w.h()).unwrap_or(Handle(0)), common: e.common.clone(), kind };
    let style = d.header.str("DIMSTYLE", "Standard");
    // Every landing's leader lines, each ending at its landing.
    let arms = m.leaders.iter().map(|l| (l, m.landing)).chain(m.roots.iter().flat_map(|r| r.leaders.iter().map(move |l| (l, r.landing))));
    for (arm, landing) in arms.take(64) {
        let mut vertices = arm.clone();
        vertices.push(landing);
        let le = part(w, EntityKind::Leader(Leader { vertices, arrow: true, spline: m.spline, style: style.clone() }));
        entity(w, d, &le, owner, paper, cx);
    }
    if let Some(t) = &m.text {
        let te = part(w, EntityKind::MText(t.clone()));
        entity(w, d, &te, owner, paper, cx);
    }
    if let Some(ins) = &m.block {
        let ie = part(w, EntityKind::Insert(ins.clone()));
        entity(w, d, &ie, owner, paper, cx);
    }
}

/// A hatch's gradient fill (DXF Reference, HATCH group codes 450–470): two-colour gradient
/// with its rotation (radians), shift (0 = centered, 1 = shifted) and per-colour 463 records
/// carrying ACI (63) and, for true colours, the RGB value (421). Those groups belong to R2004+
/// files, so the same gradient also travels as `CADADDY` xdata, which survives this R2000
/// file's conversion to DWG (where the native fields don't exist).
fn gradient(w: &mut W, g: &Gradient) {
    w.i(450, 1);
    w.i(451, 0);
    w.f(460, g.angle);
    w.f(461, if g.centered { 0.0 } else { 1.0 });
    w.i(452, 0);
    w.f(462, 0.0);
    w.i(453, 2);
    for (k, c) in [(0.0, g.color1), (1.0, g.color2)] {
        w.f(463, k);
        match c {
            Color::True(rgb) => {
                w.i(63, i64::from(cadaddy_color::nearest_aci(rgb)));
                w.i(421, i64::from(rgb.to_u32()));
            }
            c => w.i(63, i64::from(c.to_aci())),
        }
    }
    w.s(470, &g.name);
    w.s(1001, dxf_ext::APP);
    w.s(1000, "GRADIENT");
    // A 1000 group holds at most 255 bytes; cut at a character boundary.
    let cut = g.name.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|end| *end <= 255).last().unwrap_or(0);
    w.s(1000, g.name.get(..cut).unwrap_or_default());
    w.f(1040, g.angle);
    w.i(1070, i64::from(g.centered));
    w.s(1000, g.color1.name());
    w.s(1000, g.color2.name());
}

/// Group 39 (thickness) of the entities whose DXF Reference record has one; only when set.
/// The entity's extrusion direction when it is a usable one (finite, not zero): else the default.
fn extrusion_of(e: &Entity) -> Vec3 {
    let n = e.common.extrusion;
    if n.is_finite() && n.len() > 1e-12 { n.normalized() } else { Vec3::Z }
}

/// A WCS point in the object coordinate system an extrusion direction `n` makes (the reader's
/// `ocs` backwards).
fn to_ocs(n: Vec3, p: Vec3) -> Vec3 {
    if is_default_extrusion(n) {
        return p;
    }
    let m = cadaddy_geom::Mat4::ocs(n);
    let o = m.apply(Vec3::ZERO);
    let axis = |a: Vec3| m.apply(a) - o;
    Vec3::new(p.dot(axis(Vec3::new(1.0, 0.0, 0.0))), p.dot(axis(Vec3::new(0.0, 1.0, 0.0))), p.dot(axis(Vec3::Z)))
}

fn is_default_extrusion(n: Vec3) -> bool {
    n.x.abs() < 1e-12 && n.y.abs() < 1e-12 && n.z > 0.0
}

/// The extrusion direction (210) of an object whose points the reader kept as the file gave them,
/// in the system that direction makes: a tilted one (not along the Z axis) that doesn't point
/// down. The reader turns an object under a downward direction into the world system (mirroring
/// it), so that one is not written; neither is the Z axis. Without it a text, block reference,
/// polyline or hatch drawn in a tilted plane came back flat in the XY plane.
fn kept_tilt(e: &Entity) -> Option<Vec3> {
    let n = extrusion_of(e);
    (!is_default_extrusion(n) && n.z >= 0.0).then_some(n)
}

/// The extrusion groups (210, 220, 230) of an object whose coordinates are in the OCS of `n`;
/// the default direction (0, 0, 1) is left out.
fn extrusion(w: &mut W, n: Vec3) {
    if !is_default_extrusion(n) {
        w.p(210, n);
    }
}

/// The extrusion (210) of an entity whose points are world coordinates, when it is not the Z axis.
fn world_extrusion(w: &mut W, e: &Entity) {
    // Zero and non-finite vectors are not a direction: nothing is written. `Vec3::normalized` would
    // also drop a tiny one (its zero threshold is the drawing tolerance) and turn infinity into NaN.
    let v = e.common.extrusion;
    let max = v.x.abs().max(v.y.abs()).max(v.z.abs());
    if !v.is_finite() || max == 0.0 {
        return;
    }
    // Scaled by the largest component first: the length of a huge one would overflow to infinity.
    let v = Vec3::new(v.x / max, v.y / max, v.z / max);
    let len = v.len();
    let n = Vec3::new(v.x / len, v.y / len, v.z / len);
    if n != Vec3::Z {
        w.p(210, n);
    }
}

fn thickness(w: &mut W, e: &Entity) {
    if e.common.thickness != 0.0 {
        w.f(39, e.common.thickness);
    }
}

/// Hatch origin and background colour as `CADADDY` xdata: `1000 HATCH`, the origin as a
/// world position (`1011`, moved with the hatch by other programs) and the background colour
/// name (`1000`, empty for none). The DXF Reference has no HATCH groups for either: other
/// readers get the origin through the pattern lines' base points (43/44), the background isn't
/// carried. Appended to the gradient's `CADADDY` xdata when there is one.
fn hatch_xdata(w: &mut W, h: &Hatch) {
    // An associative hatch with no source boundary objects (imported so): the DWG bridge's writer
    // clears the flag of one that names no boundary, so the flag also travels as `1000 NOSOURCE`.
    let no_source = h.associative && h.loops.iter().all(|l| l.sources.is_empty());
    let placed = h.origin != Vec2::ZERO || h.background.is_some();
    if !placed && !no_source {
        return;
    }
    if h.gradient.is_none() {
        w.s(1001, dxf_ext::APP);
    }
    if placed {
        w.s(1000, "HATCH");
        w.p(1011, h.origin.to3(0.0));
        w.s(1000, h.background.map(Color::name).unwrap_or_default());
    }
    if no_source {
        w.s(1000, HATCH_NO_SOURCE);
    }
}

/// The `CADADDY` xdata marker of an associative hatch without source boundary objects.
pub(crate) const HATCH_NO_SOURCE: &str = "NOSOURCE";

/// What happens to the anonymous `*D` blocks read from a file (#495): a dimension that still
/// names its block regenerates its geometry under that name, keeping the block's entity
/// handles, and `*D` blocks nothing else references are not written again.
struct DimBlockPlan {
    /// Dimension (model or paper space) → the read block whose name and handles it reuses.
    reuse: HashMap<Handle, std::sync::Arc<Block>>,
    /// Upper-case names of `*D` blocks not written as ordinary blocks.
    skip: std::collections::HashSet<String>,
}

fn is_dim_block(name: &str) -> bool {
    name.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("*D"))
}

fn dim_block_plan(d: &Drawing) -> DimBlockPlan {
    let spaces: Vec<&EntityStore> = std::iter::once(&d.model).chain(d.layouts.iter().map(|l| &l.entities)).collect();
    // Block names other objects use: inserts and multileader contents anywhere, and dimensions
    // inside block definitions (their blocks are written as read).
    let mut used = std::collections::HashSet::new();
    let note = |e: &Entity, dims: bool, used: &mut std::collections::HashSet<String>| match &e.kind {
        EntityKind::Insert(i) => {
            used.insert(i.block.to_ascii_uppercase());
        }
        EntityKind::MLeader(m) => used.extend(m.block.as_ref().map(|b| b.block.to_ascii_uppercase())),
        EntityKind::Dimension(dm) if dims => used.extend(dm.block.as_ref().map(|n| n.to_ascii_uppercase())),
        // A dimension type carried through as read (ARC_DIMENSION, LARGE_RADIAL_DIMENSION) keeps
        // its geometry block: its group 2.
        EntityKind::Unknown(u) if u.dxf_type.to_ascii_uppercase().contains("DIMENSION") => {
            used.extend(u.tags.iter().filter(|t| t.code == 2).map(|t| t.value.trim().to_ascii_uppercase()));
        }
        _ => {}
    };
    for e in spaces.iter().flat_map(|s| s.iter()) {
        note(e, false, &mut used);
    }
    for e in d.blocks.values().flat_map(|b| b.entities.iter()) {
        note(e, true, &mut used);
    }
    let skip = d.blocks.keys().filter(|n| is_dim_block(n)).map(|n| n.to_ascii_uppercase()).filter(|n| !used.contains(n)).collect();
    let mut plan = DimBlockPlan { reuse: HashMap::new(), skip };
    let mut claimed = std::collections::HashSet::new();
    for e in spaces.iter().flat_map(|s| s.iter()) {
        let EntityKind::Dimension(dm) = &e.kind else { continue };
        let Some(b) = dm.block.as_deref().filter(|n| is_dim_block(n)).and_then(|n| d.block(n)) else { continue };
        let key = b.name.to_ascii_uppercase();
        if plan.skip.contains(&key) && claimed.insert(key) {
            plan.reuse.insert(e.handle, b.clone());
        }
    }
    plan
}

/// Give regenerated dimension geometry the handles of the block it replaces, in order; the rest
/// keep handle 0 and get fresh ones.
fn reuse_handles(ents: &mut [Entity], old: &Block, taken: &mut std::collections::HashSet<Handle>) {
    let mut handles = old.entities.iter().map(|e| e.handle).filter(|h| h.0 != 0);
    for e in ents.iter_mut() {
        match handles.by_ref().find(|h| taken.insert(*h)) {
            Some(h) => e.handle = h,
            None => break,
        }
    }
}

/// Anonymous dimension blocks (`*D1`…) with the rendered geometry, as consumers expect.
fn dim_block_entities(d: &Drawing, dm: &Dimension, layer: &str) -> Vec<Entity> {
    // The dimension as drawn: its overrides, DIMSCALE (0 = the drawing's) and text font.
    let style = d.dim_style(&dm.style).cloned().unwrap_or_default().with_overrides(&dm.overrides);
    let g = cadaddy_render::dimension_in(d, dm);
    let mut out = Vec::new();
    // Each part in its style colour (DIMCLRD, DIMCLRE, DIMCLRT), ByBlock when the style says so,
    // as AutoCAD writes them: readers that draw the block drew every part ByBlock, i.e. in the
    // dimension's own colour (#1052).
    let in_color = |color: Color| Common { layer: layer.into(), color, ..Common::default() };
    let (dim_c, ext_c, text_c) = (in_color(style.dim_line_color), in_color(style.ext_line_color), in_color(style.text_color));
    for (i, l) in g.lines.iter().enumerate() {
        let c = match g.line_roles.get(i) {
            Some(cadaddy_render::LineRole::Ext) => &ext_c,
            _ => &dim_c,
        };
        for seg in l.windows(2) {
            if let [a, b] = seg {
                out.push(Entity { handle: Handle(0), common: c.clone(), kind: EntityKind::Line(Line { a: a.to3(0.0), b: b.to3(0.0) }) });
            }
        }
    }
    for t in &g.fills {
        if let [a, b, cc] = t.as_slice() {
            out.push(Entity {
                handle: Handle(0),
                common: dim_c.clone(),
                kind: EntityKind::Solid(Solid { corners: [a.to3(0.0), b.to3(0.0), cc.to3(0.0), cc.to3(0.0)] }),
            });
        }
    }
    if !g.value.is_empty() {
        out.push(Entity {
            handle: Handle(0),
            common: text_c,
            kind: EntityKind::MText(MText {
                background: None,
                insert: g.text_pos.to3(0.0),
                height: g.text_height,
                width: 0.0,
                attach: 5,
                rotation: g.text_angle,
                style: style.text_style.clone(),
                contents: g.mtext_contents(),
                line_spacing: 1.0,
                line_spacing_exact: false,
                columns: None,
            }),
        });
    }
    out
}

/// Rows and columns written for a table (bounded like the renderer).
fn table_size(t: &Table) -> (usize, usize) {
    (t.row_heights.len().min(10_000), t.col_widths.len().min(10_000))
}

/// The anonymous `*T` block of a table: cell fills, borders and texts as its cell styles draw
/// them, for readers that only draw the block.
///
/// The block is relative to its own origin: the ACAD_TABLE reference adds the insertion point.
pub(crate) fn table_block_entities(d: &Drawing, t: &Table, layer: &str) -> Vec<Entity> {
    let at_origin = Table { insert: Vec3::ZERO, ..t.clone() };
    let g = cadaddy_render::table_geometry(d, &at_origin);
    let c = Common { layer: layer.into(), color: Color::ByBlock, ..Common::default() };
    let mut out = Vec::new();
    for f in &g.fills {
        let [a, b, cc, dd] = f.corners.map(|p| p.to3(0.0));
        // SOLID corners go 1, 2, 4, 3.
        out.push(Entity {
            handle: Handle(0),
            common: Common { color: f.color, ..c.clone() },
            kind: EntityKind::Solid(Solid { corners: [a, b, dd, cc] }),
        });
    }
    for l in &g.lines {
        out.push(Entity {
            handle: Handle(0),
            common: Common { color: l.color, lineweight: l.lineweight, ..c.clone() },
            kind: EntityKind::Line(Line { a: l.a.to3(0.0), b: l.b.to3(0.0) }),
        });
    }
    let mut texts = Vec::new();
    for cell in &g.texts {
        if !cell.text.is_empty() {
            let style = if d.text_style(&cell.style).is_some() { cell.style.clone() } else { "Standard".into() };
            texts.push(Entity {
                handle: Handle(0),
                common: Common { color: cell.color, ..c.clone() },
                kind: EntityKind::MText(MText {
                    background: None,
                    insert: cell.at.to3(0.0),
                    height: cell.height,
                    width: cell.width,
                    attach: cell.attach,
                    rotation: 0.0,
                    style,
                    contents: cell.text.clone(),
                    line_spacing: 1.0,
                    line_spacing_exact: false,
                    columns: None,
                }),
            });
        }
    }
    out.extend(texts);
    out
}

/// Write `f`'s two FIELD objects, owned by the table `owner`.
fn write_field(w: &mut W, f: &crate::dxf_table::CellField, owner: &str) {
    // The cell's text field: one child, the expression.
    w.s(0, "FIELD");
    w.s(5, &f.text);
    w.s(330, owner);
    w.s(100, "AcDbField");
    w.s(1, "_text");
    w.s(2, "%<\\_FldIdx 0>%");
    w.i(90, 1);
    w.s(360, &f.expr);
    w.i(97, 0);
    w.i(93, 0);
    w.s(7, "ACFD_FIELD_VALUE");
    w.i(90, 0);
    w.s(301, "");
    w.i(98, 0);
    // The expression and its cached value (a double).
    w.s(0, "FIELD");
    w.s(5, &f.expr);
    w.s(330, &f.text);
    w.s(100, "AcDbField");
    w.s(1, "AcExpr");
    let code = format!("\\AcExpr ({})", f.code);
    let parts = crate::dxf_table::chunks(&code);
    for (i, p) in parts.iter().enumerate() {
        w.s(if i == 0 { 2 } else { 3 }, p);
    }
    w.i(90, 0);
    w.i(97, 0);
    w.i(93, 0);
    w.s(7, "ACFD_FIELD_VALUE");
    match f.value.filter(|v| v.is_finite()) {
        Some(v) => {
            w.i(90, 2);
            w.f(140, v);
        }
        None => w.i(90, 0),
    }
    w.s(301, "");
    w.i(98, 0);
}

/// Our own geometry for an arrowhead block: unit size, tip at the origin, pointing along +X.
fn arrow_block_entities(kind: cadaddy_render::Arrowhead) -> Vec<Entity> {
    let g = cadaddy_render::arrowhead(kind, Vec2::ZERO, Vec2::X, 1.0);
    let c = Common { layer: "0".into(), color: Color::ByBlock, ..Common::default() };
    let mut out = Vec::new();
    for l in &g.lines {
        for seg in l.windows(2) {
            if let [a, b] = seg {
                out.push(Entity { handle: Handle(0), common: c.clone(), kind: EntityKind::Line(Line { a: a.to3(0.0), b: b.to3(0.0) }) });
            }
        }
    }
    for t in g.tris.chunks(3) {
        if let [a, b, cc] = t {
            out.push(Entity {
                handle: Handle(0),
                common: c.clone(),
                kind: EntityKind::Solid(Solid { corners: [a.to3(0.0), b.to3(0.0), cc.to3(0.0), cc.to3(0.0)] }),
            });
        }
    }
    out
}

/// Whether the entities of the block `name` are the arrowhead block CADaddy writes for that
/// standard arrow name ([`arrow_block_entities`]): the same lines and solids with the same
/// properties (layer 0, ByBlock). Any other content (AutoCAD's own `_Dot`, a user's
/// redefinition, an older CADaddy's geometry) is the file's.
pub(crate) fn is_generated_arrow(name: &str, entities: &[&Entity]) -> bool {
    let Some((_, kind)) = dxf_ext::arrow_block_name(name) else { return false };
    let ours = arrow_block_entities(kind);
    ours.len() == entities.len() && ours.iter().zip(entities).all(|(a, b)| a.kind == b.kind && a.common == b.common)
}

/// Whether a DIMASSOC point reference to `k` names a point of it without naming a segment:
/// true for objects made of one curve. Polylines are referenced by segment ([`polyline_vertex_ref`]);
/// 3D polylines and multilines can't be yet, and references to them are left out, as AutoCAD
/// otherwise resolved them to the first segment and changed the dimension's value (#1049).
fn whole_object_ref(k: &EntityKind) -> bool {
    !matches!(k, EntityKind::LwPolyline(_) | EntityKind::Polyline3d(_) | EntityKind::MLine(_))
}

/// A polyline vertex as AutoCAD references it (#1049): an end of one of its two segments,
/// which are numbered from 1 (segment k runs from vertex k−1 to vertex k; a closed polyline's
/// closing segment is the last). Returns (osnap, parameter, segment): the end of the incoming
/// segment (osnap 1, parameter 1.0), else the start of the outgoing one (osnap 13, 0.0). Only
/// straight segments are used, whose parameters are 0 and 1; a vertex between two arcs gets no
/// reference.
pub(crate) fn polyline_vertex_ref(p: &LwPolyline, index: usize) -> Option<(i64, f64, i64)> {
    let n = p.vertices.len();
    if index >= n || n < 2 {
        return None;
    }
    let segments = if p.closed { n } else { n - 1 };
    // Segment k (1-based) starts at vertex k−1; its bulge is that vertex's.
    let straight = |k: usize| k >= 1 && k <= segments && p.vertices.get(k - 1).is_some_and(|v| v.bulge == 0.0);
    let incoming = if index == 0 { if p.closed { Some(n) } else { None } } else { Some(index) };
    let outgoing = (index < segments).then_some(index + 1);
    // Vertex 0 as the start of segment 1, the others as the end of the segment before, as
    // AutoCAD writes them when it can.
    let preferred = if index == 0 {
        [outgoing.map(|k| (13, 0.0, k)), incoming.map(|k| (1, 1.0, k))]
    } else {
        [incoming.map(|k| (1, 1.0, k)), outgoing.map(|k| (13, 0.0, k))]
    };
    preferred.into_iter().flatten().find(|(_, _, k)| straight(*k)).map(|(o, t, k)| (o, t, i64::try_from(k).unwrap_or(0)))
}

/// Standard DIMASSOC point references of an associative dimension: the extension-line
/// origins of linear/aligned dimensions and the feature point of ordinate dimensions, linked
/// to objects that exist ([`whole_object_ref`]). CADaddy's exact links travel in xdata as well.
fn std_assoc_refs(d: &Drawing, dm: &Dimension) -> (i64, Vec<OsnapRef>) {
    if matches!(dm.kind, DimKind::Radius | DimKind::Diameter) {
        return radial_ref(d, &dm.assoc);
    }
    let slots: &[&str] = match dm.kind {
        DimKind::Linear { .. } | DimKind::Aligned => &["p13", "p14"],
        DimKind::Angular => &["p13", "p14", "p15", "p16"],
        DimKind::Angular3P => &["p13", "p14", "p15"],
        // Saved as an aligned dimension (`dim_xdata` marks it): its extension origins are the arc ends.
        DimKind::ArcLength => &["p13", "p14"],
        DimKind::Ordinate { .. } => &["p13"],
        DimKind::Radius | DimKind::Diameter => &[],
    };
    let mut flags = 0;
    let mut refs = Vec::new();
    for (slot, name) in slots.iter().enumerate() {
        let Some(a) = dm.assoc.iter().find(|a| a.point == *name) else { continue };
        let Some(ent) = d.entity(a.handle) else { continue };
        let point = match *name {
            "p13" => dm.p13,
            "p14" => dm.p14,
            "p15" => dm.p15,
            "p16" => dm.p16,
            _ => continue,
        };
        if let EntityKind::LwPolyline(p) = &ent.kind {
            let index = match &a.snap {
                AssocSnap::Vertex { index } => Some(*index),
                AssocSnap::Start => Some(0),
                AssocSnap::End => p.vertices.len().checked_sub(1),
                _ => None,
            };
            let Some((osnap, param, segment)) = index.and_then(|i| polyline_vertex_ref(p, i)) else { continue };
            flags |= 1 << slot;
            refs.push(OsnapRef { osnap, main: a.handle, segment, param, point, other: None });
            continue;
        }
        if !whole_object_ref(&ent.kind) {
            continue;
        }
        let (osnap, param, other) = match &a.snap {
            // AutoCAD marks a curve's start with osnap 13 and its end with osnap 1 (group 72).
            AssocSnap::Start => (if matches!(ent.kind, EntityKind::Point(_)) { 1 } else { 13 }, 0.0, None),
            AssocSnap::End => (1, 1.0, None),
            AssocSnap::Vertex { .. } => (1, 0.0, None),
            AssocSnap::Mid => (2, 0.0, None),
            AssocSnap::Center => (if matches!(ent.kind, EntityKind::Point(_)) { 4 } else { 3 }, 0.0, None),
            AssocSnap::OnCircle { angle } => (10, *angle, None),
            AssocSnap::Intersection { other } => {
                if !d.entity(*other).is_some_and(|o| whole_object_ref(&o.kind)) {
                    continue;
                }
                (6, 0.0, Some(*other))
            }
        };
        flags |= 1 << slot;
        refs.push(OsnapRef { osnap, main: a.handle, segment: 0, param, point, other });
    }
    (flags, refs)
}

/// The single standard reference of a radial or diametric dimension: the circle or arc it
/// measures, by its centre, with associativity flag 2. AutoCAD writes radial and diametric
/// dimensions that way: the one reference names the geometry, whose radius or diameter the
/// dimension then follows. Returns no flags and no references when the association does not name
/// a circle or arc, so such a dimension is saved unassociated rather than pointing at nothing.
fn radial_ref(d: &Drawing, assoc: &[DimAssoc]) -> (i64, Vec<OsnapRef>) {
    for a in assoc {
        let Some(ent) = d.entity(a.handle) else { continue };
        let centre = match &ent.kind {
            EntityKind::Circle(c) => c.center.xy(),
            EntityKind::Arc(arc) => arc.center.xy(),
            _ => continue,
        };
        if !centre.is_finite() {
            continue;
        }
        return (2, vec![OsnapRef { osnap: 3, main: a.handle, segment: 0, param: 0.0, point: centre.to3(0.0), other: None }]);
    }
    (0, Vec::new())
}

/// Layouts with viewports but without the paper-space viewport (id 1, the sheet itself), keyed
/// by their first viewport. AutoCAD and DWG take a layout's first viewport as its paper-space
/// viewport (DWG does not store viewport ids; readers number them in order), so a layout made in
/// CADaddy, whose paper-space viewport is implicit, gets one written ahead of its viewports.
fn paper_views(d: &Drawing) -> HashMap<Handle, usize> {
    let mut out = HashMap::new();
    'layouts: for (i, l) in d.layouts.iter().enumerate() {
        let mut first = None;
        for e in l.entities.iter() {
            if let EntityKind::Viewport(v) = &e.kind {
                if v.id == 1 {
                    continue 'layouts;
                }
                first.get_or_insert(e.handle);
            }
        }
        if let Some(h) = first {
            out.insert(h, i);
        }
    }
    out
}

/// A layout's entities with its paper-space viewport (id 1) first. DWG stores no viewport ids and
/// readers number a layout's viewports in order, so the sheet must lead even when the draw order
/// (SORTENTS) put it behind a model viewport; otherwise that viewport becomes the sheet.
fn sheet_first(l: &Layout) -> Vec<&Entity> {
    let sheet = |e: &&Entity| matches!(&e.kind, EntityKind::Viewport(v) if v.id == 1);
    let all = || l.entities.iter().map(|e| e.as_ref());
    all().filter(sheet).chain(all().filter(|e| !sheet(e))).collect()
}

/// Paper units per paper-space unit of layout `l`: its custom plot scale, so the sheet is as
/// large in paper space as it plots. 1 when it is scaled to fit or the scale is unusable.
fn sheet_scale(l: &cadaddy_doc::Layout) -> f64 {
    let s = l.page.scale;
    if l.page.scale_to_fit || !(s.is_finite() && (1e-6..=1e6).contains(&s)) { 1.0 } else { s }
}

/// The paper-space viewport (id 1) of the layout whose first viewport is `e`, if it needs one
/// ([`paper_views`]): the whole sheet, viewed 1:1. Marked with CADaddy xdata so that our reader
/// leaves it implicit again.
fn paper_view(w: &mut W, d: &Drawing, e: &Entity, owner: &str, cx: &Ctx) {
    let Some(l) = cx.paper_views.get(&e.handle).and_then(|i| d.layouts.get(*i)) else { return };
    // The sheet as large in paper space as it plots: its custom plot scale (groups 142/143)
    // shrinks it (a 420 mm sheet at 49.6 mm per unit is 8.47 units wide).
    let (size, center) = cadaddy_render::paper::sheet(d, &l.name).map_or((Vec2::new(12.0, 9.0), Vec2::new(6.0, 4.5)), |s| {
        let size = s.size / sheet_scale(l);
        (size, s.origin + size * 0.5)
    });
    let h = w.h();
    w.s(0, "VIEWPORT");
    w.s(5, h);
    w.s(330, owner);
    w.s(100, "AcDbEntity");
    w.i(67, 1);
    w.s(8, "0");
    w.s(100, "AcDbViewport");
    w.p(10, center.to3(0.0));
    w.f(40, size.x);
    w.f(41, size.y);
    w.i(68, 1);
    w.i(69, 1);
    w.p2(12, center);
    w.f(45, size.y);
    w.i(90, 32768);
    w.s(1001, dxf_ext::APP);
    w.s(1000, dxf_ext::PAPER_VIEW);
}

/// The VPORT table: the `*Active` model space tiles (one viewport on the extents when there is no
/// tiled configuration) and the saved configurations, each tile a record, the current one first.
fn vport_table(w: &mut W, d: &Drawing, ext: Bounds2) {
    // An untiled view's twist: the lone `*Active` tile the editor keeps for it.
    let twist = d
        .vports
        .iter()
        .find(|c| c.is_active() && c.tiles.len() == 1)
        .and_then(|c| c.tiles.first())
        .map_or(0.0, |t| cadaddy_geom::norm_angle(t.twist));
    // The extents fitted as the turned view sees them.
    let (center, height) = if ext.is_empty() {
        (Vec2::new(6.0, 4.5), 9.0)
    } else if twist == 0.0 {
        (ext.center(), (ext.height() * 1.1).max(1e-6))
    } else {
        let corners = [ext.min, Vec2::new(ext.max.x, ext.min.y), ext.max, Vec2::new(ext.min.x, ext.max.y)];
        let r = Bounds2::from_points(corners.map(|p| p.rotate(twist)));
        let height = r.height() * 1.1;
        (r.center().rotate(-twist), if height.is_finite() { height.max(1e-6) } else { 9.0 })
    };
    let single = VportTile { min: Vec2::ZERO, max: Vec2::new(1.0, 1.0), center, height, aspect: 1.6, twist };
    let tiled = d.vports.iter().find(|c| c.is_active() && c.tiles.len() > 1);
    let mut records: Vec<(&str, &VportTile)> = match tiled {
        Some(c) => c.tiles.iter().map(|t| (VportConfig::ACTIVE, t)).collect(),
        None => vec![(VportConfig::ACTIVE, &single)],
    };
    records.extend(d.vports.iter().filter(|c| !c.is_active() && !c.name.is_empty()).flat_map(|c| c.tiles.iter().map(|t| (c.name.as_str(), t))));
    let th = table_head(w, "VPORT", records.len());
    let finite = |p: Vec2, or: Vec2| if p.is_finite() { p } else { or };
    for (name, t) in records {
        record_head(w, "VPORT", name, &th, "AcDbViewportTableRecord");
        w.s(2, name);
        w.i(70, 0);
        w.p2(10, finite(t.min, Vec2::ZERO));
        w.p2(11, finite(t.max, Vec2::new(1.0, 1.0)));
        // The view centre in display coordinates, turned by the twist.
        let twist = if t.twist.is_finite() { cadaddy_geom::norm_angle(t.twist) } else { 0.0 };
        w.p2(12, dxf_ext::model_center_to_dcs(finite(t.center, Vec2::ZERO), twist));
        // Snap grid origin and rotation (SNAPBASE, SNAPANG in degrees): R13+ files keep them here.
        w.p2(13, d.header.point("SNAPBASE").map(|p| p.xy()).filter(|p| p.is_finite()).unwrap_or(Vec2::ZERO));
        w.p2(14, d.header.snap_unit());
        w.p2(15, d.header.grid_unit());
        w.p(16, Vec3::Z);
        w.p(17, Vec3::ZERO);
        w.f(40, if t.height.is_finite() && t.height > 0.0 { t.height } else { 1.0 });
        w.f(41, if t.aspect.is_finite() && t.aspect > 0.0 { t.aspect } else { 1.0 });
        w.f(42, 50.0);
        w.f(50, d.header.f64("SNAPANG", 0.0));
        // View twist (degrees), within one turn so a hostile value writes a sane angle.
        w.f(51, if t.twist.is_finite() { cadaddy_geom::norm_angle(t.twist).to_degrees() } else { 0.0 });
    }
    w.s(0, "ENDTAB");
}

fn table_head(w: &mut W, name: &str, count: usize) -> String {
    let h = w.h_kept(&format!("TABLE/{}", name.to_ascii_uppercase()));
    w.s(0, "TABLE");
    w.s(2, name);
    w.s(5, h.clone());
    w.s(330, "0");
    w.s(100, "AcDbSymbolTable");
    w.i(70, count as i64);
    h
}

/// A table record's first groups; `name` (its name, or a shape style's file) keys the handle the
/// file gave it.
fn record_head(w: &mut W, kind: &str, name: &str, owner: &str, subclass: &str) -> String {
    let h = w.h_kept(&format!("{kind}/{}", name.to_ascii_uppercase()));
    w.s(0, kind);
    w.s(if kind == "DIMSTYLE" { 105 } else { 5 }, h.clone());
    w.s(330, owner);
    w.s(100, "AcDbSymbolTableRecord");
    w.s(100, subclass);
    h
}

/// Write a drawing as ASCII DXF.
/// The drawing as R2000 ASCII DXF.
pub fn write(d: &Drawing) -> String {
    cadaddy_dxf::write_ascii(&tags(d, Version::R2000))
}

/// How a DXF declaring `version` is written (the file's own groups).
pub(crate) fn job(version: Version) -> crate::dxf_post::Job {
    crate::dxf_post::Job { version, target: version, dwg: false, bridge: false }
}

/// The drawing's DXF tags, declaring `version` in `$ACADVER`.
pub fn tags(d: &Drawing, version: Version) -> Vec<Tag> {
    crate::dxf_post::tags(&Views::of(d), job(version))
}

/// The tags CADaddy's own DWG codec encodes into a `version` DWG.
pub(crate) fn dwg_tags(d: &Drawing, version: Version) -> Vec<Tag> {
    crate::dxf_post::tags(&Views::of(d), crate::dxf_post::Job { dwg: true, ..job(version) })
}

/// The writing of the R2000 DXF the DWG bridge converts to a `dwg` version DWG: its entity types
/// are the DWG version's (MULTILEADER from 2007).
pub(crate) fn bridge_job(dwg: Version) -> crate::dxf_post::Job {
    crate::dxf_post::Job { version: Version::R2000, target: dwg, dwg: true, bridge: true }
}

/// The version the DWG bridge reads the drawing's kept objects as: the version of the file they
/// were read from ([`cadaddy_doc::foreign::Foreign::version`]) when it is newer than the bridge's
/// R2000. Several of them (render settings, fields) are read differently by version: read as
/// R2000, a 2013 or later file's mental ray render settings came out a class version too high
/// (the ODA File Converter then refuses the whole DWG), RapidRT settings from a 2013 file a
/// version too low, and a field lost its flags and cached value. The bridge's text is ASCII
/// (other characters as `\U+XXXX`), which every version reads alike. `None`: read as R2000.
pub(crate) fn bridge_kept_version(d: &Drawing) -> Option<Version> {
    d.foreign.version.as_deref().and_then(Version::for_acadver).filter(|v| *v > Version::R2000)
}

/// The DXF the DWG bridge converts to a `dwg` version DWG ([`dwg_bridge_from`]).
pub(crate) fn dwg_bridge(d: &Drawing, dwg: Version) -> (Vec<u8>, Vec<String>, usize) {
    let views = Views::of(d);
    let mut plan = crate::dxf_post::Plan::new(&views, bridge_job(dwg));
    dwg_bridge_from(d, &mut plan, dwg)
}

/// The DXF the DWG bridge converts ([`bridge_job`]), written from `plan` (counted already, so a
/// drawing too big is refused before this). Binary DXF (the converter reads it in about two
/// thirds of the time of ASCII, and it is smaller and quicker to write), with the LTYPE table's
/// names and its group-code count (binary DXF has no lines to count them by). Made as the groups
/// come, never held as a list (only a drawing with other programs' custom records is: they are
/// moved into a kept dictionary first).
pub(crate) fn dwg_bridge_from(d: &Drawing, plan: &mut crate::dxf_post::Plan, dwg: Version) -> (Vec<u8>, Vec<String>, usize) {
    // Binary is faster for the bridge, but the materials it passes on (entities' and layers'
    // group 347, and the MATERIAL colours) are read from text: a drawing with materials goes as
    // text (tester 0.7.7e: through DWG the assignments were lost and colours came back white).
    let uses_materials = !d.materials.is_empty()
        || d.layers.iter().any(|l| l.material.is_some())
        || d.model.iter().chain(d.layouts.iter().flat_map(|l| l.entities.iter())).any(|e| e.common.material.is_some());
    // A drawing with other programs' proxies goes as text too: the bridge reads the DXF's CLASS
    // records, by which each proxy names its class, from the text (`cadaddy_dwg`).
    let as_text = uses_materials || has_proxies(d);
    let encoder = || if as_text { cadaddy_dxf::Encoder::ascii(false) } else { cadaddy_dxf::Encoder::binary(false, true) };
    let write = |tags: &[Tag]| {
        let mut enc = encoder();
        let mut out = Vec::with_capacity(tags.len() * 12);
        enc.start(&mut out);
        tags.iter().for_each(|t| enc.put(t, &mut out));
        out
    };
    let mut names = Vec::new();
    let mut names_done = false;
    let mut in_ltype = false;
    let mut in_mtext = false;
    let kept = bridge_kept_version(d);
    let mut acadver_next = false;
    // The LTYPE table's names, then the groups as the bridge reads them: subclass markers it
    // spells otherwise, (binary) MTEXT carets decoded, and `$ACADVER` the kept objects' version
    // ([`bridge_kept_version`]).
    let mut each = |t: &Tag| -> Option<Tag> {
        if std::mem::take(&mut acadver_next)
            && t.code == 1
            && let Some(v) = kept
        {
            return Some(Tag::s(1, v.code()));
        }
        match t.code {
            9 => acadver_next = kept.is_some() && t.str() == "$ACADVER",
            0 => {
                let s = t.str();
                // The LTYPE table ends: no more names (the rest is not read).
                if !names.is_empty() && s == "ENDTAB" {
                    names_done = true;
                }
                in_ltype = !names_done && s == "LTYPE";
                in_mtext = s == "MTEXT";
                // Proxy type names as the bridge reader spells them (it matches them exactly);
                // an ordinary DXF keeps the source's spelling.
                for name in ["ACAD_PROXY_ENTITY", "ACAD_PROXY_OBJECT"] {
                    if s != name && s.trim().eq_ignore_ascii_case(name) {
                        return Some(Tag::s(0, name));
                    }
                }
            }
            2 if in_ltype => {
                names.push(t.str());
                in_ltype = false;
            }
            100 => return bridge_marker(t),
            1 | 3 if in_mtext && !as_text => return mtext_carets_decoded(t),
            _ => {}
        }
        None
    };
    // Other programs' objects the bridge would give back otherwise than they were read get a
    // shadow (`dwg_keep::shadows`); worked out from the kept objects first, so a drawing without
    // any is still written as it comes.
    let shadows = crate::dwg_keep::shadows(d, dwg.code());
    let custom = has_custom(d);
    if !custom && shadows.is_empty() {
        let mut enc = encoder();
        let mut out = Vec::new();
        enc.start(&mut out);
        let mut count = 0usize;
        plan.write(&mut |t| {
            match each(t) {
                Some(t) => enc.put(&t, &mut out),
                None => enc.put(t, &mut out),
            }
            count += 1;
            true
        });
        return (out, names, count);
    }
    let mut tags = Vec::with_capacity(plan.groups());
    plan.write(&mut |t| {
        tags.push(each(t).unwrap_or_else(|| t.clone()));
        true
    });
    let dxf = write(&tags);
    // Other programs' custom entities and objects, which the DWG writer can't write from their
    // DXF groups, go in a kept dictionary of XRECORDs instead (`dwg_keep`; reading the DWG back
    // puts them where they were). Only a drawing with such data is checked.
    let take = if custom { cadaddy_dwg::custom_records(&dxf) } else { std::collections::HashSet::new() };
    if let Some((kept, _)) = crate::dwg_keep::stash_tags(&tags, &take, &shadows) {
        return (write(&kept), names, kept.len());
    }
    (dxf, names, tags.len())
}

/// The object types the DWG writer reads from a DXF itself (acadrust 0.6's DXF reader).
const DWG_NATIVE_OBJECTS: &[&str] = &[
    "ACAD_PROXY_OBJECT",
    "ACDBDICTIONARYWDFLT",
    "ACDBFIELD",
    "ACDBFIELDLIST",
    "ACDBPLACEHOLDER",
    "DBCOLOR",
    "DGNDEFINITION",
    "DICTIONARY",
    "DICTIONARYVAR",
    "DWFDEFINITION",
    "FIELD",
    "FIELDLIST",
    "GEODATA",
    "GROUP",
    "IMAGEDEF",
    "IMAGEDEF_REACTOR",
    "LAYOUT",
    "MATERIAL",
    "MLEADERSTYLE",
    "MLINESTYLE",
    "PDFDEFINITION",
    "PLOTSETTINGS",
    "RASTERVARIABLES",
    "SCALE",
    "SORTENTSTABLE",
    "SPATIAL_FILTER",
    "TABLECONTENT",
    "TABLESTYLE",
    "VISUALSTYLE",
    "WIPEOUTVARIABLES",
    "XRECORD",
];

/// Whether `d` has other programs' custom data the DWG writer may not write itself: entities of
/// types outside the DXF Reference's, or kept objects of types it doesn't read. Only then is the
/// bridge DXF checked record by record (a second read of it).
fn has_custom(d: &Drawing) -> bool {
    let custom =
        |s: &cadaddy_doc::EntityStore| s.iter().any(|e| matches!(&e.kind, EntityKind::Unknown(u) if !cadaddy_dxf::is_entity_type(&u.dxf_type)));
    d.foreign.objects.iter().any(|o| !DWG_NATIVE_OBJECTS.iter().any(|n| n.eq_ignore_ascii_case(o.kind.trim())))
        || custom(&d.model)
        || d.layouts.iter().any(|l| custom(&l.entities))
        || d.blocks.values().any(|b| custom(&b.entities))
}

/// An MTEXT contents group (1 or 3) with its caret codes (`^I`, `^J`, `^ `) turned into the
/// characters (`None`: it has none). The bridge reads the binary DXF without decoding them (only
/// its ASCII reader does), so a tab or line break would be stored in the DWG as the two characters.
fn mtext_carets_decoded(t: &Tag) -> Option<Tag> {
    let s = t.str();
    s.contains('^').then(|| Tag::s(t.code, crate::dxf_read::mtext_dxf::decode_contents(&s)))
}

/// A subclass marker the DWG bridge knows by another spelling (it matches them exactly), as it
/// spells it (`None`: any other). AutoCAD writes a dynamic block lookup parameter's as
/// `AcDbBlockLookUpParameter`, the bridge reads `AcDbBlockLookupParameter`; otherwise the
/// parameter loses its name and its lookup action in the DWG, and AutoCAD's lookups stop working.
/// Whether `d` holds other programs' proxy objects or entities (ACAD_PROXY_OBJECT,
/// ACAD_PROXY_ENTITY).
fn has_proxies(d: &Drawing) -> bool {
    let proxy = |k: &str| ["ACAD_PROXY_ENTITY", "ACAD_PROXY_OBJECT"].iter().any(|n| k.trim().eq_ignore_ascii_case(n));
    let store = |s: &cadaddy_doc::EntityStore| s.iter().any(|e| matches!(&e.kind, EntityKind::Unknown(u) if proxy(&u.dxf_type)));
    d.foreign.objects.iter().any(|o| proxy(&o.kind))
        || store(&d.model)
        || d.layouts.iter().any(|l| store(&l.entities))
        || d.blocks.values().any(|b| store(&b.entities))
}

fn bridge_marker(t: &Tag) -> Option<Tag> {
    t.str().trim().eq_ignore_ascii_case("AcDbBlockLookupParameter").then(|| Tag::s(100, "AcDbBlockLookupParameter"))
}

/// The drawing as the writer writes it: without an in-place block edit in progress (the drawing
/// as before it), and as saved with its xrefs ([`crate::dxf_xref::saved_view`]: the post-passes
/// see this one).
pub(crate) struct Views<'a> {
    committed: std::borrow::Cow<'a, Drawing>,
    saved: Option<Drawing>,
}

impl<'a> Views<'a> {
    pub(crate) fn of(d: &'a Drawing) -> Self {
        let committed = d.committed();
        let saved = crate::dxf_xref::saved_view(&committed);
        Views { committed, saved }
    }
    pub(crate) fn committed(&self) -> &Drawing {
        &self.committed
    }
    /// The drawing as saved (xref contents left out).
    pub(crate) fn saved(&self) -> &Drawing {
        self.saved.as_ref().unwrap_or(&self.committed)
    }
}

/// What a pass of [`emit`] leaves.
pub(crate) struct Emitted {
    /// The next free handle.
    pub seed: u64,
    /// Persistent reactors the writer planned, by source: also for sources it doesn't write
    /// itself (entities of types CADaddy doesn't model), which [`crate::dxf_raw::Finisher`] puts
    /// back.
    pub reactors: HashMap<Handle, Vec<String>>,
}

/// Make the drawing's DXF records, declaring `version` in `$ACADVER`, with what `target` (the
/// version the file ends up in: `version`, or the DWG version the bridge writes) has, handing
/// them to `out` as they are made (the post-passes come after: [`crate::dxf_post`]). The handle
/// seed is left `0` for them; the next free handle is returned, with the reactors planned.
pub(crate) fn emit(v: &Views, version: Version, target: Version, dwg: bool, bridge: bool, out: Records) -> Emitted {
    let d: &Drawing = v.committed();
    // Structural handles start above every entity handle.
    let mut w = W::new(d.handseed.max(0x100).saturating_add(0x1000));
    w.out = Some(out);
    w.reactors = hatch_reactors(d);
    w.plain_text = bridge;
    w.kept = (*d.kept_handles).clone();
    w.used = std::iter::once(&d.model)
        .chain(d.layouts.iter().map(|l| &l.entities))
        .chain(d.blocks.values().map(|b| &b.entities))
        .flat_map(|st| st.iter().map(|e| e.handle.0))
        .collect();
    // Group members: the GROUP objects list those written.
    w.watch = d.groups.iter().flat_map(|g| g.members.iter().map(|m| m.hex())).collect();
    // Group handles first: each member lists its groups among its persistent reactors.
    let group_handles: Vec<String> =
        d.groups.iter().filter(|g| !g.name.is_empty()).map(|g| w.h_kept(&format!("GROUP/{}", g.name.to_ascii_uppercase()))).collect();
    for (g, h) in d.groups.iter().filter(|g| !g.name.is_empty()).zip(&group_handles) {
        for m in &g.members {
            let r = w.reactors.entry(*m).or_default();
            if !r.contains(h) {
                r.push(h.clone());
            }
        }
    }
    // Pre-allocate handles for block records.
    let paper_layouts = d.paper_space_layouts();
    let ms_br = w.h_kept("BLOCK_RECORD/*MODEL_SPACE");
    // The geographic location: model space's extension dictionary and its GEODATA object.
    let geo_handles: Option<(String, String)> = d.geo.as_ref().filter(|g| g.is_valid()).map(|_| (w.h(), w.h()));
    // Xrefs are saved as references: without their objects and the symbols that came with them.
    let d = v.saved();
    let ps_brs: Vec<(String, String, &Layout)> = paper_layouts
        .iter()
        .enumerate()
        .map(|(i, l)| (if i == 0 { "*Paper_Space".to_string() } else { format!("*Paper_Space{}", i - 1) }, String::new(), *l))
        .collect();
    let ps_brs: Vec<(String, String, &Layout)> = ps_brs
        .into_iter()
        .map(|(n, _, l)| {
            let h = w.h_kept(&format!("BLOCK_RECORD/{}", n.to_ascii_uppercase()));
            (n, h, l)
        })
        .collect();
    let dim_plan = dim_block_plan(d);
    let mut user_blocks: Vec<(String, String, &Block)> = d
        .blocks
        .values()
        .filter(|b| !dim_plan.skip.contains(&b.name.to_ascii_uppercase()))
        .map(|b| (b.name.clone(), String::new(), b.as_ref()))
        .collect();
    user_blocks.iter_mut().for_each(|b| b.1 = format!("{:X}", 0));
    let user_blocks: Vec<(String, String, &Block)> = user_blocks
        .into_iter()
        .map(|(n, _, b)| {
            let h = w.h_kept(&format!("BLOCK_RECORD/{}", n.to_ascii_uppercase()));
            (n, h, b)
        })
        .collect();
    let frozen_341 = version < Version::R2004 && !bridge;
    let mut cx = Ctx { paper_views: paper_views(d), target, dwg, bridge, write_fields: true, frozen_341, ..Ctx::default() };
    cx.block_records = user_blocks.iter().map(|(n, h, _)| (n.to_ascii_uppercase(), h.clone())).collect();
    // Dimension blocks.
    let mut dim_defs: Vec<(String, String, Vec<Entity>)> = Vec::new(); // filled below
    let mut n = 1;
    let mut reused_handles = std::collections::HashSet::new();
    let all_spaces: Vec<&EntityStore> = std::iter::once(&d.model).chain(d.layouts.iter().map(|l| &l.entities)).collect();
    for st in &all_spaces {
        for e in st.iter() {
            if let EntityKind::Dimension(dm) = &e.kind {
                let reused = dim_plan.reuse.get(&e.handle);
                let ents: Vec<Entity>;
                let name = match reused {
                    // A dimension still linked to the block it was read with hasn't changed since
                    // (edits drop the link, and the screen draws that block): the block is written
                    // as read, so other programs show it as they drew it.
                    Some(b) if !b.entities.is_empty() => {
                        ents = b.entities.iter().map(|x| x.as_ref().clone()).collect();
                        reused_handles.extend(ents.iter().map(|x| x.handle).filter(|h| h.0 != 0));
                        b.name.clone()
                    }
                    Some(b) => {
                        let mut fresh = dim_block_entities(d, dm, &e.common.layer);
                        reuse_handles(&mut fresh, b, &mut reused_handles);
                        ents = fresh;
                        b.name.clone()
                    }
                    None => {
                        ents = dim_block_entities(d, dm, &e.common.layer);
                        let mut name = format!("*D{n}");
                        while d.block(&name).is_some() {
                            n += 1;
                            name = format!("*D{n}");
                        }
                        n += 1;
                        name
                    }
                };
                let brh = w.h();
                cx.dim_blocks.insert(e.handle, name.clone());
                dim_defs.push((name, brh, ents));
            }
        }
    }
    // Dimensions inside block definitions (a -BLOCK of model dimensions, a nested detail): one
    // whose own geometry block isn't written gets a fresh one, or readers drop it as invalid.
    for b in d.blocks.values().filter(|b| !dim_plan.skip.contains(&b.name.to_ascii_uppercase())) {
        for e in b.entities.iter() {
            let EntityKind::Dimension(dm) = &e.kind else { continue };
            let written = dm.block.as_deref().is_some_and(|n| d.block(n).is_some() && !dim_plan.skip.contains(&n.to_ascii_uppercase()));
            if written || cx.dim_blocks.contains_key(&e.handle) {
                continue;
            }
            let ents = dim_block_entities(d, dm, &e.common.layer);
            let mut name = format!("*D{n}");
            while d.block(&name).is_some() {
                n += 1;
                name = format!("*D{n}");
            }
            n += 1;
            let brh = w.h();
            cx.dim_blocks.insert(e.handle, name.clone());
            dim_defs.push((name, brh, ents));
        }
    }
    // Every entity, including block contents (for arrows, tables and overrides).
    let every: Vec<&Entity> = all_spaces
        .iter()
        .flat_map(|s| s.iter().map(|e| e.as_ref()))
        .chain(d.blocks.values().flat_map(|b| b.entities.iter().map(|e| e.as_ref())))
        .collect();
    // Arrowhead blocks: user blocks by name, otherwise generated from our own geometry.
    let mut arrow_names: Vec<String> = Vec::new();
    for s in &d.dim_styles {
        arrow_names.extend([s.arrow_block.clone(), s.arrow_block1.clone(), s.arrow_block2.clone(), s.leader_arrow_block.clone()]);
    }
    for e in &every {
        // Multileaders' own arrowheads.
        if let EntityKind::MLeader(m) = &e.kind
            && let Some(a) = &m.arrow
        {
            arrow_names.push(a.clone());
        }
        if let EntityKind::Dimension(dm) = &e.kind {
            for (k, v) in &dm.overrides {
                let Some(f) = DimStyle::field_name(k).filter(|f| f.starts_with("arrowBlock") || *f == "leaderArrowBlock") else { continue };
                if let Some(s) = dxf_ext::canonical(f, v).as_ref().and_then(|v| v.as_str()) {
                    arrow_names.push(s.to_string());
                }
            }
        }
    }
    let mut arrow_defs: Vec<(String, String, Vec<Entity>)> = Vec::new();
    for name in arrow_names {
        let key = name.trim().to_ascii_uppercase();
        if key.is_empty() || cx.arrows.contains_key(&key) {
            continue;
        }
        if let Some((_, h, _)) = user_blocks.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name.trim())) {
            cx.arrows.insert(key, h.clone());
            continue;
        }
        let Some((bname, kind)) = dxf_ext::arrow_block_name(&name) else { continue };
        let existing = arrow_defs.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(&bname)).map(|(_, h, _)| h.clone());
        let existing = existing.or_else(|| user_blocks.iter().find(|(n, _, _)| n.eq_ignore_ascii_case(&bname)).map(|(_, h, _)| h.clone()));
        let h = match existing {
            Some(h) => h,
            None => {
                let h = w.h();
                arrow_defs.push((bname, h.clone(), arrow_block_entities(kind)));
                h
            }
        };
        cx.arrows.insert(key, h);
    }
    // Table blocks (`*T`).
    let mut table_defs: Vec<(String, String, Vec<Entity>)> = Vec::new();
    let mut tn = 1;
    for e in &every {
        if let EntityKind::Table(t) = &e.kind {
            if cx.tables.contains_key(&e.handle) {
                continue;
            }
            let mut name = format!("*T{tn}");
            while d.block(&name).is_some() {
                tn += 1;
                name = format!("*T{tn}");
            }
            tn += 1;
            let brh = w.h();
            cx.tables.insert(e.handle, (name.clone(), brh.clone()));
            let fields = crate::dxf_table::plan_fields(t, || w.h());
            if !fields.is_empty() {
                cx.fields.insert(e.handle, fields);
            }
            table_defs.push((name, brh, table_block_entities(d, t, &e.common.layer)));
        }
    }
    // Image definitions (IMAGEDEF objects) of raster images anywhere in the drawing.
    cx.images = crate::dxf_image::plan(every.iter().copied(), || w.h());
    cx.underlays = crate::dxf_underlay::plan(every.iter().copied(), || w.h());
    cx.mlines = crate::dxf_mline::plan(d, every.iter().copied(), || w.h());
    // DIMASSOC objects of associative dimensions in model and paper space.
    for st in &all_spaces {
        for e in st.iter() {
            if let EntityKind::Dimension(dm) = &e.kind {
                let (flags, refs) = std_assoc_refs(d, dm);
                if !refs.is_empty() {
                    let assoc = AssocObj { xdict: w.h(), handle: w.h(), flags, refs };
                    // Source geometry must name the DIMASSOC as well, or other readers do not
                    // follow later edits. Both objects of an intersection need the reactor.
                    for source in assoc.refs.iter().flat_map(|r| std::iter::once(r.main).chain(r.other)) {
                        // common_x already gives the dimension its own DIMASSOC reactor.
                        if source == e.handle {
                            continue;
                        }
                        let reactors = w.reactors.entry(source).or_default();
                        if !reactors.contains(&assoc.handle) {
                            reactors.push(assoc.handle.clone());
                        }
                    }
                    cx.assoc.insert(e.handle, assoc);
                }
            }
        }
    }
    // XCLIP boundaries of clipped block references.
    for e in every.iter() {
        if let EntityKind::Insert(i) = &e.kind
            && i.clip.as_ref().is_some_and(|c| c.boundary.len() >= 3)
        {
            let (xdict, filters, filter) = (w.h(), w.h(), w.h());
            let inverted = i.clip.as_ref().is_some_and(|c| c.inverted).then(|| (w.h(), w.h()));
            cx.xclips.insert(e.handle, XclipObj { xdict, filters, filter, inverted });
        }
    }
    let default_table_style = [TableStyle::default()];
    let table_styles: &[TableStyle] = if d.table_styles.is_empty() { &default_table_style } else { &d.table_styles };
    cx.table_styles = table_styles.iter().map(|s| (s.name.clone(), w.h())).collect();
    let default_mleader_style = [MLeaderStyle::default()];
    let mleader_styles: &[MLeaderStyle] = if d.mleader_styles.is_empty() { &default_mleader_style } else { &d.mleader_styles };
    cx.mleader_styles = mleader_styles.iter().map(|s| (s.name.clone(), w.h())).collect();
    let root_dict = w.h_kept("DICT/");
    let group_dict = w.h_kept("DICT/ACAD_GROUP");
    let layout_dict = w.h_kept("DICT/ACAD_LAYOUT");
    let table_style_dict = w.h_kept("DICT/ACAD_TABLESTYLE");
    // CADaddy data in XRECORDs of the named object dictionary: (key, handle, text chunks).
    let mut xrecords: Vec<(&str, String, Vec<String>)> = Vec::new();
    // The drawing's own next handle: table records and objects are numbered above it, so
    // reading it back (instead of $HANDSEED) keeps their handles across saves (#495).
    xrecords.push((dxf_ext::HANDSEED_KEY, w.h(), vec![format!("{:X}", d.handseed)]));
    if let Some(json) = crate::dxf_table::all_cell_styles_json(&d.table_styles) {
        xrecords.push((dxf_ext::CELL_STYLES_KEY, w.h(), dxf_ext::json_chunks(&json)));
    }
    if let Some(name) = d.header.get("CMLEADERSTYLE").and_then(HVal::as_str) {
        xrecords.push((dxf_ext::MLEADER_STYLE_KEY, w.h(), vec![name.to_string()]));
    }
    if let Some(code) = d.header.get("DCTMAIN").and_then(HVal::as_str).filter(|c| !c.trim().is_empty()) {
        xrecords.push((dxf_ext::DCTMAIN_KEY, w.h(), vec![code.to_string()]));
    }
    if let Some(files) = d.header.get(dxf_ext::STANDARDS_KEY).and_then(HVal::as_str).filter(|s| !s.is_empty()) {
        xrecords.push((dxf_ext::STANDARDS_KEY, w.h(), dxf_ext::json_chunks(files)));
    }
    if let Some(data) = d.header.get(dxf_ext::SHEET_SET_KEY).and_then(HVal::as_str).filter(|s| !s.is_empty()) {
        xrecords.push((dxf_ext::SHEET_SET_KEY, w.h(), dxf_ext::json_chunks(data)));
    }
    if let Some(json) = dxf_ext::layer_eval_json(d) {
        xrecords.push((dxf_ext::LAYER_EVAL_KEY, w.h(), dxf_ext::json_chunks(&json)));
    }
    if let Some(chunks) = dxf_ext::constraint_chunks(&d.constraints, &d.parametric) {
        xrecords.push((dxf_ext::CONSTRAINTS_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::layer_state_chunks(&d.layer_states) {
        xrecords.push((dxf_ext::LAYER_STATES_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::layer_filter_chunks(d) {
        xrecords.push((dxf_ext::LAYER_FILTERS_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::building_spec_chunks(d) {
        xrecords.push((dxf_ext::BUILDING_SPEC_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::tours_chunks(d) {
        xrecords.push((dxf_ext::TOURS_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::bcf_chunks(d) {
        xrecords.push((dxf_ext::BCF_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::schedule4d_chunks(d) {
        xrecords.push((dxf_ext::SCHEDULE4D_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::parts_chunks(d) {
        xrecords.push((dxf_ext::PARTS_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::overrides_chunks(d) {
        xrecords.push((dxf_ext::OVERRIDES_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::agent_chunks(d) {
        xrecords.push((dxf_ext::AGENT_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::embedded_chunks(d) {
        xrecords.push((dxf_ext::EMBEDDED_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::bim_types_chunks(d) {
        xrecords.push((dxf_ext::BIM_TYPES_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::proj_rules_chunks(d) {
        xrecords.push((dxf_ext::PROJ_RULES_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::plot_stamp_chunks(d) {
        xrecords.push((dxf_ext::PLOT_STAMP_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::hidden_object_chunks(d) {
        xrecords.push((dxf_ext::HIDDEN_OBJECTS_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::plot_style_chunks(&d.plot_style_tables) {
        xrecords.push((dxf_ext::PLOT_STYLES_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::anno_chunks(d) {
        xrecords.push((dxf_ext::ANNOTATION_KEY, w.h(), chunks));
    }
    if let Some(chunks) = dxf_ext::sun_chunks(&d.sun) {
        xrecords.push((dxf_ext::SUN_KEY, w.h(), chunks));
    }
    // XRECORDs of other groups than text: drawing properties (DWGPROPS, as AutoCAD keeps them).
    let mut raw_xrecords: Vec<(&str, String, Vec<cadaddy_doc::RawTag>)> = Vec::new();
    if !d.properties.is_empty() {
        raw_xrecords.push((cadaddy_doc::dwgprops::KEY, w.h(), d.properties.to_tags()));
    }
    // The annotation scale list: the ACAD_SCALELIST dictionary of SCALE objects.
    let scale_dict = w.h_kept("DICT/ACAD_SCALELIST");
    let scales: Vec<(&cadaddy_doc::AnnoScale, String)> = d.scales.iter().filter(|s| s.is_valid()).map(|s| (s, w.h())).collect();
    // Plot style names used by layers and objects (Normal always), each a placeholder object.
    let pstyle_dict = w.h_kept("DICT/ACAD_PLOTSTYLENAME");
    let mut pstyle_names: Vec<String> = vec![cadaddy_doc::NORMAL_STYLE.to_string()];
    let named = d.layers.iter().map(|l| l.plot_style.as_str()).chain(every.iter().map(|e| e.common.plot_style.as_str()));
    for n in named {
        let n = n.trim();
        let logical = n.is_empty() || n.eq_ignore_ascii_case("bylayer") || n.eq_ignore_ascii_case("byblock");
        if !logical && pstyle_names.len() < dxf_ext::MAX_PLOT_STYLE_NAMES && !pstyle_names.iter().any(|x| x.eq_ignore_ascii_case(n)) {
            pstyle_names.push(n.to_string());
        }
    }
    let pstyles: Vec<(String, String)> = pstyle_names.into_iter().map(|n| (n, w.h())).collect();
    w.pstyles = pstyles.iter().map(|(n, h)| (n.to_ascii_uppercase(), h.clone())).collect();
    // Materials: Global, ByLayer, ByBlock and the drawing's, each a MATERIAL object.
    let material_dict = w.h_kept("DICT/ACAD_MATERIAL");
    let material_names = [cadaddy_doc::material::GLOBAL, cadaddy_doc::material::BY_LAYER, cadaddy_doc::material::BY_BLOCK]
        .into_iter()
        .chain(d.materials.iter().take(cadaddy_doc::material::MAX_MATERIALS).map(|m| m.name.as_str()))
        .map(str::to_ascii_uppercase)
        .collect::<Vec<_>>();
    for n in material_names {
        if !w.materials.contains_key(&n) {
            let h = w.h();
            w.materials.insert(n, h);
        }
    }
    let model_layout = w.h_kept("LAYOUT/MODEL");
    let layout_handles: Vec<String> = ps_brs.iter().map(|(_, _, l)| w.h_kept(&format!("LAYOUT/{}", l.name.to_ascii_uppercase()))).collect();

    // ---------------- HEADER ----------------
    w.s(0, "SECTION");
    w.s(2, "HEADER");
    w.s(9, "$ACADVER");
    w.s(1, version.code());
    w.s(9, "$DWGCODEPAGE");
    w.s(3, code_page(d, version));
    let ext = d.extents(&Space::Model);
    if !ext.is_empty() {
        w.s(9, "$EXTMIN");
        w.p(10, ext.min.to3(0.0));
        w.s(9, "$EXTMAX");
        w.p(10, ext.max.to3(0.0));
    }
    header_vars(&mut w, d);
    // Set by the post-passes, once every handle is given out.
    w.s(9, "$HANDSEED");
    w.s(5, "0");
    w.s(0, "ENDSEC");

    // ---------------- CLASSES ----------------
    w.s(0, "SECTION");
    w.s(2, "CLASSES");
    let mut classes = vec![
        ("TABLESTYLE", "AcDbTableStyle", 4095, false),
        ("MLEADERSTYLE", "AcDbMLeaderStyle", 4095, false),
        ("ACDBDICTIONARYWDFLT", "AcDbDictionaryWithDefault", 0, false),
        ("ACDBPLACEHOLDER", "AcDbPlaceHolder", 0, false),
    ];
    if !cx.tables.is_empty() {
        classes.push(("ACAD_TABLE", "AcDbTable", 1025, true));
    }
    if every.iter().any(|e| matches!(e.kind, EntityKind::Helix(_))) {
        classes.push(("HELIX", "AcDbHelix", 4095, true));
    }
    if !cx.assoc.is_empty() {
        classes.push(("DIMASSOC", "AcDbDimAssoc", 0, false));
    }
    if !cx.xclips.is_empty() {
        classes.push(("SPATIAL_FILTER", "AcDbSpatialFilter", 0, false));
    }
    if cx.native_mleader() && every.iter().any(|e| matches!(e.kind, EntityKind::MLeader(_))) {
        classes.push(("MULTILEADER", "AcDbMLeader", 1025, true));
    }
    if every.iter().any(|e| matches!(e.kind, EntityKind::Wipeout(_))) {
        classes.push(("WIPEOUT", "AcDbWipeout", 127, true));
    }
    for k in crate::dxf_underlay::Kind::ALL.into_iter().filter(|k| cx.underlays.has(*k)) {
        let [(entity, eclass), (def, dclass)] = k.classes();
        classes.push((entity, eclass, 4095, true));
        classes.push((def, dclass, 1153, false));
    }
    if !cx.images.is_empty() {
        classes.push(("IMAGE", "AcDbRasterImage", 127, true));
        classes.push(("IMAGEDEF", "AcDbRasterImageDef", 0, false));
        classes.push(("IMAGEDEF_REACTOR", "AcDbRasterImageDefReactor", 1, false));
        classes.push(("RASTERVARIABLES", "AcDbRasterVariables", 0, false));
    }
    classes.push(("SCALE", "AcDbScale", 0, false));
    if d.geo.as_ref().is_some_and(|g| g.is_valid()) {
        classes.push(("GEODATA", "AcDbGeoData", 4095, false));
    }
    for (dxf_name, cpp, proxy, is_entity) in classes {
        w.s(0, "CLASS");
        w.s(1, dxf_name);
        w.s(2, cpp);
        w.s(3, "ObjectDBX Classes");
        w.i(90, proxy);
        w.i(280, 0);
        w.i(281, i64::from(is_entity));
    }
    w.s(0, "ENDSEC");

    // ---------------- TABLES ----------------
    w.s(0, "SECTION");
    w.s(2, "TABLES");
    vport_table(&mut w, d, ext);
    // LTYPE. Embedded text and shapes point at STYLE records (340), which get their handles
    // in the STYLE table below: (tag position, style name, is a shape) are filled in there.
    let mut ltype_handles: HashMap<String, String> = HashMap::new();
    let mut ltype_style_refs: Vec<(usize, Option<String>, bool)> = Vec::new();
    let th = table_head(&mut w, "LTYPE", d.linetypes.len());
    for lt in &d.linetypes {
        let h = record_head(&mut w, "LTYPE", &lt.name, &th, "AcDbLinetypeTableRecord");
        ltype_handles.entry(lt.name.to_ascii_uppercase()).or_insert(h.clone());
        cx.ltypes.entry(lt.name.to_ascii_uppercase()).or_insert(h);
        w.s(2, &lt.name);
        w.i(70, if crate::dxf_xref::dependent(&lt.name) { 48 } else { 0 });
        w.s(3, &lt.description);
        w.i(72, 65);
        w.i(73, lt.pattern.len() as i64);
        w.f(40, lt.pattern_length());
        for el in &lt.pattern {
            w.f(49, el.length);
            // 74: 2 = text, 4 = shape, + 1 when the rotation is absolute (DXF Reference, LTYPE).
            // A shape loaded from a .lin file by name gets its number from its shape file.
            let number = el.shape.or_else(|| el.shape_name.as_ref().and_then(|_| cadaddy_render::linetype_text::resolve_shape(d, el)).map(|r| r.0));
            let (kind, shape) = match (&el.text, number) {
                (Some(_), _) => (2, 0),
                (None, Some(n)) => (4, n),
                (None, None) => (0, 0),
            };
            if kind == 0 {
                w.i(74, 0);
                continue;
            }
            w.i(74, kind | i64::from(el.absolute));
            w.i(75, i64::from(shape));
            ltype_style_refs.push((w.t.len(), el.style.clone(), kind == 4));
            w.s(340, "0");
            w.f(46, el.scale);
            w.f(50, el.rotation);
            w.f(44, el.offset.x);
            w.f(45, el.offset.y);
            if let Some(t) = &el.text {
                w.s(9, t.clone());
            }
        }
    }
    w.s(0, "ENDTAB");
    // LAYER
    let th = table_head(&mut w, "LAYER", d.layers.len());
    for l in &d.layers {
        let lh = record_head(&mut w, "LAYER", &l.name, &th, "AcDbLayerTableRecord");
        w.layers.insert(l.name.to_ascii_uppercase(), lh);
        w.s(2, &l.name);
        // 16 | 32: an xref's layer (`xref|name`), externally dependent and resolved.
        let xref = if crate::dxf_xref::dependent(&l.name) { 48 } else { 0 };
        w.i(70, i64::from(l.frozen) | if l.vp_freeze_new { 2 } else { 0 } | if l.locked { 4 } else { 0 } | xref);
        let aci = match l.color {
            Color::True(rgb) => i64::from(cadaddy_color::nearest_aci(rgb)),
            c => i64::from(c.to_aci()).clamp(1, 255),
        };
        w.i(62, if l.on { aci } else { -aci });
        if let Color::True(rgb) = l.color {
            w.i(420, i64::from(rgb.to_u32()));
        }
        w.s(6, &l.linetype);
        // The reader defaults a missing 290 to no-plot for Defpoints, so a plotting Defpoints says so.
        if !l.plot || l.name.eq_ignore_ascii_case("Defpoints") {
            w.i(290, i64::from(l.plot));
        }
        w.i(370, i64::from(l.lineweight.to_dxf()));
        let normal = w.pstyles.get(&cadaddy_doc::NORMAL_STYLE.to_ascii_uppercase()).cloned();
        if let Some(h) = w.pstyles.get(&l.plot_style.trim().to_ascii_uppercase()).cloned().or(normal) {
            w.s(390, h);
        }
        // The layer's material, Global when none is attached.
        let global = w.materials.get(&cadaddy_doc::material::GLOBAL.to_ascii_uppercase()).cloned();
        if let Some(h) = l.material.as_deref().and_then(|m| w.materials.get(&m.trim().to_ascii_uppercase())).cloned().or(global) {
            w.s(347, h);
        }
        if l.transparency > 0 {
            w.s(1001, dxf_ext::LAYER_TRANSPARENCY_APP);
            w.i(1071, dxf_ext::transparency_to_dxf(l.transparency));
        }
        if !l.description.is_empty() {
            // The first string is the layer standard's name, unused here.
            w.s(1001, dxf_ext::LAYER_DESCRIPTION_APP);
            w.s(1000, "");
            w.s(1000, dxf_ext::xdata_str(&l.description));
        }
    }
    w.s(0, "ENDTAB");
    // STYLE. Linetype shapes from a shape file that isn't a text style get an unnamed shape
    // style record (70 bit 1) naming the file.
    let mut shape_files: Vec<String> = Vec::new();
    // The shape files loaded for SHAPE (LOAD).
    for f in d.shape_files.iter().map(|f| f.trim()).filter(|f| !f.is_empty() && d.text_style(f).is_none()) {
        if !shape_files.iter().any(|x| x.eq_ignore_ascii_case(f)) {
            shape_files.push(f.to_string());
        }
    }
    for (_, style, shape) in &ltype_style_refs {
        let Some(f) = style.as_deref().map(str::trim).filter(|f| *shape && !f.is_empty() && d.text_style(f).is_none()) else { continue };
        if !shape_files.iter().any(|x| x.eq_ignore_ascii_case(f)) {
            shape_files.push(f.to_string());
        }
    }
    let th = table_head(&mut w, "STYLE", d.text_styles.len() + shape_files.len());
    for s in &d.text_styles {
        let h = record_head(&mut w, "STYLE", &s.name, &th, "AcDbTextStyleTableRecord");
        cx.styles.entry(s.name.to_ascii_uppercase()).or_insert(h);
        w.s(2, &s.name);
        // 70 bit 4: vertical; 71 bits 2/4: backwards / upside down.
        w.i(70, if s.vertical { 4 } else { 0 });
        w.f(40, s.height);
        w.f(41, s.width_factor);
        w.f(50, s.oblique.to_degrees());
        w.i(71, if s.backwards { 2 } else { 0 } | if s.upside_down { 4 } else { 0 });
        w.f(42, 0.2);
        // The built-in font goes out as `txt`, which every reader has, and a Linux font as its
        // Windows one with portable fonts; CADaddy's own name travels in `CADADDY` xdata
        // (`1000 FONT`, name) so the style reopens with it.
        let file =
            if s.font.eq_ignore_ascii_case("CADaddy Stroke") { "txt" } else { cadaddy_fonts::windows::written_font(&s.font, d.portable_fonts) };
        w.s(3, file);
        w.s(4, &s.big_font);
        if s.annotative {
            annotative_xdata(&mut w);
        }
        if file != s.font {
            w.s(1001, dxf_ext::APP);
            w.s(1000, "FONT");
            w.s(1000, dxf_ext::xdata_str(&s.font));
        }
    }
    let mut shape_handles: HashMap<String, String> = HashMap::new();
    for f in &shape_files {
        let h = record_head(&mut w, "STYLE", f, &th, "AcDbTextStyleTableRecord");
        shape_handles.insert(f.to_ascii_uppercase(), h);
        w.s(2, "");
        w.i(70, 1);
        w.f(40, 0.0);
        w.f(41, 1.0);
        w.f(50, 0.0);
        w.i(71, 0);
        w.f(42, 0.2);
        w.s(3, f.clone());
        w.s(4, "");
    }
    w.s(0, "ENDTAB");
    // Linetype text and shapes without a known style use Standard (else the first style).
    let fallback_style = cx.style("Standard").or_else(|| d.text_styles.first().and_then(|s| cx.style(&s.name))).unwrap_or_else(|| "0".into());
    for (pos, style, shape) in ltype_style_refs {
        let name = style.as_deref().map(str::trim).unwrap_or_default();
        let h = shape.then(|| shape_handles.get(&name.to_ascii_uppercase()).cloned()).flatten().or_else(|| cx.style(name));
        if let Some(t) = w.t.get_mut(pos) {
            *t = Tag::s(340, h.unwrap_or_else(|| fallback_style.clone()));
        }
    }
    // VIEW: named views (DXF Reference, VIEW). A view's layer state is CADaddy xdata.
    let th = table_head(&mut w, "VIEW", d.views.len());
    for v in &d.views {
        record_head(&mut w, "VIEW", &v.name, &th, "AcDbViewTableRecord");
        w.s(2, &v.name);
        w.i(70, i64::from(v.layout.is_some()));
        w.f(40, v.height);
        // The view centre in display coordinates, turned by the twist (a camera's view keeps it as
        // is, as the reader does).
        let twist = if v.twist.is_finite() { cadaddy_geom::norm_angle(v.twist) } else { 0.0 };
        w.p2(10, if v.camera.is_some() { v.center } else { dxf_ext::model_center_to_dcs(v.center, twist) });
        w.f(41, v.width);
        // A camera's view: its target, the direction to the camera at full length, its lens.
        match v.camera {
            Some(c) => {
                w.p(11, c.position - c.target);
                w.p(12, c.target);
                w.f(42, c.lens);
            }
            None => {
                w.p(11, v.dir.filter(|d| d.is_finite() && d.len() > 1e-12).unwrap_or(Vec3::Z));
                w.p(12, Vec3::ZERO);
                w.f(42, 50.0);
            }
        }
        w.f(43, 0.0);
        w.f(44, 0.0);
        // Within one turn, so a hostile twist writes a sane angle.
        w.f(50, cadaddy_geom::norm_angle(v.twist).to_degrees());
        w.i(71, 0);
        w.i(281, 0);
        // A UCS kept with the view: its origin and axes (a named one also by name, in xdata).
        w.i(72, i64::from(v.ucs.is_some()));
        if let Some(u) = &v.ucs {
            w.p(110, u.origin);
            w.p(111, u.x_axis);
            w.p(112, u.y_axis);
            w.i(79, 0);
            w.f(146, u.origin.z);
        }
        let background = v.background.map(|c| c.name());
        let ucs_name = v.ucs.as_ref().map(|u| u.name.as_str()).filter(|n| !n.is_empty());
        let xdata = [
            ("LAYERSTATE", v.layer_state.as_deref()),
            ("LAYOUT", v.layout.as_deref().filter(|l| !l.is_empty())),
            ("BACKGROUND", background.as_deref()),
            ("UCSNAME", ucs_name),
            ("CAMERA", v.camera.map(|_| "1")),
        ];
        if xdata.iter().any(|(_, x)| x.is_some()) {
            w.s(1001, dxf_ext::APP);
            for (key, value) in xdata {
                if let Some(value) = value {
                    w.s(1000, key);
                    w.s(1000, dxf_ext::xdata_str(value));
                }
            }
        }
    }
    w.s(0, "ENDTAB");
    // UCS: named user coordinate systems (DXF Reference, UCS).
    let th = table_head(&mut w, "UCS", d.ucss.len());
    for u in &d.ucss {
        record_head(&mut w, "UCS", &u.name, &th, "AcDbUCSTableRecord");
        w.s(2, &u.name);
        w.i(70, 0);
        w.p(10, u.origin);
        w.p(11, u.x_axis);
        w.p(12, u.y_axis);
        w.i(79, 0);
        w.f(146, 0.0);
    }
    w.s(0, "ENDTAB");
    let apps = ["ACAD", dxf_ext::APP, "AcadAnnotative", dxf_ext::LAYER_TRANSPARENCY_APP, dxf_ext::LAYER_DESCRIPTION_APP];
    let th = table_head(&mut w, "APPID", apps.len());
    for app in apps {
        record_head(&mut w, "APPID", app, &th, "AcDbRegAppTableRecord");
        w.s(2, app);
        w.i(70, 0);
    }
    w.s(0, "ENDTAB");
    // DIMSTYLE
    let th = {
        let h = w.h();
        w.s(0, "TABLE");
        w.s(2, "DIMSTYLE");
        w.s(5, h.clone());
        w.s(330, "0");
        w.s(100, "AcDbSymbolTable");
        w.i(70, d.dim_styles.len() as i64);
        w.s(100, "AcDbDimStyleTable");
        w.i(71, 0);
        h
    };
    for s in &d.dim_styles {
        record_head(&mut w, "DIMSTYLE", &s.name, &th, "AcDbDimStyleTableRecord");
        w.s(2, &s.name);
        w.i(70, 0);
        let v = serde_json::to_value(s).unwrap_or_default();
        let defaults = serde_json::to_value(DimStyle::default()).unwrap_or_default();
        let mut newer = W::new(0);
        for (field, code, kind) in dxf_ext::DIM_CODES {
            let Some(enc) = v.get(*field).and_then(|x| cx.encode(*kind, x)) else { continue };
            // DIMPOST is written even when empty: a reader that defaults a missing one to "<>"
            // (the DWG bridge's) would otherwise give radius and diameter dimensions no "R" or
            // "Ø" in AutoCAD (#1053).
            if *code == dxf_ext::DIMPOST
                && let DimVal::Str(t) = &enc
                && t.is_empty()
            {
                w.s(*code, "");
                continue;
            }
            let own = dxf_ext::STYLE_XDATA.contains(code);
            // DIMTFILLCLR: a DWG R2007+ DIMSTYLE has a native colour field, which the codec reads
            // from a second group 70 (after the record's flags). DXF never gets it (one 70 only);
            // the xdata below still carries it for CADaddy's own round trip.
            if cx.dwg && cx.target >= Version::R2007 && *code == 70 {
                w.dimval(*code, enc.clone(), false);
            }
            if !own && !dxf_ext::NEWER_CODES.contains(code) {
                w.dimval(*code, enc, false);
                continue;
            }
            // Table groups where the file version has them, else xdata.
            let pre2007_dwg = cx.dwg && cx.target < Version::R2007;
            if !own && version >= dxf_ext::newer_since(*code) && !pre2007_dwg {
                // DIMTFILL and DIMTFILLCLR are written only when set, as other writers do, so a
                // style without a text background has a single 70 (its flags).
                if matches!(*code, 69 | 70) && v.get(*field) == defaults.get(*field) {
                    continue;
                }
                w.dimval(*code, enc, false);
            } else if v.get(*field) != defaults.get(*field) || (pre2007_dwg && !own) {
                newer.i(1070, i64::from(*code));
                newer.dimval(*code, enc, true);
            }
        }
        if !s.arrow_block1.trim().is_empty() || !s.arrow_block2.trim().is_empty() {
            w.i(dxf_ext::DIMSAH, 1);
        }
        if s.annotative {
            annotative_xdata(&mut w);
        }
        if !newer.t.is_empty() {
            w.s(1001, dxf_ext::APP);
            w.s(1000, dxf_ext::DIMVARS_LIST);
            w.s(1002, "{");
            w.xdata(newer.t);
            w.s(1002, "}");
        }
    }
    w.s(0, "ENDTAB");
    // BLOCK_RECORD
    let th = table_head(&mut w, "BLOCK_RECORD", 1 + ps_brs.len() + user_blocks.len() + dim_defs.len() + arrow_defs.len() + table_defs.len());
    let br_rec = |w: &mut W, h: &str, name: &str, layout: Option<&str>, blk: Option<&Block>| {
        w.s(0, "BLOCK_RECORD");
        w.s(5, h);
        if name == "*Model_Space"
            && let Some((x, _)) = &geo_handles
        {
            w.group("ACAD_XDICTIONARY", 360, &[x]);
        }
        w.s(330, th.clone());
        w.s(100, "AcDbSymbolTableRecord");
        w.s(100, "AcDbBlockTableRecord");
        w.s(2, name);
        w.s(340, layout.unwrap_or("0"));
        // User blocks: insertion units (70) and explodability (280).
        if let Some(b) = blk {
            w.i(70, i64::from(b.units));
            w.i(280, i64::from(b.explodable));
            if let Some(a) = &b.array {
                w.s(1001, dxf_ext::APP);
                w.xdata(dxf_ext::array_xdata(a));
            }
        }
    };
    br_rec(&mut w, &ms_br, "*Model_Space", Some(&model_layout), None);
    for (i, (n, h, _)) in ps_brs.iter().enumerate() {
        br_rec(&mut w, h, n, layout_handles.get(i).map(String::as_str), None);
    }
    for (n, h, b) in &user_blocks {
        br_rec(&mut w, h, n, None, Some(b));
    }
    for (n, h, _) in dim_defs.iter().chain(&arrow_defs).chain(&table_defs) {
        br_rec(&mut w, h, n, None, None);
    }
    w.s(0, "ENDTAB");
    w.s(0, "ENDSEC");

    // ---------------- BLOCKS ----------------
    // Nothing before this is patched any more.
    w.flush();
    w.s(0, "SECTION");
    w.s(2, "BLOCKS");
    let block = |w: &mut W, name: &str, desc: &str, brh: &str, base: Vec3, flags: i64, ents: &mut dyn Iterator<Item = &Entity>, paper: bool| {
        let bh = w.h_kept(&format!("BLOCK/{}", name.to_ascii_uppercase()));
        w.s(0, "BLOCK");
        w.s(5, bh);
        w.s(330, brh);
        w.s(100, "AcDbEntity");
        if paper {
            w.i(67, 1);
        }
        w.s(8, "0");
        w.s(100, "AcDbBlockBegin");
        w.s(2, name);
        w.i(70, flags);
        w.p(10, base);
        w.s(3, name);
        w.s(1, "");
        if !desc.is_empty() {
            w.s(4, desc);
        }
        for e in ents {
            if w.stopped {
                break;
            }
            entity(w, d, e, brh, false, &cx);
            w.flush_some();
        }
        let eh = w.h_kept(&format!("ENDBLK/{}", name.to_ascii_uppercase()));
        w.s(0, "ENDBLK");
        w.s(5, eh);
        w.s(330, brh);
        w.s(100, "AcDbEntity");
        if paper {
            w.i(67, 1);
        }
        w.s(8, "0");
        w.s(100, "AcDbBlockEnd");
    };
    block(&mut w, "*Model_Space", "", &ms_br, Vec3::ZERO, 0, &mut std::iter::empty(), false);
    for (i, (n, h, l)) in ps_brs.iter().enumerate() {
        if i == 0 {
            block(&mut w, n, "", h, Vec3::ZERO, 0, &mut std::iter::empty(), true);
        } else {
            block(&mut w, n, "", h, Vec3::ZERO, 0, &mut sheet_first(l).into_iter(), true);
        }
    }
    for (n, h, b) in &user_blocks {
        block(&mut w, n, &b.description, h, b.base, if b.anonymous { 1 } else { 0 }, &mut b.entities.iter().map(|e| e.as_ref()), false);
    }
    // Generated geometry entities (dimension, arrowhead and table blocks) need handles.
    for (_, _, ents) in dim_defs.iter_mut().chain(arrow_defs.iter_mut()).chain(table_defs.iter_mut()) {
        for e in ents.iter_mut().filter(|e| e.handle.0 == 0) {
            e.handle = Handle(w.h_direct());
        }
    }
    for (n, h, ents) in &dim_defs {
        block(&mut w, n, "", h, Vec3::ZERO, 1, &mut ents.iter(), false);
    }
    for (n, h, ents) in &arrow_defs {
        block(&mut w, n, "", h, Vec3::ZERO, 0, &mut ents.iter(), false);
    }
    for (n, h, ents) in &table_defs {
        block(&mut w, n, "", h, Vec3::ZERO, 1, &mut ents.iter(), false);
    }
    w.s(0, "ENDSEC");

    // ---------------- ENTITIES ----------------
    w.s(0, "SECTION");
    w.s(2, "ENTITIES");
    for e in d.model.iter() {
        if w.stopped {
            break;
        }
        entity(&mut w, d, e, &ms_br, false, &cx);
        w.flush_some();
    }
    if let Some((_, h, l)) = ps_brs.first() {
        for e in sheet_first(l) {
            if w.stopped {
                break;
            }
            entity(&mut w, d, e, h, true, &cx);
            w.flush_some();
        }
    }
    w.s(0, "ENDSEC");

    // ---------------- OBJECTS ----------------
    // Groups (members that still exist) and multileader styles.
    let group_owner = group_dict.clone();
    let mut written = w.seen.clone();
    written.extend(w.t.iter().filter(|t| t.code == 5).map(Tag::str).filter(|h| w.watch.contains(h)));
    let groups: Vec<(&Group, String)> = d.groups.iter().filter(|g| !g.name.is_empty()).zip(group_handles).collect();
    let mleader_dict = w.h_kept("DICT/ACAD_MLEADERSTYLE");
    let mleader_handles: Vec<String> = cx.mleader_styles.iter().map(|(_, h)| h.clone()).collect();
    w.s(0, "SECTION");
    w.s(2, "OBJECTS");
    w.s(0, "DICTIONARY");
    w.s(5, root_dict.clone());
    w.s(330, "0");
    w.s(100, "AcDbDictionary");
    w.i(281, 1);
    w.s(3, "ACAD_GROUP");
    w.s(350, group_dict.clone());
    for (k, dict) in &cx.underlays.dicts {
        w.s(3, k.dictionary());
        w.s(350, dict.clone());
    }
    if !cx.images.is_empty() {
        w.s(3, "ACAD_IMAGE_DICT");
        w.s(350, cx.images.dict.clone());
        w.s(3, "ACAD_IMAGE_VARS");
        w.s(350, cx.images.vars.clone());
    }
    w.s(3, "ACAD_LAYOUT");
    w.s(350, layout_dict.clone());
    if !w.materials.is_empty() {
        w.s(3, "ACAD_MATERIAL");
        w.s(350, material_dict.clone());
    }
    w.s(3, "ACAD_MLEADERSTYLE");
    w.s(350, mleader_dict.clone());
    w.s(3, "ACAD_MLINESTYLE");
    w.s(350, cx.mlines.dict.clone());
    w.s(3, dxf_ext::PLOT_STYLE_NAMES_KEY);
    w.s(350, pstyle_dict.clone());
    w.s(3, "ACAD_TABLESTYLE");
    w.s(350, table_style_dict.clone());
    for (key, h, _) in &xrecords {
        w.s(3, *key);
        w.s(350, h);
    }
    for (key, h, _) in &raw_xrecords {
        w.s(3, *key);
        w.s(350, h);
    }
    w.s(3, "ACAD_SCALELIST");
    w.s(350, scale_dict.clone());
    w.s(0, "DICTIONARY");
    w.s(5, group_dict);
    w.s(330, root_dict.clone());
    w.s(100, "AcDbDictionary");
    w.i(281, 1);
    for (g, h) in &groups {
        w.s(3, &g.name);
        w.s(350, h);
    }
    for (g, h) in &groups {
        group_obj(&mut w, g, h, &group_owner, &written);
    }
    // Multileader styles.
    w.s(0, "DICTIONARY");
    w.s(5, mleader_dict.clone());
    w.s(330, root_dict.clone());
    w.s(100, "AcDbDictionary");
    w.i(281, 1);
    for (s, h) in mleader_styles.iter().zip(&mleader_handles) {
        w.s(3, &s.name);
        w.s(350, h);
    }
    let byblock_ltype = ltype_handles.get("BYBLOCK").cloned();
    for (s, h) in mleader_styles.iter().zip(&mleader_handles) {
        let block = Some(s.block.trim()).filter(|b| !b.is_empty()).and_then(|b| cx.block_records.get(&b.to_ascii_uppercase()).cloned());
        mleader_style_obj(&mut w, s, h, &mleader_dict, byblock_ltype.as_deref(), cx.style(&s.text_style), block);
    }
    // Multiline styles.
    w.t.extend(crate::dxf_mline::objects(&cx.mlines, &root_dict));
    // Materials.
    if !w.materials.is_empty() {
        let tags = crate::dxf_material::objects(&d.materials, &w.materials, &material_dict, &root_dict);
        w.t.extend(tags);
    }
    // Table styles.
    w.s(0, "DICTIONARY");
    w.s(5, table_style_dict.clone());
    w.s(330, root_dict.clone());
    w.s(100, "AcDbDictionary");
    w.i(281, 1);
    for (name, h) in &cx.table_styles {
        w.s(3, name);
        w.s(350, h);
    }
    for (s, (_, h)) in table_styles.iter().zip(&cx.table_styles) {
        table_style_obj(&mut w, d, s, h, &table_style_dict);
    }
    // Plot style names: a dictionary with a default (Normal) of placeholder objects.
    w.s(0, "ACDBDICTIONARYWDFLT");
    w.s(5, pstyle_dict.clone());
    w.group("ACAD_REACTORS", 330, &[&root_dict]);
    w.s(330, root_dict.clone());
    w.s(100, "AcDbDictionary");
    w.i(281, 1);
    for (n, h) in &pstyles {
        w.s(3, n);
        w.s(350, h);
    }
    w.s(100, "AcDbDictionaryWithDefault");
    w.s(340, pstyles.first().map(|(_, h)| h.clone()).unwrap_or_default());
    for (_, h) in &pstyles {
        w.s(0, "ACDBPLACEHOLDER");
        w.s(5, h);
        w.group("ACAD_REACTORS", 330, &[&pstyle_dict]);
        w.s(330, pstyle_dict.clone());
    }
    // Parametric constraints and parameters, saved layer states, plot style tables (CADaddy
    // data).
    for (_, h, chunks) in &xrecords {
        w.s(0, "XRECORD");
        w.s(5, h);
        w.group("ACAD_REACTORS", 330, &[&root_dict]);
        w.s(330, root_dict.clone());
        w.s(100, "AcDbXrecord");
        w.i(280, 1);
        for c in chunks {
            w.s(1, c.clone());
        }
    }
    for (_, h, tags) in &raw_xrecords {
        w.s(0, "XRECORD");
        w.s(5, h);
        w.group("ACAD_REACTORS", 330, &[&root_dict]);
        w.s(330, root_dict.clone());
        w.s(100, "AcDbXrecord");
        w.i(280, 1);
        for t in tags {
            w.s(t.code, t.value.clone());
        }
    }
    scale_list(&mut w, &scales, &scale_dict, &root_dict);
    // Formula cells' FIELD objects, owned by their tables.
    let mut fields: Vec<(&Handle, &Vec<crate::dxf_table::CellField>)> = cx.fields.iter().collect();
    fields.sort_by_key(|(h, _)| **h);
    for (table, fs) in fields {
        let owner = table.hex();
        for f in fs {
            w.flush_some();
            write_field(&mut w, f, &owner);
        }
    }
    write_xclips(&mut w, &cx.xclips, &every);
    // Texts' fields: extension dictionary, ACAD_FIELD dictionary, the `_text` field and its fields.
    for p in cx.field_plans.take() {
        w.flush_some();
        write_fields(&mut w, &p);
    }
    // Dimension associativity: extension dictionary + DIMASSOC per dimension.
    let mut assoc: Vec<(&Handle, &AssocObj)> = cx.assoc.iter().collect();
    assoc.sort_by_key(|(h, _)| **h);
    for (dim, a) in assoc {
        w.flush_some();
        let dh = dim.hex();
        w.s(0, "DICTIONARY");
        w.s(5, a.xdict.clone());
        w.group("ACAD_REACTORS", 330, &[&dh]);
        w.s(330, dh.clone());
        w.s(100, "AcDbDictionary");
        w.i(280, 1);
        w.i(281, 1);
        w.s(3, "ACAD_DIMASSOC");
        w.s(360, a.handle.clone());
        w.s(0, "DIMASSOC");
        w.s(5, a.handle.clone());
        w.group("ACAD_REACTORS", 330, &[&a.xdict]);
        w.s(330, a.xdict.clone());
        w.s(100, "AcDbDimAssoc");
        w.s(330, dh);
        w.i(90, a.flags);
        w.i(70, 0);
        w.i(71, 0);
        for r in &a.refs {
            w.s(1, "AcDbOsnapPointRef");
            w.i(72, r.osnap);
            w.s(331, r.main.hex());
            w.i(73, if r.segment > 0 { 2 } else { 0 });
            w.i(91, r.segment);
            w.s(301, "");
            w.f(40, r.param);
            w.p(10, r.point);
            if let Some(o) = r.other {
                w.s(332, o.hex());
                w.i(74, 0);
                w.i(92, 0);
                w.s(302, "");
            }
            w.i(75, 0);
        }
    }
    w.s(0, "DICTIONARY");
    w.s(5, layout_dict.clone());
    w.s(330, root_dict.clone());
    w.s(100, "AcDbDictionary");
    w.i(281, 1);
    w.s(3, "Model");
    w.s(350, model_layout.clone());
    for (i, (_, _, l)) in ps_brs.iter().enumerate() {
        w.s(3, &l.name);
        w.s(350, layout_handles.get(i).cloned().unwrap_or_default());
    }
    let layout_obj =
        |w: &mut W, h: &str, name: &str, tab: i64, brh: &str, flags: i64, page: &PageSetup, view: Option<(Vec2, f64)>, limits: (Vec2, Vec2)| {
            // Plot scale: a standard scale when fitting or 1:1, otherwise custom (142 paper units
            // per 143 drawing units).
            let scale = if page.scale.is_finite() && page.scale > 0.0 { page.scale } else { 1.0 };
            let standard = page.scale_to_fit || scale == 1.0;
            let plot_flags = 512
                | 32
                | if standard { 16 } else { 0 }
                | if page.lineweights { 128 } else { 0 }
                | if page.center { 4 } else { 0 }
                | if page.show_plot_styles { 2 } else { 0 };
            let plot_type = match page.plot_area.as_str() {
                "display" => 0,
                "extents" => 1,
                "limits" => 2,
                "window" => 4,
                _ => 5,
            };
            w.s(0, "LAYOUT");
            w.s(5, h);
            w.s(330, layout_dict.clone());
            w.s(100, "AcDbPlotSettings");
            w.s(1, "");
            let device = page.device.trim();
            w.s(2, if device.is_empty() || device.eq_ignore_ascii_case("None") { "none_device" } else { device });
            w.s(4, page.paper.replace(' ', "_"));
            w.s(6, "");
            for (c, v) in [
                (40, page.margins_mm[0]),
                (41, page.margins_mm[1]),
                (42, page.margins_mm[2]),
                (43, page.margins_mm[3]),
                (44, page.width_mm),
                (45, page.height_mm),
                (46, 0.0),
                (47, 0.0),
                (48, page.plot_window[0]),
                (49, page.plot_window[1]),
                (140, page.plot_window[2]),
                (141, page.plot_window[3]),
                (142, scale),
                (143, 1.0),
            ] {
                w.f(c, v);
            }
            w.i(70, plot_flags);
            w.i(72, i64::from(cadaddy_render::paper::page_unit_mm(d, page) == 1.0));
            w.i(73, i64::from(page.landscape));
            w.i(74, plot_type);
            w.s(7, &page.plot_style_table);
            w.i(75, if page.scale_to_fit { 0 } else { 16 });
            w.f(147, scale);
            // The paper image origin the file had, else 0,0.
            let origin = page.image_origin.filter(|o| o.is_finite()).unwrap_or(Vec2::ZERO);
            w.f(148, origin.x);
            w.f(149, origin.y);
            w.s(100, "AcDbLayout");
            w.s(1, name);
            w.i(70, flags);
            w.i(71, tab);
            // Limits: where the sheet lies in paper space.
            w.p2(10, limits.0);
            w.p2(11, limits.1);
            w.p(12, Vec3::ZERO);
            w.p(14, Vec3::ZERO);
            w.p(15, Vec3::ZERO);
            w.f(146, 0.0);
            w.p(13, Vec3::ZERO);
            w.p(16, Vec3::new(1.0, 0.0, 0.0));
            w.p(17, Vec3::new(0.0, 1.0, 0.0));
            w.i(76, 0);
            w.s(330, brh);
            // The saved paper-space view (centre, height) as CADaddy xdata.
            if let Some((c, height)) = view.filter(|(c, v)| c.x.is_finite() && c.y.is_finite() && v.is_finite()) {
                w.s(1001, dxf_ext::APP);
                w.s(1000, "PSVIEW");
                w.s(1002, "{");
                w.p(1010, c.to3(0.0));
                w.f(1040, height);
                w.s(1002, "}");
            }
        };
    // Model space has no page setup of its own: write what PLOT does for it, the drawing extents
    // fitted to the paper (plot type 1, scaled to fit). The default page's "layout" area is
    // plot type 5, "Layout information" (DXF Reference, PLOTSETTINGS group 74), which means
    // nothing for model space: another program's Plot dialog then shows no plot area or scale.
    let model_page = PageSetup { plot_area: "extents".into(), scale_to_fit: true, ..PageSetup::default() };
    layout_obj(&mut w, &model_layout, "Model", 0, &ms_br, 1, &model_page, None, (Vec2::ZERO, Vec2::new(12.0, 9.0)));
    for (i, (_, brh, l)) in ps_brs.iter().enumerate() {
        let h = layout_handles.get(i).cloned().unwrap_or_default();
        let limits = cadaddy_render::paper::sheet(d, &l.name).map_or((Vec2::ZERO, Vec2::new(12.0, 9.0)), |s| (s.origin, s.origin + s.size));
        layout_obj(&mut w, &h, &l.name, i64::from(l.tab_order.max(1)), brh, 1, &l.page, l.view, limits);
    }
    // Raster image definitions.
    w.t.extend(crate::dxf_image::objects(&cx.images, &root_dict));
    w.t.extend(crate::dxf_underlay::objects(&cx.underlays, &root_dict));
    if let Some((x, g)) = &geo_handles {
        w.t.extend(crate::dxf_geo::objects(d, x, g, &ms_br));
    }
    w.s(0, "ENDSEC");
    w.s(0, "EOF");
    w.flush();
    Emitted { seed: w.next, reactors: w.reactors }
}

/// A TABLESTYLE object (DXF Reference, OBJECTS: TABLESTYLE): margins, title/header
/// suppression and per row type (data, column header, title) text and border settings.
fn table_style_obj(w: &mut W, d: &Drawing, s: &TableStyle, h: &str, dict: &str) {
    w.s(0, "TABLESTYLE");
    w.s(5, h);
    w.group("ACAD_REACTORS", 330, &[dict]);
    w.s(330, dict);
    w.s(100, "AcDbTableStyle");
    w.s(3, "");
    w.i(70, 0);
    w.i(71, 0);
    w.f(40, s.margin);
    w.f(41, s.margin);
    w.i(280, i64::from(!s.title));
    w.i(281, i64::from(!s.header));
    // Data, column header and title cell styles; CADaddy's complete cell styles in xdata.
    for kind in crate::dxf_table::CELL_TYPES {
        let cs = s.cell_style(kind);
        let style = if d.text_style(&cs.text_style).is_some() { cs.text_style.clone() } else { "Standard".to_string() };
        w.t.extend(crate::dxf_table::cell_type_tags(&cs, &style));
    }
    let x = crate::dxf_table::cell_styles_xdata(s);
    if !x.is_empty() {
        w.s(1001, dxf_ext::APP);
        for c in x {
            w.s(1000, c);
        }
    }
}

/// A GROUP object (DXF Reference, OBJECTS: GROUP): description, unnamed (`*A…`) and selectable
/// flags, and the member entities that were written to this file.
fn group_obj(w: &mut W, g: &Group, h: &str, dict: &str, written: &std::collections::HashSet<String>) {
    w.s(0, "GROUP");
    w.s(5, h);
    w.group("ACAD_REACTORS", 330, &[dict]);
    w.s(330, dict);
    w.s(100, "AcDbGroup");
    w.s(300, &g.description);
    w.i(70, i64::from(g.name.starts_with('*')));
    w.i(71, i64::from(g.selectable));
    for m in g.members.iter().map(|m| m.hex()).filter(|m| written.contains(m)) {
        w.s(340, m);
    }
}

/// A MLEADERSTYLE object (DXF Reference, OBJECTS: MLEADERSTYLE): MText or block content and
/// ByBlock leaders (straight, spline or none) with the style's landing gap, dogleg length, arrow
/// size, text style and text height.
fn mleader_style_obj(
    w: &mut W,
    s: &MLeaderStyle,
    h: &str,
    dict: &str,
    byblock_ltype: Option<&str>,
    text_style: Option<String>,
    block: Option<String>,
) {
    // ByBlock as a 32-bit colour value (0xC1000000).
    const BYBLOCK: i64 = -1_056_964_608;
    w.s(0, "MLEADERSTYLE");
    w.s(5, h);
    w.group("ACAD_REACTORS", 330, &[dict]);
    w.s(330, dict);
    w.s(100, "AcDbMLeaderStyle");
    w.i(179, 2);
    w.i(170, if block.is_some() { 1 } else { 2 });
    w.i(171, 1);
    w.i(172, 0);
    w.i(90, 2);
    w.f(40, 0.0);
    w.f(41, 0.0);
    w.i(
        173,
        match s.leader_type.to_ascii_lowercase().as_str() {
            "none" => 0,
            "spline" => 2,
            _ => 1,
        },
    );
    w.i(91, BYBLOCK);
    if let Some(lt) = byblock_ltype {
        w.s(340, lt);
    }
    w.i(92, -2);
    w.i(290, 1);
    w.f(42, s.landing_gap);
    w.i(291, 1);
    w.f(43, s.dogleg);
    w.s(3, "");
    w.f(44, s.arrow_size);
    w.s(300, "");
    if let Some(ts) = text_style {
        w.s(342, ts);
    }
    w.i(174, 1);
    w.i(178, 1);
    w.i(175, 1);
    w.i(176, 0);
    w.i(93, BYBLOCK);
    w.f(45, s.text_height);
    w.i(292, 0);
    w.i(297, 0);
    w.f(46, 4.0);
    if let Some(b) = &block {
        w.s(343, b);
    }
    w.i(94, BYBLOCK);
    for c in [47, 49, 140] {
        w.f(c, 1.0);
    }
    w.i(293, 1);
    w.f(141, 0.0);
    w.i(294, 1);
    w.i(177, i64::from(!s.block_center));
    w.f(142, 1.0);
    w.i(295, 0);
    w.i(296, i64::from(s.annotative));
    w.f(143, 0.125);
    w.i(271, 0);
    w.i(272, 9);
    w.i(273, 9);
}

/// The ACAD_SCALELIST dictionary and its SCALE objects (DXF Reference, OBJECTS section): name
/// (300), paper units (140), drawing units (141), unit scale flag (290).
fn scale_list(w: &mut W, scales: &[(&cadaddy_doc::AnnoScale, String)], dict: &str, root: &str) {
    w.s(0, "DICTIONARY");
    w.s(5, dict);
    w.group("ACAD_REACTORS", 330, &[root]);
    w.s(330, root);
    w.s(100, "AcDbDictionary");
    w.i(281, 1);
    for (i, (_, h)) in scales.iter().enumerate() {
        w.s(3, format!("S{i}"));
        w.s(350, h.clone());
    }
    for (s, h) in scales {
        w.s(0, "SCALE");
        w.s(5, h.clone());
        w.group("ACAD_REACTORS", 330, &[dict]);
        w.s(330, dict);
        w.s(100, "AcDbScale");
        w.i(70, 0);
        w.s(300, dxf_ext::xdata_str(&s.name));
        w.f(140, s.paper_units);
        w.f(141, s.drawing_units);
        w.i(290, i64::from(cadaddy_doc::same_factor(s.factor(), 1.0)));
    }
}

/// One entity's DXF groups, as the writer stores them, without its `0` group: its type name
/// and the groups of its record (an entity written as several records, a POLYLINE and its
/// VERTEXes, gives its first). Handles of objects outside the entity (owner, styles) are left
/// out. AutoLISP's `entget` is built on it.
pub fn entity_groups(d: &Drawing, e: &Entity) -> (String, Vec<Tag>) {
    entity_records(d, e).into_iter().next().unwrap_or_default()
}

/// Every record an entity is written as (a block reference's ATTRIBs and SEQEND follow its
/// INSERT; a POLYLINE's VERTEXes and SEQEND follow it), each as [`entity_groups`] gives one.
pub fn entity_records(d: &Drawing, e: &Entity) -> Vec<(String, Vec<Tag>)> {
    let mut w = W::new(d.handseed.max(0x100).saturating_add(0x1000));
    let cx = Ctx { target: Version::R2018, legacy_columns: true, ..Ctx::default() };
    let paper = d.space_of(e.handle).is_some_and(|s| !matches!(s, cadaddy_doc::Space::Model));
    entity(&mut w, d, e, "0", paper, &cx);
    cadaddy_dxf::records(&w.t)
        .into_iter()
        .map(|(k, tags)| {
            let mut tags: Vec<Tag> = tags.into_iter().filter(|t| t.code != 330).collect();
            // Strings as AutoLISP sees them: `10^2`, not the file's `10^ 2`.
            crate::dxf_read::mtext_dxf::map_text_groups(&k, &mut tags, crate::dxf_read::mtext_dxf::decode_line);
            (k, tags)
        })
        .collect()
}

/// One exact hatch boundary edge (DXF Reference): 72 edge type, then the edge's data. A clockwise
/// arc or elliptic arc stores its angles mirrored (as AutoCAD writes them), with 73 = 0.
fn hatch_edge(w: &mut W, c: &cadaddy_geom::LoopEdge) {
    use cadaddy_geom::LoopEdge;
    let deg = |a: f64| a.to_degrees().rem_euclid(360.0);
    match c {
        LoopEdge::Line { a, b } => {
            w.i(72, 1);
            w.p2(10, *a);
            w.p2(11, *b);
        }
        LoopEdge::Arc { center, radius, start, end, ccw } => {
            w.i(72, 2);
            w.p2(10, *center);
            w.f(40, *radius);
            let (s, e) = if *ccw { (*start, *end) } else { (-*start, -*end) };
            let (s, e) = (deg(s), deg(e));
            // A full circle runs 0 to 360.
            let e = if (e - s).abs() < 1e-9 && c.start_point().near(c.end_point(), 1e-12) { s + 360.0 } else { e };
            w.f(50, s);
            w.f(51, e);
            w.i(73, i64::from(*ccw));
        }
        LoopEdge::Ellipse { center, major, ratio, start, end, ccw } => {
            w.i(72, 3);
            w.p2(10, *center);
            w.p2(11, *major);
            w.f(40, *ratio);
            let (s, e) = if *ccw { (*start, *end) } else { (-*start, -*end) };
            let (s, e) = (deg(s), deg(e));
            let e = if (e - s).abs() < 1e-9 && c.start_point().near(c.end_point(), 1e-12) { s + 360.0 } else { e };
            w.f(50, s);
            w.f(51, e);
            w.i(73, i64::from(*ccw));
        }
        LoopEdge::Spline(sp) => {
            w.i(72, 4);
            w.i(94, sp.degree as i64);
            w.i(73, i64::from(!sp.weights.is_empty()));
            w.i(74, 0);
            w.i(95, sp.knots.len() as i64);
            w.i(96, sp.control.len() as i64);
            for k in &sp.knots {
                w.f(40, *k);
            }
            for (i, p) in sp.control.iter().enumerate() {
                w.p2(10, *p);
                if let Some(wt) = sp.weights.get(i) {
                    w.f(42, *wt);
                }
            }
            w.i(97, 0);
        }
    }
}
