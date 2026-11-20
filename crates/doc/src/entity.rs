//! Entities: the graphical objects of a drawing.

use cadaddy_color::Color;
use cadaddy_geom::{
    Arc as GArc, Bounds2, Circle as GCircle, Ellipse as GEllipse, Line as GLine, Mat3, Mat4, PolyVertex, Polyline, Segment, Spline as GSpline, Vec2,
    Vec3,
};
use serde::{Deserialize, Serialize};

use crate::Rare;

mod mline;
pub use mline::*;

/// A database handle (DXF group 5), unique per drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Handle(pub u64);

impl Handle {
    pub fn hex(self) -> String {
        format!("{:X}", self.0)
    }
    pub fn parse_hex(s: &str) -> Option<Handle> {
        let s = s.trim();
        if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u64::from_str_radix(s, 16).ok().map(Handle)
    }
}

/// Lineweight in hundredths of a millimetre, or a logical value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lineweight {
    #[default]
    ByLayer,
    ByBlock,
    Default,
    /// 0..=211 (hundredths of mm).
    Mm100(u16),
}

impl Lineweight {
    /// The standard lineweight values (mm × 100).
    pub const STANDARD: [u16; 24] = [0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200, 211];
    pub fn to_dxf(self) -> i16 {
        match self {
            Lineweight::ByLayer => -1,
            Lineweight::ByBlock => -2,
            Lineweight::Default => -3,
            Lineweight::Mm100(v) => v.min(211) as i16,
        }
    }
    pub fn from_dxf(v: i16) -> Lineweight {
        match v {
            -2 => Lineweight::ByBlock,
            -3 => Lineweight::Default,
            0..=211 => Lineweight::Mm100(v as u16),
            _ => Lineweight::ByLayer,
        }
    }
    pub fn name(self) -> String {
        match self {
            Lineweight::ByLayer => "ByLayer".into(),
            Lineweight::ByBlock => "ByBlock".into(),
            Lineweight::Default => "Default".into(),
            Lineweight::Mm100(v) => format!("{:.2} mm", f64::from(v) / 100.0),
        }
    }
}

/// Transparency: ByLayer, ByBlock, or 0..=90 percent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Transparency {
    #[default]
    ByLayer,
    ByBlock,
    Percent(u8),
}

impl Transparency {
    /// "ByLayer", "ByBlock" or the percentage ("50").
    pub fn name(&self) -> String {
        match self {
            Transparency::ByLayer => "ByLayer".into(),
            Transparency::ByBlock => "ByBlock".into(),
            Transparency::Percent(p) => p.to_string(),
        }
    }
}

/// A table name an object refers to (its layer, linetype, plot style): up to 23 bytes kept in
/// place, longer ones shared by every copy, so a million objects on a few layers don't hold a
/// million small allocations. It reads as a `&str` (and serializes as a string).
pub type Name = smol_str::SmolStr;

/// Properties every entity has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Common {
    pub layer: Name,
    pub color: Color,
    pub linetype: Name,
    pub lineweight: Lineweight,
    pub ltscale: f64,
    pub transparency: Transparency,
    pub visible: bool,
    pub thickness: f64,
    pub extrusion: Vec3,
    /// Named plot style: `ByLayer`, `ByBlock` or a style of the layout's named (`.stb`) plot
    /// style table.
    pub plot_style: Name,
    /// The annotation scales an annotative object supports (empty: not annotative).
    #[serde(skip_serializing_if = "Rare::is_empty_value")]
    pub anno_scales: Rare<Vec<crate::AnnoScale>>,
    /// Other applications' extended data (xdata) as read from the drawing file: whole
    /// applications, each from its `1001` group on. It is part of the object, so a copy of the
    /// object (COPY, MIRROR, ARRAY, paste) carries it, as in AutoCAD.
    #[serde(skip_serializing_if = "Rare::is_empty_value")]
    pub xdata: Rare<Vec<RawTag>>,
    /// The material assigned to the object (MATERIALASSIGN): a material's name, `ByBlock`, or
    /// `None` for its layer's (ByLayer).
    #[serde(skip_serializing_if = "Rare::is_empty_value")]
    pub material: Rare<Option<String>>,
}

impl Common {
    /// Whether "Match orientation to layout" is on for this annotative object (AutoCAD's
    /// `AcadAnnoPO` xdata = 1). AutoCAD draws such text upright and ignores its stored rotation.
    /// The object's own `AcadAnnotative` xdata never reaches [`Common::xdata`] (the reader drops
    /// it), so the `AcadAnnoPO` flag alone decides.
    pub fn matches_layout_orientation(&self) -> bool {
        let app = self.xdata.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case("AcadAnnoPO"));
        let Some(at) = app else { return false };
        self.xdata
            .iter()
            .skip(at + 1)
            .take_while(|t| t.code != 1001)
            .find(|t| t.code == 1070)
            .is_some_and(|t| t.value.trim().parse::<i64>().is_ok_and(|v| v != 0))
    }
}

impl Default for Common {
    fn default() -> Self {
        Common {
            layer: "0".into(),
            color: Color::ByLayer,
            linetype: "ByLayer".into(),
            lineweight: Lineweight::ByLayer,
            ltscale: 1.0,
            transparency: Transparency::ByLayer,
            visible: true,
            thickness: 0.0,
            extrusion: Vec3::Z,
            plot_style: "ByLayer".into(),
            anno_scales: Rare::default(),
            xdata: Rare::default(),
            material: Rare::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub handle: Handle,
    #[serde(default)]
    pub common: Common,
    pub kind: EntityKind,
}

impl Entity {
    /// Roughly the memory this object takes, its own allocations included: for undo's memory
    /// budget, not an exact count.
    pub fn approx_bytes(&self) -> usize {
        let vertex = std::mem::size_of::<cadaddy_geom::PolyVertex>();
        let heap = match &self.kind {
            EntityKind::LwPolyline(p) => p.vertices.len() * vertex,
            EntityKind::Hatch(h) => h.loops.iter().map(|l| l.vertices.len() * vertex + 64).sum(),
            EntityKind::Text(t) => t.value.len() + t.style.len(),
            EntityKind::MText(m) => m.contents.len() + m.style.len(),
            EntityKind::Insert(i) => i.attribs.len() * 256 + i.block.len(),
            _ => 0,
        };
        std::mem::size_of::<Entity>() + 32 + heap + self.common.layer.len() + self.common.linetype.len()
    }

    pub fn new(handle: Handle, kind: EntityKind) -> Self {
        Entity { handle, common: Common::default(), kind }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub a: Vec3,
    pub b: Vec3,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub p: Vec3,
    #[serde(default)]
    pub angle: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Circle {
    pub center: Vec3,
    pub radius: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arc {
    pub center: Vec3,
    pub radius: f64,
    /// Radians, CCW.
    pub start: f64,
    pub end: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ellipse {
    pub center: Vec3,
    pub major: Vec3,
    pub ratio: f64,
    pub start: f64,
    pub end: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LwPolyline {
    pub vertices: Vec<PolyVertex>,
    pub closed: bool,
    #[serde(default)]
    pub const_width: f64,
    #[serde(default)]
    pub elevation: f64,
    /// Polyline linetype generation (PLINEGEN).
    #[serde(default)]
    pub plinegen: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Polyline3d {
    pub points: Vec<Vec3>,
    pub closed: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HAlign {
    #[default]
    Left,
    Center,
    Right,
    Aligned,
    Middle,
    Fit,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VAlign {
    #[default]
    Baseline,
    Bottom,
    Middle,
    Top,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Text {
    pub insert: Vec3,
    #[serde(default)]
    pub align_pt: Option<Vec3>,
    pub height: f64,
    pub value: String,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default = "one")]
    pub width_factor: f64,
    #[serde(default)]
    pub oblique: f64,
    #[serde(default = "standard")]
    pub style: String,
    #[serde(default)]
    pub halign: HAlign,
    #[serde(default)]
    pub valign: VAlign,
}
impl Text {
    /// The point the text is placed by, as the Insertion snap and the grip show it: the alignment
    /// point (DXF group 11) of justified text, the start point (group 10) of left-baseline,
    /// aligned and fit text.
    pub fn justify_point(&self) -> Vec2 {
        match (self.halign, self.valign) {
            (HAlign::Left, VAlign::Baseline) | (HAlign::Aligned | HAlign::Fit, _) => self.insert.xy(),
            _ => self.align_pt.unwrap_or(self.insert).xy(),
        }
    }
}
fn one() -> f64 {
    1.0
}
fn standard() -> String {
    "Standard".into()
}

mod helix;
pub use helix::*;
mod wipeout;
pub use wipeout::Wipeout;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MText {
    pub insert: Vec3,
    pub height: f64,
    /// Reference rectangle width (0 = no wrapping).
    #[serde(default)]
    pub width: f64,
    /// 1..=9: TL TC TR ML MC MR BL BC BR.
    #[serde(default = "attach_tl")]
    pub attach: u8,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default = "standard")]
    pub style: String,
    /// Raw MTEXT contents with inline codes (\P, {\fArial|b1;...}, \S1/2; …).
    pub contents: String,
    #[serde(default = "one")]
    pub line_spacing: f64,
    /// Line spacing style (DXF 73): Exactly (`true`) keeps `line_spacing` whatever the character
    /// heights; At least (`false`, the default) lets taller characters push lines apart.
    #[serde(default)]
    pub line_spacing_exact: bool,
    /// Columns the text flows through, each `width` wide (DXF 75/76/78/79/48/49/50); `None`:
    /// one column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Box<MTextColumns>>,
    /// Background mask (DXF 90/63/421/45/441): a fill behind the text, so it reads over
    /// hatches and lines. `None` when off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Box<MTextBackground>>,
}

/// An MTEXT background mask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MTextBackground {
    /// The fill colour; `None` uses the drawing's background colour (AutoCAD's "Use drawing
    /// background color", DXF 90 bit 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// How far the fill reaches past the text, as a multiple of the text height: 1.0 fits it
    /// exactly, AutoCAD's default is 1.5 (DXF 45).
    #[serde(default = "mask_scale")]
    pub scale: f64,
    /// The fill's transparency as stored in the file (DXF 441), kept for round trips.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub transparency: i64,
}

fn mask_scale() -> f64 {
    1.5
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}
fn attach_tl() -> u8 {
    1
}

/// Static columns: a fixed number of columns of one height. Dynamic columns: as many columns
/// as the text needs, of one height (auto height) or each its own (manual heights).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MTextColumnType {
    #[default]
    Static,
    Dynamic,
}

/// MTEXT columns (MTEXT Columns option, DXF Reference MTEXT groups 75–79, 48–50).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MTextColumns {
    #[serde(rename = "type")]
    pub kind: MTextColumnType,
    /// Number of columns (static columns: the columns there are).
    pub count: u16,
    /// Space between two columns.
    pub gutter: f64,
    /// Height of every column (static, and dynamic with auto height).
    pub height: f64,
    /// Dynamic columns: one height for all columns (`height`) instead of `heights`.
    pub auto_height: bool,
    /// Dynamic columns with manual heights: the height of each column.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub heights: Vec<f64>,
    /// Columns run right to left.
    pub flow_reversed: bool,
}

impl MTextColumns {
    /// The width of `count` columns of `column_width` and their gutters.
    pub fn total_width(&self, column_width: f64) -> f64 {
        let n = f64::from(self.count.max(1));
        column_width * n + self.gutter.max(0.0) * (n - 1.0)
    }

    /// The tallest column.
    pub fn max_height(&self) -> f64 {
        self.heights.iter().copied().fold(self.height, f64::max).max(0.0)
    }

    /// Scale every length (SCALE, block insertion).
    pub fn scale(&mut self, s: f64) {
        self.gutter *= s;
        self.height *= s;
        self.heights.iter_mut().for_each(|h| *h *= s);
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attrib {
    pub tag: String,
    pub text: Text,
    #[serde(default)]
    pub invisible: bool,
    #[serde(default)]
    pub constant: bool,
    #[serde(default)]
    pub prompt: String,
    /// An attribute's own properties; each one left unset follows the attribute definition.
    #[serde(default, skip_serializing_if = "AttribProps::is_empty")]
    pub props: AttribProps,
    /// A multiline attribute (DXF attribute type 2, or 4 for a definition): its text as
    /// multiline text. `text.value` holds the plain text, which value edits change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiline: Option<MultilineAttrib>,
    /// Its other modes: Verify, Preset and Lock position.
    #[serde(default, skip_serializing_if = "AttribModes::is_default")]
    pub modes: AttribModes,
}

/// An attribute's modes beyond invisible and constant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttribModes {
    /// Verify: the value is asked for twice when the block is inserted (DXF flag 4).
    #[serde(default)]
    pub verify: bool,
    /// Preset: the default value is used without asking (DXF flag 8).
    #[serde(default)]
    pub preset: bool,
    /// Lock position: the attribute can't be moved on its own within a reference (DXF group
    /// 280 after the flags). A reference's attributes take it from their definitions.
    #[serde(default)]
    pub lock_position: bool,
}

impl AttribModes {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    /// The modes of a reference's attribute made from a definition with these: AutoCAD keeps
    /// only Lock position there.
    pub fn for_reference(self) -> Self {
        AttribModes { lock_position: self.lock_position, ..Self::default() }
    }
}

/// The multiline text of a multiline attribute.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MultilineAttrib {
    pub mtext: MText,
    /// The plain text `mtext`'s contents read as: an attribute whose value differs was edited
    /// since, and its value replaces the contents.
    pub read_as: String,
}

impl MultilineAttrib {
    /// This text placed by `m` (a block reference's transform, for its attribute made from a
    /// definition).
    pub fn transformed(&self, m: &Mat3) -> MultilineAttrib {
        let mut k = EntityKind::MText(self.mtext.clone());
        k.transform(m);
        let mtext = if let EntityKind::MText(t) = k { t } else { self.mtext.clone() };
        MultilineAttrib { mtext, read_as: self.read_as.clone() }
    }
}

impl Attrib {
    /// Move a multiline attribute's text by `m` along with the attribute (nothing for others).
    pub fn transform_multiline(&mut self, m: &Mat3) {
        if let Some(ml) = &mut self.multiline {
            *ml = ml.transformed(m);
        }
    }

    /// A multiline attribute's text as drawn and saved: its multiline text, with the contents
    /// replaced by the value when the value was edited since it was read.
    pub fn multiline_text(&self) -> Option<MText> {
        let m = self.multiline.as_ref()?;
        let mut t = m.mtext.clone();
        if self.text.value != m.read_as {
            t.contents = mtext_literal(&self.text.value);
        }
        Some(t)
    }
}

/// `s` as MTEXT contents that read back as `s`: backslashes and braces escaped, line breaks as
/// paragraph breaks.
pub fn mtext_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            '\n' => out.push_str("\\P"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Properties set on one attribute of a block reference (an ATTRIB's layer, colour, linetype and
/// lineweight), overriding those of its definition.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AttribProps {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linetype: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lineweight: Option<Lineweight>,
}

impl AttribProps {
    /// Nothing set: the attribute is drawn with its definition's properties.
    pub fn is_empty(&self) -> bool {
        *self == AttribProps::default()
    }
    /// `base` (the definition's properties) with the ones set here in place.
    pub fn over(&self, base: &Common) -> Common {
        Common {
            layer: self.layer.as_deref().map_or_else(|| base.layer.clone(), Name::from),
            color: self.color.unwrap_or(base.color),
            linetype: self.linetype.as_deref().map_or_else(|| base.linetype.clone(), Name::from),
            lineweight: self.lineweight.unwrap_or(base.lineweight),
            ..base.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Insert {
    pub block: String,
    pub insert: Vec3,
    #[serde(default = "unit_scale")]
    pub scale: Vec3,
    #[serde(default)]
    pub rotation: f64,
    #[serde(default)]
    pub attribs: Vec<Attrib>,
    #[serde(default = "one_u")]
    pub cols: u32,
    #[serde(default = "one_u")]
    pub rows: u32,
    #[serde(default)]
    pub col_spacing: f64,
    #[serde(default)]
    pub row_spacing: f64,
    /// XCLIP: only the part of the block inside this boundary shows and plots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Box<XClip>>,
}

/// A block reference's clip boundary (XCLIP), in the block definition's coordinates, so it
/// moves, turns and scales with the reference.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XClip {
    /// The boundary polygon (a rectangle is its four corners).
    pub boundary: Vec<Vec2>,
    /// XCLIP ON / OFF: an off clip is kept but the whole block shows.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Inverted: the part inside the boundary is hidden instead.
    #[serde(default)]
    pub inverted: bool,
    /// XCLIP Clipdepth: the front clipping plane, as a height above the boundary's plane (block
    /// coordinates); objects entirely above it are hidden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front: Option<f64>,
    /// The back clipping plane (a height, usually below the boundary's plane); objects entirely
    /// below it are hidden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<f64>,
}

impl XClip {
    /// Whether the clip shows anything different from the whole block.
    pub fn active(&self) -> bool {
        self.enabled && self.boundary.len() >= 3 && self.boundary.iter().all(|p| p.is_finite())
    }
    /// Whether block object `e` (block coordinates) is hidden by the clipping planes: it lies
    /// entirely in front of the front plane or behind the back plane.
    pub fn beyond_depth(&self, e: &EntityKind) -> bool {
        if self.front.is_none() && self.back.is_none() {
            return false;
        }
        let (lo, hi) = match e.points3d() {
            Some((pts, _)) if !pts.is_empty() => {
                pts.iter().filter(|p| p.z.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.z), hi.max(p.z)))
            }
            _ => (e.elevation(), e.elevation()),
        };
        self.front.is_some_and(|f| f.is_finite() && lo > f) || self.back.is_some_and(|b| b.is_finite() && hi < b)
    }
}
fn unit_scale() -> Vec3 {
    Vec3::new(1.0, 1.0, 1.0)
}
fn one_u() -> u32 {
    1
}
impl Insert {
    /// Block-to-world transform (2D part).
    pub fn transform(&self, base: Vec2) -> Mat3 {
        Mat3::translate(self.insert.xy())
            .then_before(Mat3::rotate(self.rotation))
            .then_before(Mat3::scale(self.scale.x, self.scale.y))
            .then_before(Mat3::translate(-base))
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DimKind {
    /// Rotated linear dimension (horizontal = 0, vertical = 90°).
    Linear {
        rotation: f64,
    },
    Aligned,
    Angular,
    Angular3P,
    Diameter,
    Radius,
    Ordinate {
        x_type: bool,
    },
    ArcLength,
}
/// A dimension. Definition points follow DXF: `defpt` (10: dimension line point),
/// `p13`/`p14` (extension origins), `p15`/`p16` (arc/angle points), `text_mid` (11).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dimension {
    pub kind: DimKind,
    pub defpt: Vec3,
    pub text_mid: Vec3,
    #[serde(default)]
    pub p13: Vec3,
    #[serde(default)]
    pub p14: Vec3,
    #[serde(default)]
    pub p15: Vec3,
    #[serde(default)]
    pub p16: Vec3,
    /// "" = measured value, "<>" inside = measurement placeholder, " " = suppressed.
    #[serde(default)]
    pub text: String,
    #[serde(default = "standard")]
    pub style: String,
    #[serde(default)]
    pub measurement: f64,
    #[serde(default)]
    pub text_rotation: f64,
    /// User moved the text (text_mid is authoritative).
    #[serde(default)]
    pub user_text_pos: bool,
    /// Insertion point (DXF group 12): a dimension moved by an older AutoCAD keeps its offset
    /// here with the `*D` block's contents left where they were, and is drawn translated by it.
    /// Zero once the geometry is regenerated from the definition points.
    #[serde(default)]
    pub insertion_point: Vec3,
    /// Anonymous block with the rendered geometry (from files); regenerated when edited.
    #[serde(default)]
    pub block: Option<String>,
    /// Per-dimension style overrides (DIMOVERRIDE): DimStyle field names (camelCase) → values,
    /// merged over the named style.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub overrides: serde_json::Map<String, serde_json::Value>,
    /// Associativity: which definition points follow which objects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assoc: Vec<DimAssoc>,
    /// Oblique extension lines, jogs, breaks and inspection frames.
    #[serde(default, skip_serializing_if = "DimMarks::is_empty")]
    pub marks: DimMarks,
}

impl Dimension {
    /// The definition points this kind of dimension keeps in its fields (JSON names), besides
    /// `defpt`. The others are placeholders (a linear dimension has no `p15`/`p16`, a radius or
    /// diameter dimension no `p13`/`p14`/`p16`, and the text of a linear, aligned, radius or diameter dimension
    /// that the user didn't move is placed by the style, not by `text_mid`): moving the
    /// dimension must not move them, and a file need not keep them.
    pub fn unused_points(&self) -> &'static [&'static str] {
        match (&self.kind, self.user_text_pos) {
            (DimKind::Linear { .. } | DimKind::Aligned, false) => &["p15", "p16", "textMid"],
            (DimKind::Linear { .. } | DimKind::Aligned, true) => &["p15", "p16"],
            (DimKind::Radius | DimKind::Diameter, false) => &["p13", "p14", "p16", "textMid"],
            (DimKind::Radius | DimKind::Diameter, true) => &["p13", "p14", "p16"],
            _ => &[],
        }
    }

    /// The points a move, copy, rotation, scaling or mirror carries along: `defpt` and every
    /// point of [`Self::unused_points`]'s complement.
    pub fn used_points_mut(&mut self) -> Vec<&mut Vec3> {
        let unused = self.unused_points();
        let is = |n: &str| !unused.contains(&n);
        let Self { defpt, text_mid, p13, p14, p15, p16, .. } = self;
        let mut v = vec![defpt];
        for (n, p) in [("textMid", text_mid), ("p13", p13), ("p14", p14), ("p15", p15), ("p16", p16)] {
            if is(n) {
                v.push(p);
            }
        }
        v
    }

    /// The direction of a linear or aligned dimension's line (`None` for other kinds).
    fn line_dir(&self) -> Option<Vec2> {
        let dir = match self.kind {
            DimKind::Linear { rotation } => Vec2::from_angle(rotation),
            DimKind::Aligned => (self.p14.xy() - self.p13.xy()).normalized(),
            _ => return None,
        };
        (dir != Vec2::ZERO && dir.is_finite()).then_some(dir)
    }

    /// Where the dimension line grip goes: for a linear or aligned dimension the end of the
    /// dimension line at the second extension line (any point of the line is a valid `defpt`);
    /// otherwise `defpt`.
    pub fn line_grip(&self) -> Vec2 {
        let on = self.defpt.xy();
        match self.line_dir() {
            Some(dir) => {
                let q = on + dir * (self.p14.xy() - on).dot(dir);
                if q.is_finite() { q } else { on }
            }
            None => on,
        }
    }

    /// Where the text grip goes: the text the user placed, or for a linear or aligned dimension
    /// with its text in the default place the middle of the dimension line (where that text is
    /// drawn; `text_mid` isn't kept up to date then).
    pub fn text_grip(&self) -> Vec2 {
        if self.user_text_pos {
            return self.text_mid.xy();
        }
        let (p1, p2, on) = (self.p13.xy(), self.p14.xy(), self.defpt.xy());
        let Some(dir) = self.line_dir() else { return self.text_mid.xy() };
        let foot = |p: Vec2| on + dir * (p - on).dot(dir);
        let m = foot(p1).mid(foot(p2));
        if m.is_finite() { m } else { self.text_mid.xy() }
    }
}

/// What dimension edits add to a dimension's drawing: DIMEDIT Oblique, DIMJOGLINE, DIMJOGGED,
/// DIMBREAK and DIMINSPECT.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DimMarks {
    /// Angle (radians) of the extension lines of a linear or aligned dimension; None =
    /// perpendicular to the dimension line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oblique: Option<f64>,
    /// A jog on the dimension line of a linear or aligned dimension, at this point (DIMJOGLINE).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jog_line: Option<Vec3>,
    /// A jogged radius dimension (DIMJOGGED).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jogged: Option<JoggedRadius>,
    /// Gaps in the dimension and extension lines (DIMBREAK).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub breaks: Vec<DimBreak>,
    /// The objects DIMBREAK Auto breaks the dimension at: its automatic breaks are worked out
    /// again where they cross it whenever they or the dimension change (associative breaks).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub break_objects: Vec<Handle>,
    /// Inspection frame, label and rate (DIMINSPECT).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspect: Option<Inspection>,
    /// The first / second arrowhead of a linear or aligned dimension is flipped to the other
    /// side of its extension line (the Flip Arrow grip option).
    #[serde(skip_serializing_if = "no_flip")]
    pub flip_arrows: [bool; 2],
    /// Definition points ("p13", "defpt", …) that lost their association because the object
    /// they were attached to was erased: the annotation monitor's badge (ANNOMONITOR).
    /// DIMREASSOCIATE and DIMDISASSOCIATE clear it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orphaned: Vec<String>,
}

fn no_flip(f: &[bool; 2]) -> bool {
    !f.iter().any(|b| *b)
}

impl DimMarks {
    pub fn is_empty(&self) -> bool {
        *self == DimMarks::default()
    }

    /// Transform the points and angles (part of [`EntityKind::transform`]).
    fn transform(&mut self, t3: &dyn Fn(&mut Vec3), rot: f64, s: f64, mirror: bool) {
        if let Some(a) = &mut self.oblique {
            *a = cadaddy_geom::norm_angle(if mirror { rot - (*a - rot) } else { *a + rot });
        }
        if let Some(j) = &mut self.jog_line {
            t3(j);
        }
        if let Some(j) = &mut self.jogged {
            t3(&mut j.center);
            t3(&mut j.jog);
        }
        for b in &mut self.breaks {
            t3(&mut b.at);
            b.size *= s;
        }
    }
}

/// The definition of a jogged radius dimension: the dimension line starts at an overriding
/// centre and jogs on its way to the arc.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JoggedRadius {
    /// Where the dimension line starts instead of the true centre.
    pub center: Vec3,
    /// The middle of the jog.
    pub jog: Vec3,
}

/// A gap in a dimension's lines: everything within `size / 2` of `at` is left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DimBreak {
    pub at: Vec3,
    pub size: f64,
    /// Made by DIMBREAK Auto (recomputed by the next Auto) rather than picked by hand.
    pub auto: bool,
}

/// An inspection dimension (DIMINSPECT).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Inspection {
    /// Frame shape: 0 round ends, 1 angular ends, 2 none.
    pub shape: u8,
    /// Text left of the value ("" = none).
    pub label: String,
    /// Inspection rate right of the value ("" = none).
    pub rate: String,
}

/// A dimension definition point that follows an object (associative dimensions).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DimAssoc {
    /// Definition point: "defpt", "p13", "p14", "p15" or "p16".
    pub point: String,
    /// The object it is attached to.
    pub handle: Handle,
    pub snap: AssocSnap,
}

/// Where on the object an associative definition point sits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AssocSnap {
    /// Start point of a line/arc (or polyline vertex 0).
    Start,
    /// End point of a line/arc.
    End,
    Mid,
    /// Centre of a circle/arc.
    Center,
    /// On a circle/arc at a fixed angle (radians) from its centre.
    OnCircle {
        angle: f64,
    },
    /// Intersection of this (line) object with another line.
    Intersection {
        other: Handle,
    },
    /// Vertex `index` of a polyline.
    Vertex {
        index: usize,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Leader {
    pub vertices: Vec<Vec3>,
    #[serde(default = "yes")]
    pub arrow: bool,
    #[serde(default)]
    pub spline: bool,
    #[serde(default = "standard")]
    pub style: String,
}
fn yes() -> bool {
    true
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MLeader {
    pub leaders: Vec<Vec<Vec3>>,
    pub landing: Vec3,
    pub dogleg: f64,
    pub text: Option<MText>,
    #[serde(default = "standard")]
    pub style: String,
    #[serde(default = "one")]
    pub arrow_size: f64,
    /// Leader lines are smooth curves through their points (leader type Spline). An empty
    /// `leaders` is a multileader without a leader line (leader type None).
    #[serde(default)]
    pub spline: bool,
    /// Block content in place of the text: a block reference placed at the landing.
    #[serde(default)]
    pub block: Option<Insert>,
    /// Further landings (DXF: further `LEADER{` roots), each with its own dogleg and leader
    /// lines: a multileader with leaders on both sides of its content. `leaders`, `landing` and
    /// `dogleg` are the first root.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roots: Vec<LeaderRoot>,
    /// Per-object overrides of the style: leader line colour and linetype, the arrowhead (a
    /// dimension arrowhead name such as "_DOT"; `None`: closed filled) and a frame around the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_color: Option<cadaddy_color::Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_linetype: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrow: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text_frame: bool,
}

/// A further landing of a multileader ([`MLeader::roots`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LeaderRoot {
    /// Where the leader lines end and the dogleg starts.
    pub landing: Vec3,
    /// The dogleg's length, and its direction along X: +1 to the right, -1 to the left.
    pub dogleg: f64,
    pub dir: f64,
    /// The leader lines, each from its arrowhead (the landing is not repeated).
    pub leaders: Vec<Vec<Vec3>>,
}

impl MLeader {
    /// Each leader line as drawn: through its points to its landing, smoothed for spline
    /// leaders; the first root's lines, then the further roots'.
    pub fn leader_paths(&self) -> Vec<Vec<Vec2>> {
        let path = |l: &Vec<Vec3>, land: Vec3| {
            let pts: Vec<Vec2> = l.iter().map(|v| v.xy()).chain(std::iter::once(land.xy())).collect();
            if self.spline && pts.len() > 2 { GSpline::from_fit_points(&pts).tessellate(1e-3) } else { pts }
        };
        self.leaders
            .iter()
            .map(|l| path(l, self.landing))
            .chain(self.roots.iter().flat_map(|r| r.leaders.iter().map(move |l| path(l, r.landing))))
            .collect()
    }
    /// How many leader lines there are over every root.
    pub fn leader_count(&self) -> usize {
        self.leaders.len() + self.roots.iter().map(|r| r.leaders.len()).sum::<usize>()
    }
    /// The dogleg of each further root, from its landing.
    pub fn root_doglegs(&self) -> Vec<[Vec2; 2]> {
        self.roots
            .iter()
            .filter(|r| r.dogleg > 0.0 && r.dogleg.is_finite() && !r.leaders.is_empty())
            .map(|r| [r.landing.xy(), r.landing.xy() + Vec2::new(r.dogleg * r.dir.signum(), 0.0)])
            .collect()
    }
}
/// A hatch boundary loop: closed polyline with bulges.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HatchLoop {
    pub vertices: Vec<PolyVertex>,
    #[serde(default)]
    pub outer: bool,
    /// The objects the loop was made from (DXF group 97 count, 330 handles): an associative
    /// hatch re-fills the loop from them when they change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Handle>,
    /// The loop's exact edges when it has curves `vertices` can't hold (elliptical arcs,
    /// splines): `vertices` is then their tessellation (for filling and picking), and files,
    /// areas and transforms use the edges. Empty for loops of lines and arcs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<cadaddy_geom::LoopEdge>,
}

impl HatchLoop {
    /// A loop of exact edges: `vertices` from them (lines and arcs exactly, other curves within
    /// a tolerance relative to the loop's size); `curves` kept when there is a curve vertices
    /// can't hold.
    pub fn from_curves(curves: Vec<cadaddy_geom::LoopEdge>, outer: bool, sources: Vec<Handle>) -> HatchLoop {
        let vertices = cadaddy_geom::loop_vertices(&curves, curve_tolerance(&curves));
        let exact_needed = curves.iter().any(|c| matches!(c, cadaddy_geom::LoopEdge::Ellipse { .. } | cadaddy_geom::LoopEdge::Spline(_)));
        HatchLoop { vertices, outer, sources, curves: if exact_needed { curves } else { Vec::new() } }
    }

    /// The loop's signed area (positive counterclockwise): exact from its edges when it has
    /// curves, else the bulge polyline's.
    pub fn area(&self) -> f64 {
        if self.curves.is_empty() {
            cadaddy_geom::Polyline { vertices: self.vertices.clone(), closed: true }.area()
        } else {
            cadaddy_geom::loop_area(&self.curves)
        }
    }

    /// Transform the loop by `m` (`mirror`: `m` reverses orientation): exact edges stay exact
    /// and the vertices are made from them again.
    pub fn transform(&mut self, m: &Mat3, mirror: bool) {
        if !self.curves.is_empty() {
            for c in &mut self.curves {
                c.transform(m);
            }
            self.vertices = cadaddy_geom::loop_vertices(&self.curves, curve_tolerance(&self.curves));
            return;
        }
        for v in &mut self.vertices {
            v.p = m.apply(v.p);
            if mirror {
                v.bulge = -v.bulge;
            }
        }
    }
}

/// The tessellation tolerance for a loop's curves: 1e-4 of their extent (curves too small or
/// broken to measure get a tiny absolute one).
fn curve_tolerance(curves: &[cadaddy_geom::LoopEdge]) -> f64 {
    let mut pts = Vec::new();
    for c in curves.iter().take(10_000) {
        pts.push(c.start_point());
        pts.push(c.end_point());
    }
    let b = cadaddy_geom::Bounds2::from_points(pts.into_iter().filter(|p| p.is_finite()));
    if b.is_empty() { 1e-6 } else { ((b.width() + b.height()) * 1e-4).max(1e-9) }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hatch {
    pub pattern: String,
    pub solid: bool,
    pub loops: Vec<HatchLoop>,
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub angle: f64,
    #[serde(default)]
    pub associative: bool,
    /// 0 normal (odd parity), 1 outer, 2 ignore.
    #[serde(default)]
    pub style: u8,
    #[serde(default)]
    pub elevation: f64,
    /// Gradient fill: name + second colour.
    #[serde(default)]
    pub gradient: Option<Gradient>,
    #[serde(default)]
    pub origin: Vec2,
    #[serde(default)]
    pub background: Option<Color>,
    /// The pattern's line families as a file defined them, for a pattern that isn't in the
    /// standard library (unit scale and angle, like the library's; empty otherwise).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pattern_lines: Vec<crate::library::PatternLine>,
}
impl Hatch {
    /// After the hatch was copied together with other objects: each boundary object that was
    /// copied too (`copies`: old handle → new handle) is followed to its copy. A boundary that
    /// was not copied stays behind, so the loop drops it, and a hatch with a loop left without
    /// a boundary object is no longer associative (nothing for it to follow).
    pub fn remap_sources(&mut self, copies: &std::collections::HashMap<Handle, Handle>) {
        for l in &mut self.loops {
            l.sources = l.sources.iter().filter_map(|s| copies.get(s).copied()).collect();
        }
        if self.loops.iter().any(|l| l.sources.is_empty()) {
            self.associative = false;
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gradient {
    pub name: String,
    pub color1: Color,
    pub color2: Color,
    #[serde(default)]
    pub angle: f64,
    #[serde(default)]
    pub centered: bool,
}
/// SOLID / TRACE: up to four corners (DXF order 1,2,4,3 when drawn).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Solid {
    pub corners: [Vec3; 4],
}
/// Longest shape name kept (SHAPE, files read).
pub const MAX_SHAPE_NAME: usize = 255;
/// Most shape files one drawing loads.
pub const MAX_SHAPE_FILES: usize = 256;

/// SHAPE: a shape from a loaded shape file (`.shx`, see LOAD), called by its name. Its vectors
/// are scaled so one unit of the file is `size / above` (`above`: the file's font height, 1 for
/// a plain shape file).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub insert: Vec3,
    pub name: String,
    pub size: f64,
    /// Radians.
    #[serde(default)]
    pub rotation: f64,
    #[serde(default = "one")]
    pub width_factor: f64,
    /// Radians.
    #[serde(default)]
    pub oblique: f64,
}

impl Shape {
    /// The square the shape is sized by (its insertion point to `size` up and across), turned
    /// by its rotation: an estimate of where it lies when the file isn't at hand.
    pub fn frame(&self) -> [Vec2; 4] {
        let s = if self.size.is_finite() { self.size.abs() } else { 0.0 };
        let w = s * if self.width_factor.is_finite() { self.width_factor.abs() } else { 1.0 };
        let (u, v) = (Vec2::from_angle(self.rotation), Vec2::from_angle(self.rotation).perp());
        let o = self.insert.xy();
        [o, o + u * w, o + u * w + v * s, o + v * s]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Face3d {
    pub corners: [Vec3; 4],
    #[serde(default)]
    pub hidden_edges: u8,
}
/// A polygon mesh: shared vertices and faces of three or more of them. MESH (a subdivision mesh,
/// kept at its base level), the old POLYLINE polyface mesh (flag 64) and M×N polygon mesh (flag
/// 16) are all this; `kind` says which, so a file gets back what it had.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mesh {
    pub vertices: Vec<Vec3>,
    pub faces: Vec<MeshFace>,
    #[serde(default)]
    pub kind: MeshKind,
}

/// One face of a [`Mesh`]: its vertices by index, in order round the face.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeshFace {
    pub v: Vec<u32>,
    /// Bit `i`: the edge from vertex `i` to the next is invisible (a polyface's negative index).
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub hidden: u64,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// Which DXF object a [`Mesh`] is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum MeshKind {
    /// MESH (AcDbSubDMesh) with its smoothing level (drawn at the base level).
    #[default]
    Subd,
    /// POLYLINE polyface mesh (flag 64).
    Polyface,
    /// POLYLINE M×N polygon mesh (flag 16): `m` rows of `n` vertices, closed across rows or
    /// columns.
    Polygon { m: u32, n: u32, closed_m: bool, closed_n: bool },
}

/// Most vertices, faces and vertices per face a mesh read from a file may have.
pub const MAX_MESH_VERTICES: usize = 4_000_000;
pub const MAX_MESH_FACES: usize = 4_000_000;
pub const MAX_FACE_VERTICES: usize = 1024;

impl Mesh {
    /// The faces as their corner points (faces naming a missing vertex are left out).
    pub fn face_points(&self) -> impl Iterator<Item = Vec<Vec3>> + '_ {
        self.faces.iter().filter_map(|f| f.v.iter().map(|i| self.vertices.get(*i as usize).copied()).collect::<Option<Vec<Vec3>>>())
    }

    /// The visible edges, each once: vertex index pairs (lower first).
    pub fn edges(&self) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for f in &self.faces {
            let n = f.v.len();
            for i in 0..n {
                if i < 64 && f.hidden & (1 << i) != 0 {
                    continue;
                }
                let (Some(&a), Some(&b)) = (f.v.get(i), f.v.get((i + 1) % n)) else { continue };
                if a != b {
                    out.push((a.min(b), a.max(b)));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Marks invisible every edge shared by exactly two faces that lie in one plane and face the
    /// same way: the seams a triangulation or a split leaves inside one flat surface (a roof top
    /// ear-clipped into a fan of triangles). Outline and crease edges stay visible. Corners at the
    /// same place are one corner even when the mesh repeats them. Returns how many edges it hid.
    ///
    /// For meshes CADaddy generates (a polyface's hidden-edge flag); a mesh read from a file keeps
    /// the edges its author chose.
    pub fn hide_flat_seams(&mut self) -> usize {
        if self.faces.len() > MAX_MESH_FACES || self.vertices.len() > MAX_MESH_VERTICES {
            return 0;
        }
        // One id per place: generated meshes may repeat a corner for each face.
        let mut at: std::collections::HashMap<[i64; 3], u32> = std::collections::HashMap::new();
        let weld: Vec<u32> = self
            .vertices
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let own = u32::try_from(i).unwrap_or(u32::MAX);
                if !(v.is_finite() && v.x.abs() < 1e12 && v.y.abs() < 1e12 && v.z.abs() < 1e12) {
                    return own;
                }
                let key = [(v.x * 1e6).round() as i64, (v.y * 1e6).round() as i64, (v.z * 1e6).round() as i64];
                *at.entry(key).or_insert(own)
            })
            .collect();
        // Each face's unit normal (Newell's method, so a planar polygon of any size has one).
        let normals: Vec<Option<Vec3>> = self
            .faces
            .iter()
            .map(|f| {
                let pts: Option<Vec<Vec3>> = f.v.iter().map(|i| self.vertices.get(*i as usize).copied()).collect();
                // Taken about the face's first corner, so far from the origin it keeps its precision.
                let o = *pts?.first()?;
                let pts: Vec<Vec3> = f.v.iter().filter_map(|i| self.vertices.get(*i as usize)).map(|p| *p - o).collect();
                let mut n = Vec3::new(0.0, 0.0, 0.0);
                for (k, a) in pts.iter().enumerate() {
                    let b = pts.get((k + 1) % pts.len())?;
                    n = n + Vec3::new((a.y - b.y) * (a.z + b.z), (a.z - b.z) * (a.x + b.x), (a.x - b.x) * (a.y + b.y));
                }
                let len = n.len();
                (len.is_finite() && len > 1e-12).then(|| n * (1.0 / len))
            })
            .collect();
        // Every edge by its two places: (low, high, face, edge index in the face).
        let mut edges: Vec<(u32, u32, usize, usize)> = Vec::new();
        for (fi, f) in self.faces.iter().enumerate() {
            let n = f.v.len();
            for k in 0..n.min(64) {
                let (Some(a), Some(b)) = (f.v.get(k), f.v.get((k + 1) % n)) else { continue };
                let (Some(&a), Some(&b)) = (weld.get(*a as usize), weld.get(*b as usize)) else { continue };
                if a != b {
                    edges.push((a.min(b), a.max(b), fi, k));
                }
            }
        }
        edges.sort_unstable();
        let mut hidden = 0usize;
        let mut i = 0usize;
        while let Some(&(a, b, f0, k0)) = edges.get(i) {
            let run = edges.get(i..).unwrap_or(&[]).iter().take_while(|e| e.0 == a && e.1 == b).count().max(1);
            if run == 2
                && let Some(&(_, _, f1, k1)) = edges.get(i + 1)
                && f0 != f1
                && let (Some(Some(n0)), Some(Some(n1))) = (normals.get(f0), normals.get(f1))
                && n0.dot(*n1) > 1.0 - 1e-8
            {
                for (f, k) in [(f0, k0), (f1, k1)] {
                    if let Some(face) = self.faces.get_mut(f) {
                        face.hidden |= 1 << k;
                    }
                }
                hidden += 1;
            }
            i += run;
        }
        hidden
    }

    /// The faces as triangles (fans from each face's first vertex), as corner points.
    pub fn triangles(&self) -> Vec<[Vec3; 3]> {
        let mut out = Vec::new();
        for pts in self.face_points() {
            let Some(first) = pts.first().copied() else { continue };
            for w in pts.get(1..).unwrap_or(&[]).windows(2) {
                if let [b, c] = w {
                    out.push([first, *b, *c]);
                }
            }
        }
        out
    }

    /// The faces as 3D faces (triangles and quads directly; larger faces fanned), as EXPLODE
    /// makes them.
    pub fn to_faces(&self) -> Vec<Face3d> {
        let mut out = Vec::new();
        for (f, pts) in self.faces.iter().zip(self.face_points()) {
            match pts.as_slice() {
                [a, b, c] => {
                    out.push(Face3d { corners: [*a, *b, *c, *c], hidden_edges: (f.hidden & 7) as u8 | if f.hidden & 4 != 0 { 8 } else { 0 } })
                }
                [a, b, c, d] => out.push(Face3d { corners: [*a, *b, *c, *d], hidden_edges: (f.hidden & 15) as u8 }),
                _ => {
                    let Some(first) = pts.first().copied() else { continue };
                    for w in pts.get(1..).unwrap_or(&[]).windows(2) {
                        if let [b, c] = w {
                            out.push(Face3d { corners: [first, *b, *c, *c], hidden_edges: 0 });
                        }
                    }
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RayLine {
    pub base: Vec3,
    pub dir: Vec3,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewport {
    pub center: Vec3,
    pub width: f64,
    pub height: f64,
    pub view_center: Vec2,
    pub view_height: f64,
    #[serde(default)]
    pub id: u32,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub frozen_layers: Vec<String>,
    /// Per-viewport layer colour overrides (VP Color in the Layer Properties Manager).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_colors: Vec<(String, Color)>,
    /// Per-viewport layer linetype overrides (VP Linetype).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_linetypes: Vec<(String, String)>,
    /// Per-viewport layer lineweight overrides (VP Lineweight).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layer_lineweights: Vec<(String, Lineweight)>,
    /// The paper-space entity whose outline clips the viewport (a closed polyline, circle,
    /// ellipse or spline; DXF group 340). `None`: the rectangle `center`/`width`/`height`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Handle>,
    /// Display on (MVIEW ON/OFF). An off viewport shows its border but no model space.
    #[serde(default = "yes")]
    pub on: bool,
    /// View twist (radians, counterclockwise; DXF group 51): model space is shown turned by
    /// this angle about the view centre.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub twist: f64,
    /// The viewport's own annotation scale (a name in the drawing's scale list), apart from its
    /// zoom scale; `None` follows the viewport's scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anno_scale: Option<String>,
}
impl Viewport {
    /// The model-space point shown at paper point `p` (`None` for a degenerate viewport).
    pub fn to_model(&self, p: Vec2) -> Option<Vec2> {
        let k = self.view_height / self.height;
        let q = self.view_center + (p - self.center.xy()).rotate(-self.twist) * k;
        (k.is_finite() && k > 0.0 && q.is_finite()).then_some(q)
    }
    /// The paper point where model-space point `m` is shown (`None` for a degenerate viewport).
    pub fn to_paper(&self, m: Vec2) -> Option<Vec2> {
        let s = self.height / self.view_height;
        let q = self.center.xy() + (m - self.view_center).rotate(self.twist) * s;
        (s.is_finite() && s > 0.0 && q.is_finite()).then_some(q)
    }
}
impl Default for Viewport {
    fn default() -> Self {
        Viewport {
            center: Vec3::ZERO,
            width: 1.0,
            height: 1.0,
            view_center: Vec2::ZERO,
            view_height: 1.0,
            id: 0,
            locked: false,
            frozen_layers: Vec::new(),
            layer_colors: Vec::new(),
            layer_linetypes: Vec::new(),
            layer_lineweights: Vec::new(),
            clip: None,
            on: true,
            twist: 0.0,
            anno_scale: None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub insert: Vec3,
    /// One pixel's width (U) and height (V) vectors in drawing units.
    pub u: Vec3,
    pub v: Vec3,
    /// Image size in pixels.
    pub size: Vec2,
    /// The image file (its IMAGEDEF object's path).
    pub path: String,
    /// The image definition's name (its key in the drawing's image dictionary).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Clip boundary in pixel coordinates (origin at the top-left corner of the image, y down):
    /// two opposite corners of a rectangle, or a polygon's vertices. Empty: the whole image.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clip: Vec<Vec2>,
    /// The clip boundary is applied.
    #[serde(default)]
    pub clipping: bool,
    /// Display flags: 1 show the image, 2 show it when not aligned with the screen, 4 use the
    /// clip boundary, 8 transparency on.
    #[serde(default = "image_display")]
    pub display: u16,
    /// Brightness, contrast and fade, 0..=100.
    #[serde(default = "image_fifty")]
    pub brightness: u8,
    #[serde(default = "image_fifty")]
    pub contrast: u8,
    #[serde(default)]
    pub fade: u8,
    /// The definition's default size of one pixel and its resolution unit (0 none, 2 cm, 5 inch).
    #[serde(default = "image_pixel")]
    pub pixel_size: Vec2,
    #[serde(default)]
    pub resolution_units: u8,
}
/// A PDF underlay (PDFATTACH): a page of a PDF file shown in place, not converted. The page's
/// content (in sheet inches, origin at its lower-left corner) is mapped by `u` (one sheet inch
/// along the page's x axis) and `v` (along its y axis) from `insert`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Underlay {
    pub insert: Vec3,
    pub u: Vec3,
    pub v: Vec3,
    /// The page size in sheet inches.
    pub size: Vec2,
    /// The PDF, DGN, DWF or DWFx file (its PDFDEFINITION's, DGNDEFINITION's or DWFDEFINITION's
    /// path).
    pub path: String,
    /// 1-based page number.
    #[serde(default = "first_page")]
    pub page: u32,
    /// The definition's name (the file name and page by default).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Clip boundary in page coordinates (sheet inches): two opposite corners of a rectangle or a
    /// polygon's vertices. Empty: the whole page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clip: Vec<Vec2>,
    #[serde(default)]
    pub clipping: bool,
    /// Fade 0..=80, contrast 20..=100 (PDFADJUST).
    #[serde(default = "underlay_fade")]
    pub fade: u8,
    #[serde(default = "underlay_contrast")]
    pub contrast: u8,
    #[serde(default)]
    pub monochrome: bool,
    /// The page's layers turned off (PDFLAYERS).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers_off: Vec<String>,
}
fn first_page() -> u32 {
    1
}
fn underlay_fade() -> u8 {
    25
}
fn underlay_contrast() -> u8 {
    20
}

impl Underlay {
    /// The four corners of the page as placed.
    pub fn corners(&self) -> [Vec2; 4] {
        let o = self.insert.xy();
        let (u, v) = (self.u.xy() * self.size.x, self.v.xy() * self.size.y);
        [o, o + u, o + u + v, o + v]
    }
    /// A DGN underlay (DGNATTACH): its file is a `.dgn`; its "page" is the design file's model,
    /// in its master units, shifted so its extents start at the origin.
    pub fn is_dgn(&self) -> bool {
        self.path.trim().to_ascii_lowercase().ends_with(".dgn")
    }
    /// A DWF underlay (DWFATTACH): its file is a `.dwf` or `.dwfx`; its page is a sheet of the
    /// DWF read in sheet inches.
    pub fn is_dwf(&self) -> bool {
        let p = self.path.trim().to_ascii_lowercase();
        p.ends_with(".dwf") || p.ends_with(".dwfx")
    }
    /// Page coordinates (sheet inches) → drawing coordinates.
    pub fn transform(&self) -> cadaddy_geom::Mat3 {
        let (u, v, o) = (self.u.xy(), self.v.xy(), self.insert.xy());
        cadaddy_geom::Mat3 { a: u.x, b: u.y, c: v.x, d: v.y, e: o.x, f: o.y }
    }
}

fn image_display() -> u16 {
    7
}
fn image_fifty() -> u8 {
    50
}
fn image_pixel() -> Vec2 {
    Vec2::new(1.0, 1.0)
}
impl Default for Image {
    fn default() -> Self {
        Image {
            insert: Vec3::ZERO,
            u: Vec3::new(1.0, 0.0, 0.0),
            v: Vec3::new(0.0, 1.0, 0.0),
            size: Vec2::new(1.0, 1.0),
            path: String::new(),
            name: String::new(),
            clip: Vec::new(),
            clipping: false,
            display: image_display(),
            brightness: image_fifty(),
            contrast: image_fifty(),
            fade: 0,
            pixel_size: image_pixel(),
            resolution_units: 0,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableCell {
    pub text: String,
    #[serde(default)]
    pub merged: Option<(u32, u32)>,
    /// The cell's own cell style; empty: its row's.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub style: String,
    /// A formula (`=Sum(A1:B3)`); `text` holds its value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    /// The cell's own text height (DXF 140 in the cell record), before the table's scale;
    /// `None`: its cell style's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_height: Option<f64>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    pub insert: Vec3,
    pub col_widths: Vec<f64>,
    pub row_heights: Vec<f64>,
    pub cells: Vec<Vec<TableCell>>,
    #[serde(default = "standard")]
    pub style: String,
    #[serde(default = "default_text_h")]
    pub text_height: f64,
    /// First row is a title (merged across, larger text).
    #[serde(default)]
    pub title: bool,
    /// The row after the title holds column headers.
    #[serde(default)]
    pub header: bool,
    /// The cell style of each row; missing or empty: by position (Title, Header, Data).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row_styles: Vec<String>,
    /// Table breaking (TABLEBREAK): the table drawn in several parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breaks: Option<crate::TableBreak>,
    /// The CSV file the cells come from (DATALINK).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_link: Option<crate::DataLink>,
    /// The block counts the cells show (COUNTTABLE).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<crate::CountLink>,
}
fn default_text_h() -> f64 {
    0.18
}
mod region;
pub use region::*;

/// A raw DXF group: kept for round-tripping entities we do not model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RawTag {
    pub code: i32,
    pub value: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unknown {
    pub dxf_type: String,
    pub tags: Vec<RawTag>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum EntityKind {
    Line(Line),
    Point(Point),
    Circle(Circle),
    Arc(Arc),
    Ellipse(Ellipse),
    LwPolyline(LwPolyline),
    Polyline3d(Polyline3d),
    Spline(Box<GSpline>),
    Helix(Helix),
    Ray(RayLine),
    XLine(RayLine),
    Text(Text),
    MText(MText),
    AttDef(Box<Attrib>),
    Insert(Insert),
    Dimension(Box<Dimension>),
    MLine(Box<MLine>),
    Leader(Leader),
    MLeader(Box<MLeader>),
    Hatch(Box<Hatch>),
    Solid(Solid),
    Trace(Solid),
    Shape(Shape),
    Face3d(Face3d),
    Mesh(Mesh),
    /// A 3D solid (BOX, EXTRUDE, REVOLVE…): our own exact definition, tessellated for display.
    Solid3d(Box<crate::Solid3d>),
    /// A NURBS surface (PLANESURF, SURFBLEND, SURFPATCH…): our own exact definition, its trims
    /// and whether its control vertices are shown.
    Surface(Box<crate::Surface3d>),
    /// A section plane (SECTIONPLANE).
    SectionPlane(crate::SectionPlane),
    Region(Region),
    Viewport(Box<Viewport>),
    Image(Box<Image>),
    Underlay(Box<Underlay>),
    /// A point cloud: a scan file placed in the drawing (POINTCLOUDATTACH).
    PointCloud(Box<crate::pointcloud::PointCloud>),
    Wipeout(Wipeout),
    Table(Box<Table>),
    Tolerance(crate::Tolerance),
    /// A light of rendered views (LIGHT).
    Light(crate::lighting::Light),
    Unknown(Unknown),
}

/// A primitive the entity decomposes into, for snapping, selection, trimming and rendering.
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Seg(Segment),
    Circle(GCircle),
    Ellipse(GEllipse),
    Spline(GSpline),
    Point(Vec2),
    /// An infinite line (`ray == false`) or a ray from `base` along `dir`.
    Infinite {
        base: Vec2,
        dir: Vec2,
        ray: bool,
    },
    /// A filled polygon (solids, wide polylines, hatch fill) — the outline is also selectable.
    Fill(Vec<Vec2>),
}

impl EntityKind {
    /// AutoCAD's object type name as shown in the Properties palette.
    pub fn type_name(&self) -> &'static str {
        match self {
            EntityKind::Line(_) => "Line",
            EntityKind::Point(_) => "Point",
            EntityKind::Circle(_) => "Circle",
            EntityKind::Arc(_) => "Arc",
            EntityKind::Ellipse(_) => "Ellipse",
            EntityKind::LwPolyline(_) => "Polyline",
            EntityKind::Polyline3d(_) => "3D Polyline",
            EntityKind::Spline(_) => "Spline",
            EntityKind::Helix(_) => "Helix",
            EntityKind::Ray(_) => "Ray",
            EntityKind::XLine(_) => "Xline",
            EntityKind::Text(_) => "Text",
            EntityKind::MText(_) => "MText",
            EntityKind::AttDef(_) => "Attribute Definition",
            EntityKind::Insert(_) => "Block Reference",
            EntityKind::Dimension(_) => "Dimension",
            EntityKind::MLine(_) => "MLine",
            EntityKind::Leader(_) => "Leader",
            EntityKind::MLeader(_) => "Multileader",
            EntityKind::Hatch(_) => "Hatch",
            EntityKind::Solid(_) => "2D Solid",
            EntityKind::Trace(_) => "Trace",
            EntityKind::Shape(_) => "Shape",
            EntityKind::Face3d(_) => "3D Face",
            EntityKind::Mesh(m) => match m.kind {
                MeshKind::Subd => "Mesh",
                MeshKind::Polyface => "Polyface Mesh",
                MeshKind::Polygon { .. } => "Polygon Mesh",
            },
            EntityKind::Solid3d(_) => "3D Solid",
            EntityKind::Surface(_) => "NURBS Surface",
            EntityKind::SectionPlane(_) => "Section Plane",
            EntityKind::Region(_) => "Region",
            EntityKind::Viewport(_) => "Viewport",
            EntityKind::Image(_) => "Raster Image",
            EntityKind::Underlay(u) if u.is_dwf() => "DWF Underlay",
            EntityKind::Underlay(_) => "PDF Underlay",
            EntityKind::PointCloud(_) => "Point Cloud",
            EntityKind::Wipeout(_) => "Wipeout",
            EntityKind::Table(_) => "Table",
            EntityKind::Tolerance(_) => "Tolerance",
            EntityKind::Light(_) => "Light",
            EntityKind::Unknown(_) => "Proxy",
        }
    }
    /// DXF entity type name.
    pub fn dxf_name(&self) -> &str {
        match self {
            EntityKind::Line(_) => "LINE",
            EntityKind::Point(_) => "POINT",
            EntityKind::Circle(_) => "CIRCLE",
            EntityKind::Arc(_) => "ARC",
            EntityKind::Ellipse(_) => "ELLIPSE",
            EntityKind::LwPolyline(_) => "LWPOLYLINE",
            EntityKind::Polyline3d(_) => "POLYLINE",
            EntityKind::Spline(_) => "SPLINE",
            EntityKind::Helix(_) => "HELIX",
            EntityKind::Ray(_) => "RAY",
            EntityKind::XLine(_) => "XLINE",
            EntityKind::Text(_) => "TEXT",
            EntityKind::MText(_) => "MTEXT",
            EntityKind::AttDef(_) => "ATTDEF",
            EntityKind::Insert(_) => "INSERT",
            EntityKind::Dimension(_) => "DIMENSION",
            EntityKind::MLine(_) => "MLINE",
            EntityKind::Leader(_) => "LEADER",
            EntityKind::MLeader(_) => "MULTILEADER",
            EntityKind::Hatch(_) => "HATCH",
            EntityKind::Solid(_) => "SOLID",
            EntityKind::Trace(_) => "TRACE",
            EntityKind::Shape(_) => "SHAPE",
            EntityKind::Face3d(_) => "3DFACE",
            EntityKind::Mesh(m) => match m.kind {
                MeshKind::Subd => "MESH",
                _ => "POLYLINE",
            },
            // Saved as a mesh other programs can show (see `io::dxf_solid`).
            EntityKind::Solid3d(_) => "MESH",
            // Saved as a mesh with its definition in xdata (see `io::dxf_solid`).
            EntityKind::Surface(_) => "MESH",
            // Saved as a line other programs show (see `io::dxf_solid`).
            EntityKind::SectionPlane(_) => "LINE",
            EntityKind::Region(_) => "REGION",
            EntityKind::Viewport(_) => "VIEWPORT",
            EntityKind::Image(_) => "IMAGE",
            EntityKind::Underlay(u) if u.is_dgn() => "DGNUNDERLAY",
            EntityKind::Underlay(u) if u.is_dwf() => "DWFUNDERLAY",
            EntityKind::Underlay(_) => "PDFUNDERLAY",
            EntityKind::PointCloud(_) => "POINTCLOUDEX",
            EntityKind::Wipeout(_) => "WIPEOUT",
            EntityKind::Table(_) => "ACAD_TABLE",
            EntityKind::Tolerance(_) => "TOLERANCE",
            EntityKind::Light(_) => "LIGHT",
            EntityKind::Unknown(u) => u.dxf_type.as_str(),
        }
    }

    /// The height a planar object lies at: its geometry is in a plane parallel to XY, at the Z
    /// of its defining point (a polyline's or hatch's elevation). 0 for objects without one and
    /// for a value that isn't a finite number. 3D objects ([`EntityKind::points3d`]) have a
    /// height per point instead.
    pub fn elevation(&self) -> f64 {
        let z = match self {
            EntityKind::Line(l) => l.a.z,
            EntityKind::Point(p) => p.p.z,
            EntityKind::Circle(c) => c.center.z,
            EntityKind::Arc(a) => a.center.z,
            EntityKind::Ellipse(e) => e.center.z,
            EntityKind::LwPolyline(p) => p.elevation,
            EntityKind::Text(t) => t.insert.z,
            EntityKind::MText(t) => t.insert.z,
            EntityKind::AttDef(a) => a.text.insert.z,
            EntityKind::Insert(i) => i.insert.z,
            EntityKind::Dimension(d) => d.defpt.z,
            EntityKind::Hatch(h) => h.elevation,
            EntityKind::Solid(s) | EntityKind::Trace(s) => s.corners[0].z,
            EntityKind::Shape(s) => s.insert.z,
            EntityKind::Image(i) => i.insert.z,
            EntityKind::Underlay(u) => u.insert.z,
            EntityKind::PointCloud(pc) => pc.insert.z,
            _ => 0.0,
        };
        if z.is_finite() { z } else { 0.0 }
    }

    /// The points of an object whose points lie at different heights, in order, and whether
    /// they close: a sloped line, a 3D polyline, a 3D face. 3D views draw these by projecting
    /// each point. `None` for planar objects (see [`EntityKind::elevation`]).
    pub fn points3d(&self) -> Option<(Vec<Vec3>, bool)> {
        match self {
            EntityKind::Line(l) if l.a.z != l.b.z => Some((vec![l.a, l.b], false)),
            EntityKind::Polyline3d(p) => Some((p.points.clone(), p.closed)),
            EntityKind::Face3d(f) => {
                let [a, b, c, d] = f.corners;
                // A triangle repeats its third corner.
                Some((if c == d { vec![a, b, c] } else { vec![a, b, c, d] }, true))
            }
            EntityKind::SectionPlane(sp) if sp.normal.z.abs() < 0.999 => Some((sp.corners().to_vec(), true)),
            _ => None,
        }
    }

    /// Geometric primitives in WCS (2D projection). Text/blocks/dimensions return their
    /// insertion points only; their full geometry comes from the renderer's expansion.
    pub fn prims(&self) -> Vec<Prim> {
        match self {
            EntityKind::Line(l) => vec![Prim::Seg(Segment::Line(GLine::new(l.a.xy(), l.b.xy())))],
            EntityKind::Point(p) => vec![Prim::Point(p.p.xy())],
            EntityKind::Circle(c) => vec![Prim::Circle(GCircle::new(c.center.xy(), c.radius))],
            EntityKind::Arc(a) => vec![Prim::Seg(Segment::Arc { arc: GArc::new(a.center.xy(), a.radius, a.start, a.end), ccw: true })],
            EntityKind::Ellipse(e) => {
                vec![Prim::Ellipse(GEllipse { center: e.center.xy(), major: e.major.xy(), ratio: e.ratio, start: e.start, end: e.end })]
            }
            EntityKind::LwPolyline(p) => {
                let pl = Polyline { vertices: p.vertices.clone(), closed: p.closed };
                pl.segments().into_iter().map(Prim::Seg).collect()
            }
            EntityKind::Polyline3d(p) => {
                let mut v: Vec<Prim> =
                    p.points.windows(2).filter_map(|w| Some(Prim::Seg(Segment::Line(GLine::new(w.first()?.xy(), w.get(1)?.xy()))))).collect();
                if p.closed
                    && let (Some(a), Some(b)) = (p.points.last(), p.points.first())
                {
                    v.push(Prim::Seg(Segment::Line(GLine::new(a.xy(), b.xy()))));
                }
                v
            }
            EntityKind::Spline(s) => vec![Prim::Spline(s.as_ref().clone())],
            EntityKind::Helix(h) => vec![Prim::Spline(h.spline())],
            EntityKind::Ray(r) => vec![Prim::Infinite { base: r.base.xy(), dir: r.dir.xy().normalized(), ray: true }],
            EntityKind::XLine(r) => vec![Prim::Infinite { base: r.base.xy(), dir: r.dir.xy().normalized(), ray: false }],
            EntityKind::Solid(s) | EntityKind::Trace(s) => {
                let c = &s.corners;
                vec![Prim::Fill(vec![c[0].xy(), c[1].xy(), c[3].xy(), c[2].xy()])]
            }
            EntityKind::Face3d(f) => {
                let c = &f.corners;
                let pts = [c[0].xy(), c[1].xy(), c[2].xy(), c[3].xy(), c[0].xy()];
                pts.windows(2).filter_map(|w| Some(Prim::Seg(Segment::Line(GLine::new(*w.first()?, *w.get(1)?))))).collect()
            }
            // Its visible edges, seen from above.
            EntityKind::Mesh(m) => m
                .edges()
                .into_iter()
                .filter_map(|(a, b)| {
                    let (p, q) = (m.vertices.get(a as usize)?.xy(), m.vertices.get(b as usize)?.xy());
                    Some(Prim::Seg(Segment::Line(GLine::new(p, q))))
                })
                .collect(),
            // Its outline as seen from above, and an arrow the way it looks.
            EntityKind::SectionPlane(sp) => {
                let c = sp.corners();
                let mut segs: Vec<(Vec2, Vec2)> = (0..4).map(|i| (c[i].xy(), c[(i + 1) % 4].xy())).collect();
                let (h, _) = sp.axes();
                let size = sp.width.max(sp.height).max(1e-9) * 0.08;
                let o = sp.origin.xy();
                let n = sp.normal.xy().normalized();
                if n.len() > 0.5 {
                    let tip = o + n * (size * 2.0);
                    let side = h.xy().normalized() * size;
                    segs.extend([(o, tip), (tip, tip - n * size + side), (tip, tip - n * size - side)]);
                }
                segs.into_iter().filter(|(a, b)| !a.near(*b, 1e-12)).map(|(a, b)| Prim::Seg(Segment::Line(GLine::new(a, b)))).collect()
            }
            // Its display curves, seen from above.
            EntityKind::Surface(sf) => sf
                .wires(crate::SOLID_PRIM_TOL)
                .iter()
                .flat_map(|w| {
                    w.windows(2).filter_map(|p| Some(Prim::Seg(Segment::Line(GLine::new(p.first()?.xy(), p.get(1)?.xy()))))).collect::<Vec<_>>()
                })
                .collect(),
            EntityKind::Solid3d(so) => so
                .wires(crate::SOLID_PRIM_TOL)
                .iter()
                .flat_map(|w| {
                    w.windows(2).filter_map(|p| Some(Prim::Seg(Segment::Line(GLine::new(p.first()?.xy(), p.get(1)?.xy()))))).collect::<Vec<_>>()
                })
                .collect(),
            EntityKind::Region(r) => r.segments().into_iter().map(Prim::Seg).collect(),
            EntityKind::Hatch(h) => {
                h.loops.iter().flat_map(|l| Polyline { vertices: l.vertices.clone(), closed: true }.segments()).map(Prim::Seg).collect()
            }
            EntityKind::Wipeout(w) => {
                w.closed_boundary().windows(2).filter_map(|w| Some(Prim::Seg(Segment::Line(GLine::new(*w.first()?, *w.get(1)?))))).collect()
            }
            EntityKind::Viewport(v) => {
                let c = v.center.xy();
                let h = Vec2::new(v.width / 2.0, v.height / 2.0);
                let b = Bounds2::new(c - h, c + h).corners();
                (0..4).map(|i| Prim::Seg(Segment::Line(GLine::new(b[i], b[(i + 1) % 4])))).collect()
            }
            EntityKind::Leader(l) => {
                l.vertices.windows(2).filter_map(|w| Some(Prim::Seg(Segment::Line(GLine::new(w.first()?.xy(), w.get(1)?.xy()))))).collect()
            }
            EntityKind::Text(t) => vec![Prim::Point(t.insert.xy())],
            EntityKind::MText(t) => vec![Prim::Point(t.insert.xy())],
            EntityKind::AttDef(a) => vec![Prim::Point(a.text.insert.xy())],
            EntityKind::Insert(i) => vec![Prim::Point(i.insert.xy())],
            EntityKind::Dimension(d) => vec![Prim::Point(d.defpt.xy())],
            EntityKind::MLine(m) => m.segments().into_iter().map(Prim::Seg).collect(),
            EntityKind::MLeader(m) => m
                .leaders
                .iter()
                .chain(m.roots.iter().flat_map(|r| r.leaders.iter()))
                .flat_map(|l| l.windows(2).filter_map(|w| Some(Prim::Seg(Segment::Line(GLine::new(w.first()?.xy(), w.get(1)?.xy()))))))
                .chain(
                    m.roots
                        .iter()
                        .flat_map(|r| r.leaders.iter().filter_map(|l| Some(Prim::Seg(Segment::Line(GLine::new(l.last()?.xy(), r.landing.xy())))))),
                )
                .chain(m.block.iter().map(|b| Prim::Point(b.insert.xy())))
                .collect(),
            EntityKind::Image(i) => vec![Prim::Point(i.insert.xy())],
            // The page's frame: picked, snapped to and measured like a rectangle.
            EntityKind::Underlay(u) => {
                let c = u.corners();
                (0..4).filter_map(|k| Some(Prim::Seg(Segment::Line(GLine::new(*c.get(k)?, *c.get((k + 1) % 4)?))))).collect()
            }
            EntityKind::Table(t) => vec![Prim::Point(t.insert.xy())],
            // Its box: picked like a rectangle (the points snap on their own).
            EntityKind::PointCloud(pc) => {
                let b = pc.extents();
                let c = b.corners();
                (0..4).filter_map(|k| Some(Prim::Seg(Segment::Line(GLine::new(*c.get(k)?, *c.get((k + 1) % 4)?))))).collect()
            }
            EntityKind::Tolerance(t) => vec![Prim::Point(t.insert.xy())],
            EntityKind::Shape(sh) => vec![Prim::Point(sh.insert.xy())],
            // A light shows as its glyph: a point, and a spot's aim; an area light its outline too.
            EntityKind::Light(l) => match l.kind {
                crate::lighting::LightKind::Point => vec![Prim::Point(l.position.xy())],
                crate::lighting::LightKind::Area => {
                    let c = l.area_corners().map(|p| p.xy());
                    let mut out = vec![Prim::Point(l.position.xy()), Prim::Seg(Segment::Line(GLine::new(l.position.xy(), l.target.xy())))];
                    out.extend((0..4).filter_map(|k| Some(Prim::Seg(Segment::Line(GLine::new(*c.get(k)?, *c.get((k + 1) % 4)?))))));
                    out
                }
                _ => vec![Prim::Point(l.position.xy()), Prim::Seg(Segment::Line(GLine::new(l.position.xy(), l.target.xy())))],
            },
            EntityKind::Unknown(_) => Vec::new(),
        }
    }

    /// Apply a 2D affine transform (move/rotate/uniform scale/mirror). Non-uniform scale turns
    /// circles into ellipses only where the kind supports it; otherwise radii use the mean scale.
    pub fn transform(&mut self, m: &Mat3) {
        let t3 = |p: &mut Vec3| {
            let q = m.apply(p.xy());
            p.x = q.x;
            p.y = q.y;
        };
        let s = m.scale_factor();
        let rot = m.rotation();
        let mirror = m.is_mirroring();
        match self {
            EntityKind::Line(l) => {
                t3(&mut l.a);
                t3(&mut l.b);
            }
            EntityKind::Point(p) => t3(&mut p.p),
            EntityKind::Circle(c) => {
                t3(&mut c.center);
                c.radius *= s;
            }
            EntityKind::Arc(a) => {
                let sp = m.apply(Vec2::polar(a.center.xy(), a.radius, a.start));
                let ep = m.apply(Vec2::polar(a.center.xy(), a.radius, a.end));
                t3(&mut a.center);
                a.radius *= s;
                let c = a.center.xy();
                if mirror {
                    a.start = c.angle_to(ep);
                    a.end = c.angle_to(sp);
                } else {
                    a.start = c.angle_to(sp);
                    a.end = c.angle_to(ep);
                }
            }
            EntityKind::Ellipse(e) => {
                let sp = m.apply(e.center.xy() + e.major.xy() * e.start.cos() + e.major.xy().perp() * (e.ratio * e.start.sin()));
                let ep = m.apply(e.center.xy() + e.major.xy() * e.end.cos() + e.major.xy().perp() * (e.ratio * e.end.sin()));
                t3(&mut e.center);
                let mj = m.apply_vec(e.major.xy());
                e.major = mj.to3(0.0);
                let full = (cadaddy_geom::ccw_sweep(e.start, e.end) - cadaddy_geom::TAU).abs() < 1e-9;
                if !full {
                    let ge = GEllipse { center: e.center.xy(), major: mj, ratio: e.ratio, start: 0.0, end: cadaddy_geom::TAU };
                    let (ps, pe) = (ge.param_of(sp), ge.param_of(ep));
                    if mirror {
                        e.start = pe;
                        e.end = ps;
                    } else {
                        e.start = ps;
                        e.end = pe;
                    }
                }
            }
            EntityKind::LwPolyline(p) => {
                for v in &mut p.vertices {
                    v.p = m.apply(v.p);
                    v.start_width *= s;
                    v.end_width *= s;
                    if mirror {
                        v.bulge = -v.bulge;
                    }
                }
                p.const_width *= s;
            }
            EntityKind::Polyline3d(p) => p.points.iter_mut().for_each(t3),
            EntityKind::Spline(sp) => sp.transform(m),
            EntityKind::Helix(h) => {
                let sp = m.apply(h.start_point().xy());
                t3(&mut h.center);
                h.base_radius *= s;
                h.top_radius *= s;
                h.height *= s;
                h.start_angle = h.center.xy().angle_to(sp);
                // Mirrored, the twist turns the other way.
                h.ccw ^= mirror;
            }
            EntityKind::Ray(r) | EntityKind::XLine(r) => {
                t3(&mut r.base);
                r.dir = m.apply_vec(r.dir.xy()).normalized().to3(0.0);
            }
            EntityKind::Text(t) => transform_text(t, m, s, rot, mirror),
            EntityKind::AttDef(a) => {
                transform_text(&mut a.text, m, s, rot, mirror);
                a.transform_multiline(m);
            }
            EntityKind::MText(t) => {
                t3(&mut t.insert);
                t.height *= s;
                t.width *= s;
                if let Some(c) = &mut t.columns {
                    c.scale(s);
                }
                t.rotation = cadaddy_geom::norm_angle(t.rotation + rot);
            }
            EntityKind::Insert(i) => {
                t3(&mut i.insert);
                i.scale.x *= s;
                i.scale.y *= s;
                i.scale.z *= s;
                i.rotation = cadaddy_geom::norm_angle(i.rotation + rot);
                if mirror {
                    i.scale.y = -i.scale.y;
                    // A MINSERT grid's rows run the other way (Y is the mirrored axis here).
                    i.row_spacing = -i.row_spacing;
                    i.rotation = cadaddy_geom::norm_angle(rot - (i.rotation - rot));
                }
                // Attributes are text: mirrored, they keep reading left to right (MIRRTEXT 0),
                // not turned upside down.
                for a in &mut i.attribs {
                    transform_text(&mut a.text, m, s, rot, mirror);
                    a.transform_multiline(m);
                }
                i.col_spacing *= s;
                i.row_spacing *= s;
            }
            EntityKind::Dimension(d) => {
                for p in d.used_points_mut() {
                    t3(p);
                }
                if let DimKind::Linear { rotation } = &mut d.kind {
                    *rotation = cadaddy_geom::norm_angle(*rotation + rot);
                }
                d.marks.transform(&t3, rot, s, mirror);
                d.block = None;
            }
            EntityKind::MLine(ml) => {
                ml.vertices.iter_mut().for_each(|v| t3(&mut v.p));
                ml.vertices.iter_mut().flat_map(|v| v.cuts.iter_mut()).for_each(|c| (c.start, c.end) = (c.start * s, c.end * s));
                // Mirrored, the elements change sides.
                ml.scale *= if mirror { -s } else { s };
            }
            EntityKind::Leader(l) => l.vertices.iter_mut().for_each(t3),
            EntityKind::MLeader(ml) => {
                for l in &mut ml.leaders {
                    l.iter_mut().for_each(t3);
                }
                t3(&mut ml.landing);
                for r in &mut ml.roots {
                    // The dogleg keeps pointing at the content (sideways after a mirror).
                    let end = m.apply(r.landing.xy() + Vec2::new(r.dir.signum(), 0.0));
                    t3(&mut r.landing);
                    r.dogleg *= s;
                    r.dir = if end.x >= r.landing.x { 1.0 } else { -1.0 };
                    for l in &mut r.leaders {
                        l.iter_mut().for_each(t3);
                    }
                }
                if let Some(t) = &mut ml.text {
                    t3(&mut t.insert);
                    t.height *= s;
                    t.width *= s;
                    if let Some(c) = &mut t.columns {
                        c.scale(s);
                    }
                }
                if let Some(b) = &mut ml.block {
                    // Transformed exactly like a block reference.
                    let mut k = EntityKind::Insert(b.clone());
                    k.transform(m);
                    if let EntityKind::Insert(nb) = k {
                        *b = nb;
                    }
                }
            }
            EntityKind::Hatch(h) => {
                for l in &mut h.loops {
                    l.transform(m, mirror);
                }
                h.scale *= s;
                h.angle = cadaddy_geom::norm_angle(h.angle + rot);
                h.origin = m.apply(h.origin);
            }
            EntityKind::Solid(so) | EntityKind::Trace(so) => so.corners.iter_mut().for_each(t3),
            EntityKind::Face3d(f) => f.corners.iter_mut().for_each(t3),
            EntityKind::Mesh(me) => me.vertices.iter_mut().for_each(t3),
            EntityKind::SectionPlane(sp) => {
                let mut m4 = Mat4::from_mat3(m);
                m4.m[2][2] = s;
                sp.transform(&m4);
            }
            EntityKind::Solid3d(so) => {
                // Heights scale with the plan so the solid keeps its proportions.
                let mut m4 = Mat4::from_mat3(m);
                m4.m[2][2] = s;
                so.transform(&m4);
            }
            EntityKind::Surface(sf) => {
                let mut m4 = Mat4::from_mat3(m);
                m4.m[2][2] = s;
                **sf = sf.transformed(&m4);
            }
            EntityKind::Region(r) => {
                for l in &mut r.loops {
                    l.transform(m, mirror);
                }
            }
            EntityKind::Viewport(v) => {
                t3(&mut v.center);
                v.width *= s;
                v.height *= s;
            }
            EntityKind::Image(i) => {
                t3(&mut i.insert);
                i.u = m.apply_vec(i.u.xy()).to3(0.0);
                i.v = m.apply_vec(i.v.xy()).to3(0.0);
            }
            EntityKind::Underlay(u) => {
                t3(&mut u.insert);
                u.u = m.apply_vec(u.u.xy()).to3(0.0);
                u.v = m.apply_vec(u.v.xy()).to3(0.0);
            }
            EntityKind::PointCloud(pc) => {
                t3(&mut pc.insert);
                pc.rotation += rot;
                pc.scale *= s;
            }
            EntityKind::Wipeout(w) => w.boundary.iter_mut().for_each(|p| *p = m.apply(*p)),
            EntityKind::Table(t) => {
                if let Some(b) = &mut t.breaks {
                    b.height *= s;
                    b.spacing *= s;
                    b.heights.iter_mut().for_each(|h| *h *= s);
                    b.offsets.iter_mut().for_each(|o| *o = m.apply_vec(*o));
                }
                t3(&mut t.insert);
                t.col_widths.iter_mut().for_each(|w| *w *= s);
                t.row_heights.iter_mut().for_each(|h| *h *= s);
                t.text_height *= s;
            }
            EntityKind::Tolerance(t) => {
                t3(&mut t.insert);
                // Like text with MIRRTEXT = 0: a mirrored frame keeps reading left to right.
                let a = if mirror { t.rotation() } else { t.rotation() + rot };
                t.dir = Vec2::from_angle(cadaddy_geom::norm_angle(a)).to3(0.0);
            }
            EntityKind::Light(l) => {
                let u = l.area_axes().0;
                let along = m.apply_vec(u.xy());
                t3(&mut l.position);
                t3(&mut l.target);
                l.width *= s;
                l.length *= s;
                l.set_width_axis(along.to3(u.z));
            }
            EntityKind::Shape(sh) => {
                t3(&mut sh.insert);
                sh.size *= s;
                let u = m.apply_vec(Vec2::from_angle(sh.rotation)).angle();
                // Mirrored: the shape turns over — a negative width, turned half round, keeps
                // its X axis where the transform puts it and flips its Y axis.
                if mirror {
                    sh.width_factor = -sh.width_factor;
                    sh.rotation = cadaddy_geom::norm_angle(u + std::f64::consts::PI);
                } else {
                    sh.rotation = cadaddy_geom::norm_angle(u);
                }
            }
            EntityKind::Unknown(_) => {}
        }
    }

    /// Scale every height of the object by `f` about the height `base_z`: the Z of its points,
    /// its elevation. With [`EntityKind::transform`] scaling about the base point's XY this is a
    /// uniform 3D scale about the base point, as AutoCAD 2024's SCALE makes it. Sizes `transform`
    /// already scales (text and helix heights, an insert's Z scale) are left alone; splines,
    /// regions and wipeouts lie in the XY plane.
    pub fn scale_heights(&mut self, base_z: f64, f: f64) {
        let scale = |h: &mut f64| *h = base_z + (*h - base_z) * f;
        let z = |p: &mut Vec3| scale(&mut p.z);
        let text_z = |t: &mut Text| {
            z(&mut t.insert);
            if let Some(a) = &mut t.align_pt {
                z(a);
            }
        };
        let attribs_z = |attribs: &mut Vec<Attrib>| {
            for a in attribs {
                text_z(&mut a.text);
                if let Some(ml) = &mut a.multiline {
                    z(&mut ml.mtext.insert);
                }
            }
        };
        match self {
            EntityKind::Line(l) => {
                z(&mut l.a);
                z(&mut l.b);
            }
            EntityKind::Point(p) => z(&mut p.p),
            EntityKind::Circle(c) => z(&mut c.center),
            EntityKind::Arc(a) => z(&mut a.center),
            EntityKind::Ellipse(e) => z(&mut e.center),
            EntityKind::LwPolyline(p) => scale(&mut p.elevation),
            EntityKind::Polyline3d(p) => p.points.iter_mut().for_each(z),
            EntityKind::Helix(h) => z(&mut h.center),
            EntityKind::Ray(r) | EntityKind::XLine(r) => z(&mut r.base),
            EntityKind::Text(t) => text_z(t),
            EntityKind::AttDef(a) => {
                text_z(&mut a.text);
                if let Some(ml) = &mut a.multiline {
                    z(&mut ml.mtext.insert);
                }
            }
            EntityKind::MText(t) => z(&mut t.insert),
            EntityKind::Insert(i) => {
                z(&mut i.insert);
                attribs_z(&mut i.attribs);
            }
            EntityKind::Dimension(d) => {
                for p in [&mut d.defpt, &mut d.text_mid, &mut d.p13, &mut d.p14, &mut d.p15, &mut d.p16] {
                    z(p);
                }
                if let Some(j) = &mut d.marks.jog_line {
                    z(j);
                }
                if let Some(j) = &mut d.marks.jogged {
                    z(&mut j.center);
                    z(&mut j.jog);
                }
                d.marks.breaks.iter_mut().for_each(|b| z(&mut b.at));
                d.block = None;
            }
            EntityKind::MLine(ml) => ml.vertices.iter_mut().for_each(|v| z(&mut v.p)),
            EntityKind::Leader(l) => l.vertices.iter_mut().for_each(z),
            EntityKind::MLeader(ml) => {
                ml.leaders.iter_mut().flatten().for_each(z);
                z(&mut ml.landing);
                if let Some(t) = &mut ml.text {
                    z(&mut t.insert);
                }
                if let Some(b) = &mut ml.block {
                    z(&mut b.insert);
                    attribs_z(&mut b.attribs);
                }
            }
            EntityKind::Hatch(h) => scale(&mut h.elevation),
            EntityKind::Solid(so) | EntityKind::Trace(so) => so.corners.iter_mut().for_each(z),
            EntityKind::Face3d(fc) => fc.corners.iter_mut().for_each(z),
            EntityKind::Viewport(v) => z(&mut v.center),
            EntityKind::Image(i) => z(&mut i.insert),
            EntityKind::Table(t) => z(&mut t.insert),
            EntityKind::Tolerance(t) => z(&mut t.insert),
            EntityKind::Shape(sh) => z(&mut sh.insert),
            // Left as they are (as upstream leaves splines): 3D bodies, underlays, clouds and lights
            // keep their heights here.
            EntityKind::Spline(_)
            | EntityKind::Region(_)
            | EntityKind::Wipeout(_)
            | EntityKind::Unknown(_)
            | EntityKind::Mesh(_)
            | EntityKind::Solid3d(_)
            | EntityKind::Surface(_)
            | EntityKind::SectionPlane(_)
            | EntityKind::Underlay(_)
            | EntityKind::PointCloud(_)
            | EntityKind::Light(_) => {}
        }
    }

    /// Grip points (editable defining points), in display order.
    pub fn grips(&self) -> Vec<Vec2> {
        // A broken table has a grip for each part.
        if let EntityKind::Table(t) = self {
            return t.grip_points();
        }
        match self {
            EntityKind::Line(l) => vec![l.a.xy(), l.a.xy().mid(l.b.xy()), l.b.xy()],
            EntityKind::Point(p) => vec![p.p.xy()],
            EntityKind::Circle(c) => {
                let o = c.center.xy();
                vec![o, o + Vec2::X * c.radius, o + Vec2::Y * c.radius, o - Vec2::X * c.radius, o - Vec2::Y * c.radius]
            }
            EntityKind::Arc(a) => {
                let g = GArc::new(a.center.xy(), a.radius, a.start, a.end);
                vec![g.start_point(), g.mid_point(), g.end_point(), a.center.xy()]
            }
            EntityKind::Ellipse(e) => {
                let c = e.center.xy();
                let mj = e.major.xy();
                let mn = mj.perp() * e.ratio;
                vec![c, c + mj, c + mn, c - mj, c - mn]
            }
            EntityKind::LwPolyline(p) => {
                let mut g: Vec<Vec2> = Vec::new();
                let pl = Polyline { vertices: p.vertices.clone(), closed: p.closed };
                // Compute the segments once, not once per vertex: rebuilding the whole segment
                // vector inside the loop is quadratic in the vertex count (CWE-407).
                let segs = pl.segments();
                for (i, v) in p.vertices.iter().enumerate() {
                    g.push(v.p);
                    if let Some(s) = segs.get(i) {
                        g.push(s.mid());
                    }
                }
                g
            }
            EntityKind::Polyline3d(p) => p.points.iter().map(|q| q.xy()).collect(),
            EntityKind::Spline(s) => {
                if s.fit.is_empty() {
                    s.control.clone()
                } else {
                    s.fit.clone()
                }
            }
            EntityKind::Helix(h) => vec![h.center.xy(), h.start_point().xy(), h.end_point().xy()],
            EntityKind::Ray(r) | EntityKind::XLine(r) => vec![r.base.xy(), r.base.xy() + r.dir.xy()],
            EntityKind::Text(t) => vec![t.justify_point()],
            EntityKind::MText(t) => vec![t.insert.xy()],
            EntityKind::AttDef(a) => vec![a.text.justify_point()],
            EntityKind::Insert(i) => std::iter::once(i.insert.xy()).chain(i.attribs.iter().map(|a| a.text.justify_point())).collect(),
            EntityKind::Dimension(d) => vec![d.p13.xy(), d.p14.xy(), d.line_grip(), d.text_grip()],
            EntityKind::MLine(m) => m.points(),
            EntityKind::Leader(l) => l.vertices.iter().map(|v| v.xy()).collect(),
            EntityKind::MLeader(m) => m.leaders.iter().flat_map(|l| l.iter().map(|v| v.xy())).chain(std::iter::once(m.landing.xy())).collect(),
            EntityKind::Hatch(h) => {
                let b = Bounds2::from_points(h.loops.iter().flat_map(|l| l.vertices.iter().map(|v| v.p)));
                vec![b.center()]
            }
            EntityKind::Solid(s) | EntityKind::Trace(s) => s.corners.iter().map(|c| c.xy()).collect(),
            EntityKind::Face3d(f) => f.corners.iter().map(|c| c.xy()).collect(),
            // Its vertices (a large mesh: the first thousand).
            EntityKind::Mesh(m) => m.vertices.iter().take(1000).map(|c| c.xy()).collect(),
            EntityKind::SectionPlane(sp) => {
                let c = sp.corners();
                vec![sp.origin.xy(), ((c[0] + c[3]) * 0.5).xy(), ((c[1] + c[2]) * 0.5).xy()]
            }
            // Its base point and dimension grips.
            EntityKind::Solid3d(so) => so.grip_points().into_iter().map(|c| c.xy()).collect(),
            EntityKind::Surface(sf) => sf.cv_points().into_iter().map(|c| c.xy()).collect(),
            EntityKind::Region(r) => vec![r.bounds().center()],
            EntityKind::Viewport(v) => {
                let c = v.center.xy();
                let h = Vec2::new(v.width / 2.0, v.height / 2.0);
                Bounds2::new(c - h, c + h).corners().to_vec()
            }
            EntityKind::Image(i) => vec![i.insert.xy()],
            EntityKind::Underlay(u) => u.corners().to_vec(),
            EntityKind::PointCloud(pc) => vec![pc.insert.xy()],
            EntityKind::Wipeout(w) => w.vertices().to_vec(),
            EntityKind::Table(t) => vec![t.insert.xy()],
            EntityKind::Tolerance(t) => vec![t.insert.xy()],
            EntityKind::Shape(sh) => vec![sh.insert.xy()],
            EntityKind::Light(l) => vec![l.position.xy(), l.target.xy()],
            EntityKind::Unknown(_) => Vec::new(),
        }
    }
}

fn transform_text(t: &mut Text, m: &Mat3, s: f64, rot: f64, mirror: bool) {
    let q = m.apply(t.insert.xy());
    t.insert.x = q.x;
    t.insert.y = q.y;
    if let Some(a) = &mut t.align_pt {
        let q = m.apply(a.xy());
        a.x = q.x;
        a.y = q.y;
    }
    t.height *= s;
    // MIRRTEXT = 0 (the default): mirrored text keeps reading left to right.
    t.rotation = cadaddy_geom::norm_angle(t.rotation + if mirror { 0.0 } else { rot });
}

#[cfg(test)]
mod grip_tests {
    use super::*;
    use cadaddy_geom::PolyVertex;

    #[test]
    fn handle_parse_hex_accepts_only_hex_digits() {
        assert_eq!(Handle::parse_hex("1a"), Some(Handle(0x1A)));
        assert_eq!(Handle::parse_hex(" 1A "), Some(Handle(0x1A)));
        for bad in ["+1A", "-1A", "", "+", "1 A"] {
            assert_eq!(Handle::parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn polyline_grips_are_vertices_and_midpoints() {
        // Grips are each vertex plus the midpoint of each segment; the segment vector is computed
        // once rather than rebuilt per vertex (CWE-407, row 35).
        let verts: Vec<PolyVertex> = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)].iter().map(|&(x, y)| PolyVertex::new(Vec2::new(x, y))).collect();
        let e = EntityKind::LwPolyline(LwPolyline { vertices: verts, closed: false, const_width: 0.0, elevation: 0.0, plinegen: false });
        let g = e.grips();
        // 3 vertices + 2 segment midpoints.
        assert_eq!(g.len(), 5, "{g:?}");
        assert!(g.contains(&Vec2::new(0.0, 0.0)) && g.contains(&Vec2::new(5.0, 0.0)));
    }

    /// A fan of triangles over a flat outline keeps only the outline; a crease and a fold stay.
    #[test]
    fn flat_seams_are_hidden_creases_and_folds_kept() {
        let face = |v: Vec<u32>| MeshFace { v, hidden: 0 };
        // A flat pentagon fanned from corner 0, far from the origin and sloped: 5 outline edges,
        // 2 seams.
        let o = Vec3::new(1.0e5, -2.0e5, 300.0);
        let ring = [(0.0, 0.0), (40.0, 0.0), (45.0, 20.0), (20.0, 35.0), (-5.0, 20.0)];
        let vertices: Vec<Vec3> = ring.iter().map(|(x, y)| o + Vec3::new(*x, *y, x * 0.02 + y * 0.3)).collect();
        let mut m = Mesh { vertices, faces: vec![face(vec![0, 1, 2]), face(vec![0, 2, 3]), face(vec![0, 3, 4])], kind: MeshKind::Polyface };
        assert_eq!(m.edges().len(), 7);
        assert_eq!(m.hide_flat_seams(), 2);
        assert_eq!(m.edges().len(), 5, "only the outline: {:?}", m.edges());
        assert_eq!(m.hide_flat_seams(), 2, "idempotent");
        assert_eq!(m.edges().len(), 5);
        // A ridge (two slopes meeting) is a crease: kept.
        let vertices = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 5.0, 2.0), Vec3::new(0.0, 5.0, 2.0)];
        let mut ridge = vertices.clone();
        ridge.extend([Vec3::new(10.0, 10.0, 0.0), Vec3::new(0.0, 10.0, 0.0)]);
        let mut m = Mesh { vertices: ridge, faces: vec![face(vec![0, 1, 2, 3]), face(vec![3, 2, 4, 5])], kind: MeshKind::Polyface };
        assert_eq!(m.hide_flat_seams(), 0);
        assert_eq!(m.edges().len(), 7);
        // A sheet folded back on itself (same plane, facing opposite ways): its fold is an edge.
        let mut m = Mesh {
            vertices: vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0)],
            faces: vec![face(vec![0, 1, 2]), face(vec![1, 2, 3])],
            kind: MeshKind::Polyface,
        };
        assert_eq!(m.hide_flat_seams(), 0);
        // Corners repeated per face are welded: two coplanar quads sharing an edge by place.
        let mut m = Mesh {
            vertices: [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (1.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0)]
                .iter()
                .map(|(x, y)| Vec3::new(*x, *y, 0.0))
                .collect(),
            faces: vec![face(vec![0, 1, 2, 3]), face(vec![4, 5, 6, 7])],
            kind: MeshKind::Polyface,
        };
        assert_eq!(m.hide_flat_seams(), 1);
        assert_eq!(m.edges().len(), 6, "the shared edge is hidden on both faces' sides");
        // Hostile: missing vertices, NaN corners and an empty mesh hide nothing and never panic.
        let mut m = Mesh {
            vertices: vec![Vec3::new(f64::NAN, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            faces: vec![face(vec![0, 1, 9]), face(vec![1, 0, 9]), face(vec![])],
            kind: MeshKind::Polyface,
        };
        assert_eq!(m.hide_flat_seams(), 0);
        assert_eq!(Mesh::default().hide_flat_seams(), 0);
    }
}
