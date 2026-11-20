//! CADaddy's 3D furniture and fixture library: original parametric models, each a block with a 3D
//! body (3DFACE objects) and its 2D plan view, built here in code from boxes, prisms and
//! cylinders at real sizes. Nothing is copied from an outside model library.
//!
//! Sizes are inches. Like the 2D fixtures ([`super::symbols`]), a model's insertion point is the
//! middle of its back edge (the wall it stands or hangs against), the model extending in −Y; free-
//! standing furniture is centred on its insertion point. The plan view lies at Z 0; the body
//! stands at its mounting height ([`Model::mount_in`]: the bottom of the body above the floor).
//! Models with a 2D library symbol name it ([`Model::twin_of`]): a placed symbol can get its 3D
//! twin at that height.
//!
//! A model's sizes are named parameters ([`Model::params`]: width, depth, height or length, each
//! with a default and an allowed range). The default size is the model as it has always been
//! placed (block [`Model::name`]); any other size is its own block, the size in its name
//! ([`Model::block_name`]), so two sizes never share a block.

use cadaddy_geom::{PolyVertex, Vec2, Vec3};

use crate::{Circle, Entity, EntityKind, Face3d, Handle, Line, LwPolyline};

/// The axis a size parameter sets: width along X, depth (or a light's length) along Y, height
/// along Z.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Width,
    Depth,
    Height,
}

/// One named size of a model, inches.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    /// `width`, `depth`, `height` or `length`.
    pub name: &'static str,
    pub axis: Axis,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    /// What the size measures, when the name alone doesn't say.
    pub about: &'static str,
}

/// A model's size, inches: width (X), depth (Y) and height (Z) of the body. An axis the model
/// has no parameter for is 0 and unused.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub w: f64,
    pub d: f64,
    pub h: f64,
}

impl Size {
    fn get(&self, a: Axis) -> f64 {
        match a {
            Axis::Width => self.w,
            Axis::Depth => self.d,
            Axis::Height => self.h,
        }
    }
    fn set(&mut self, a: Axis, v: f64) {
        match a {
            Axis::Width => self.w = v,
            Axis::Depth => self.d = v,
            Axis::Height => self.h = v,
        }
    }
}

/// One library model.
#[derive(Clone, Copy, Debug)]
pub struct Model {
    /// The block name it is placed as at its default size (`M3_DESK`).
    pub name: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    /// Bottom of the body above the floor, inches.
    pub mount_in: f64,
    /// The 2D library symbol this is the 3D twin of.
    pub twin_of: Option<&'static str>,
    pub keywords: &'static str,
    /// The sizes that can be set; empty for a fixed-size model.
    pub params: &'static [Param],
    plan: fn(&mut Plan, Size),
    body: fn(&mut Body, Size),
}

/// Most sizes kept in a block name; inputs are capped long before this.
const NAME_DECIMALS: f64 = 1000.0;

/// `v` as it goes into a block name: up to three decimals, no trailing zeros.
fn size_text(v: f64) -> String {
    let r = (v * NAME_DECIMALS).round() / NAME_DECIMALS;
    let t = format!("{r:.3}");
    t.trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Model {
    /// The default size.
    pub fn default_size(&self) -> Size {
        let mut s = Size { w: 0.0, d: 0.0, h: 0.0 };
        for p in self.params {
            s.set(p.axis, p.default);
        }
        s
    }
    /// The size with `given` (`(name, inches)`, any case) over the defaults. An unknown name, a
    /// non-finite value or one outside its range is an error that says what is allowed.
    pub fn size(&self, given: &[(&str, f64)]) -> Result<Size, String> {
        let mut s = self.default_size();
        for &(name, v) in given {
            let Some(p) = self.params.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim())) else {
                return Err(if self.params.is_empty() {
                    format!("{} has one fixed size; it takes no `{name}`.", self.name)
                } else {
                    let names: Vec<&str> = self.params.iter().map(|p| p.name).collect();
                    format!("{} has no size `{name}`; its sizes are {} (see models3d.list).", self.name, names.join(", "))
                });
            };
            if !v.is_finite() || v < p.min || v > p.max {
                return Err(format!(
                    "{} `{}` must be from {} to {} inches (got {}).",
                    self.name,
                    p.name,
                    size_text(p.min),
                    size_text(p.max),
                    if v.is_finite() { size_text(v) } else { "not a number".into() }
                ));
            }
            s.set(p.axis, v);
        }
        Ok(s)
    }
    /// Whether `s` is the default size (as a block name keeps it).
    pub fn is_default(&self, s: Size) -> bool {
        self.params.iter().all(|p| size_text(s.get(p.axis)) == size_text(p.default))
    }
    /// The block a placement at size `s` uses: the model's name at its default size, else the name
    /// with the sizes in parameter order (`M3_DOOR_36_34X82`).
    pub fn block_name(&self, s: Size) -> String {
        if self.is_default(s) {
            return self.name.to_string();
        }
        let parts: Vec<String> = self.params.iter().map(|p| size_text(s.get(p.axis))).collect();
        format!("{}_{}", self.name, parts.join("X"))
    }
    /// The plan view (Z 0) at the default size, handle 0.
    pub fn plan(&self) -> Vec<Entity> {
        self.plan_sized(self.default_size())
    }
    /// The 3D body at its mounting height at the default size, handle 0.
    pub fn body(&self) -> Vec<Entity> {
        self.body_sized(self.default_size())
    }
    /// The block's objects at the default size: the plan view and the body.
    pub fn entities(&self) -> Vec<Entity> {
        self.entities_sized(self.default_size())
    }
    /// The plan view at size `s`.
    pub fn plan_sized(&self, s: Size) -> Vec<Entity> {
        let mut p = Plan::default();
        (self.plan)(&mut p, s);
        p.out
    }
    /// The body at size `s`.
    pub fn body_sized(&self, s: Size) -> Vec<Entity> {
        let mut b = Body { out: Vec::new(), z0: self.mount_in };
        (self.body)(&mut b, s);
        b.out
    }
    /// The plan view and the body at size `s`.
    pub fn entities_sized(&self, s: Size) -> Vec<Entity> {
        let mut v = self.plan_sized(s);
        v.extend(self.body_sized(s));
        v
    }
    pub fn matches(&self, query: &str) -> bool {
        let hay = format!("{} {} {} {}", self.name, self.label, self.category, self.keywords).to_ascii_lowercase();
        query.split_whitespace().all(|w| hay.contains(&w.to_ascii_lowercase()))
    }
}

/// Every model, in palette order.
pub fn models() -> &'static [Model] {
    MODELS
}

/// The model named `name` (any case).
pub fn model(name: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.name.eq_ignore_ascii_case(name.trim()))
}

/// The model and size a placed library block is: its default-size block (`M3_DESK`) or a sized
/// one (`M3_DESK_72X30X30`, [`Model::block_name`]). Twin bodies (`…_BODY`) and other blocks
/// are none.
pub fn block_model(block: &str) -> Option<(&'static Model, Size)> {
    let block = block.trim();
    if let Some(m) = model(block) {
        return Some((m, m.default_size()));
    }
    MODELS.iter().filter(|m| !m.params.is_empty()).find_map(|m| {
        let head = block.get(..m.name.len()).filter(|h| h.eq_ignore_ascii_case(m.name))?;
        let rest = block.get(head.len()..)?.strip_prefix('_')?;
        let vals: Vec<f64> = rest.split(['X', 'x']).map(|t| t.parse::<f64>().ok()).collect::<Option<_>>()?;
        if vals.len() != m.params.len() {
            return None;
        }
        let given: Vec<(&str, f64)> = m.params.iter().zip(vals).map(|(p, v)| (p.name, v)).collect();
        let s = m.size(&given).ok()?;
        (m.block_name(s).eq_ignore_ascii_case(block)).then_some((m, s))
    })
}

/// The model that is the 3D twin of 2D symbol `symbol`.
pub fn twin(symbol: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.twin_of.is_some_and(|t| t.eq_ignore_ascii_case(symbol.trim())))
}

/// Builds a plan view.
#[derive(Default)]
pub struct Plan {
    out: Vec<Entity>,
}

impl Plan {
    fn add(&mut self, kind: EntityKind) {
        self.out.push(Entity::new(Handle(0), kind));
    }
    fn line(&mut self, a: (f64, f64), b: (f64, f64)) {
        self.add(EntityKind::Line(Line { a: Vec3::new(a.0, a.1, 0.0), b: Vec3::new(b.0, b.1, 0.0) }));
    }
    fn circle(&mut self, c: (f64, f64), r: f64) {
        self.add(EntityKind::Circle(Circle { center: Vec3::new(c.0, c.1, 0.0), radius: r }));
    }
    /// A closed outline through `pts`.
    fn outline(&mut self, pts: &[(f64, f64)]) {
        let vertices = pts.iter().map(|&(x, y)| PolyVertex { p: Vec2::new(x, y), ..PolyVertex::default() }).collect();
        self.add(EntityKind::LwPolyline(LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false }));
    }
    fn rect(&mut self, a: (f64, f64), b: (f64, f64)) {
        self.outline(&[(a.0, a.1), (b.0, a.1), (b.0, b.1), (a.0, b.1)]);
    }
}

/// Builds a 3D body of faces; heights are above the body's bottom ([`Model::mount_in`]).
pub struct Body {
    out: Vec<Entity>,
    z0: f64,
}

/// Facets around a cylinder.
const SIDES: usize = 16;

impl Body {
    fn face(&mut self, c: [Vec3; 4]) {
        self.out.push(Entity::new(Handle(0), EntityKind::Face3d(Face3d { corners: c, hidden_edges: 0 })));
    }
    /// A box from plan corner `a` to `b`, from height `z0` to `z1`.
    fn cube(&mut self, a: (f64, f64), b: (f64, f64), z0: f64, z1: f64) {
        self.prism(&[(a.0, a.1), (b.0, a.1), (b.0, b.1), (a.0, b.1)], z0, z1);
    }
    /// The plan polygon `pts` (convex) stood up from `z0` to `z1`, with top and bottom.
    fn prism(&mut self, pts: &[(f64, f64)], z0: f64, z1: f64) {
        let (z0, z1) = (self.z0 + z0, self.z0 + z1);
        let n = pts.len();
        if n < 3 {
            return;
        }
        let v = |p: (f64, f64), z: f64| Vec3::new(p.0, p.1, z);
        for i in 0..n {
            let (p, q) = (pts[i], pts[(i + 1) % n]);
            self.face([v(p, z0), v(q, z0), v(q, z1), v(p, z1)]);
        }
        // Caps as fans of three-cornered faces (the fourth corner repeats the third).
        for z in [z0, z1] {
            for i in 1..n - 1 {
                self.face([v(pts[0], z), v(pts[i], z), v(pts[i + 1], z), v(pts[i + 1], z)]);
            }
        }
    }
    /// A cylinder (a many-sided prism) on centre `c` of radius `r`.
    fn cylinder(&mut self, c: (f64, f64), r: f64, z0: f64, z1: f64) {
        let pts: Vec<(f64, f64)> =
            (0..SIDES).map(|i| std::f64::consts::TAU * i as f64 / SIDES as f64).map(|a| (c.0 + r * a.cos(), c.1 + r * a.sin())).collect();
        self.prism(&pts, z0, z1);
    }
    /// Four legs of `s` square under the box from `a` to `b`, `h` high.
    fn legs(&mut self, a: (f64, f64), b: (f64, f64), s: f64, h: f64) {
        let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
        for (x, y) in [(x0, y0), (x1 - s, y0), (x0, y1 - s), (x1 - s, y1 - s)] {
            self.cube((x, y), (x + s, y + s), 0.0, h);
        }
    }
}

macro_rules! model {
    ($name:expr, $label:expr, $cat:expr, $mount:expr, $twin:expr, $kw:expr, $params:expr, $plan:expr, $body:expr) => {
        Model {
            name: $name,
            label: $label,
            category: $cat,
            mount_in: $mount,
            twin_of: $twin,
            keywords: $kw,
            params: $params,
            plan: $plan,
            body: $body,
        }
    };
}

const FURN: &str = "Furniture";
const PLUMB: &str = "Plumbing fixtures";
const OPEN: &str = "Doors and windows";
const LIGHT: &str = "Lighting";
const DEV: &str = "Power and devices";

/// A size parameter.
const fn sz(name: &'static str, axis: Axis, default: f64, min: f64, max: f64) -> Param {
    Param { name, axis, default, min, max, about: "" }
}
/// A size parameter with a note on what it measures.
const fn sz_about(name: &'static str, axis: Axis, default: f64, min: f64, max: f64, about: &'static str) -> Param {
    Param { name, axis, default, min, max, about }
}

const FIXED: &[Param] = &[];
const W: Axis = Axis::Width;
const D: Axis = Axis::Depth;
const H: Axis = Axis::Height;

/// Width, depth and height of a piece of furniture or casework.
macro_rules! wdh {
    ($w:expr, $w0:expr, $w1:expr; $d:expr, $d0:expr, $d1:expr; $h:expr, $h0:expr, $h1:expr) => {
        &[sz("width", W, $w, $w0, $w1), sz("depth", D, $d, $d0, $d1), sz("height", H, $h, $h0, $h1)]
    };
}

/// A bed: headboard at the wall (Y 0), mattress and pillows out from it.
fn bed_plan(p: &mut Plan, s: Size) {
    let (x, d) = (s.w / 2.0, s.d);
    p.rect((-x, -d), (x, 0.0));
    p.rect((-x + 4.0, -20.0), (-2.0, -4.0));
    p.rect((2.0, -20.0), (x - 4.0, -4.0));
}
fn bed_body(b: &mut Body, s: Size) {
    let (x, d) = (s.w / 2.0, s.d);
    b.cube((-x, -2.0), (x, 0.0), 0.0, s.h);
    b.cube((-x, -d), (x, -2.0), 0.0, 12.0);
    b.cube((-x, -d), (x, -2.0), 12.0, 24.0);
    b.cube((-x + 4.0, -20.0), (-2.0, -4.0), 24.0, 29.0);
    b.cube((2.0, -20.0), (x - 4.0, -4.0), 24.0, 29.0);
}

/// A lay-in troffer: flange `w` × `d` with its housing 2" in from the edge.
fn troffer_plan(p: &mut Plan, s: Size) {
    p.rect((-s.w / 2.0, -s.d / 2.0), (s.w / 2.0, s.d / 2.0));
}
fn troffer_body(b: &mut Body, s: Size) {
    let (x, y) = (s.w / 2.0, s.d / 2.0);
    b.cube((-x, -y), (x, y), 0.0, 0.5);
    b.cube((-x + 2.0, -y + 2.0), (x - 2.0, y - 2.0), 0.5, if s.d >= 48.0 { 6.0 } else { 5.0 });
}
const TROFFER_2X4: &[Param] = &[sz("width", W, 24.0, 12.0, 48.0), sz("length", D, 48.0, 12.0, 96.0)];
const TROFFER_2X2: &[Param] = &[sz("width", W, 24.0, 12.0, 48.0), sz("length", D, 24.0, 12.0, 96.0)];

/// A cover plate's plan: its outline on the wall.
fn plate_plan(p: &mut Plan, w: f64) {
    p.rect((-w / 2.0, -0.3), (w / 2.0, 0.0));
}

static MODELS: &[Model] = &[
    // ---------- furniture (free-standing: centred on the insertion point) ----------
    model!(
        "M3_DESK",
        "Desk 60×30",
        FURN,
        0.0,
        None,
        "table office workstation",
        wdh!(60.0, 36.0, 96.0; 30.0, 20.0, 48.0; 30.0, 26.0, 34.0),
        |p, s| p.rect((-s.w / 2.0, -s.d / 2.0), (s.w / 2.0, s.d / 2.0)),
        |b, s| {
            let (x, y, top) = (s.w / 2.0, s.d / 2.0, s.h - 1.5);
            b.cube((-x, -y), (x, y), top, s.h);
            b.cube((-x + 1.0, -y + 1.0), (-x + 3.0, y - 1.0), 0.0, top);
            b.cube((x - 3.0, -y + 1.0), (x - 1.0, y - 1.0), 0.0, top);
            b.cube((-x + 3.0, y - 3.0), (x - 3.0, y - 2.0), 10.0, top);
        }
    ),
    model!(
        "M3_CHAIR_TASK",
        "Task chair",
        FURN,
        0.0,
        None,
        "office seat swivel",
        &[sz_about("width", W, 24.0, 20.0, 30.0, "the base's diameter"), sz("height", H, 36.0, 30.0, 48.0)],
        |p, s| {
            p.circle((0.0, 0.0), s.w / 2.0);
            p.rect((-9.0, 8.0), (9.0, 10.0));
        },
        |b, s| {
            b.cylinder((0.0, 0.0), s.w / 2.0, 0.0, 2.0);
            b.cylinder((0.0, 0.0), 1.2, 2.0, 16.0);
            b.cube((-9.5, -9.5), (9.5, 9.5), 16.0, 19.0);
            b.cube((-9.0, 8.0), (9.0, 10.0), 19.0, s.h);
        }
    ),
    model!(
        "M3_CHAIR",
        "Side chair",
        FURN,
        0.0,
        None,
        "seat guest dining",
        wdh!(18.0, 14.0, 24.0; 18.0, 14.0, 24.0; 34.0, 24.0, 48.0),
        |p, s| p.rect((-s.w / 2.0, -s.d / 2.0), (s.w / 2.0, s.d / 2.0)),
        |b, s| {
            let (x, y) = (s.w / 2.0, s.d / 2.0);
            b.legs((-x, -y), (x, y), 1.25, 17.0);
            b.cube((-x, -y), (x, y), 17.0, 18.5);
            b.cube((-x, y - 1.5), (x, y), 18.5, s.h);
        }
    ),
    model!(
        "M3_TABLE_DINING",
        "Dining table 60×36",
        FURN,
        0.0,
        None,
        "table conference",
        wdh!(60.0, 30.0, 120.0; 36.0, 24.0, 60.0; 30.0, 26.0, 32.0),
        |p, s| p.rect((-s.w / 2.0, -s.d / 2.0), (s.w / 2.0, s.d / 2.0)),
        |b, s| {
            let (x, y) = (s.w / 2.0, s.d / 2.0);
            b.legs((-x + 2.0, -y + 2.0), (x - 2.0, y - 2.0), 2.5, s.h - 1.5);
            b.cube((-x, -y), (x, y), s.h - 1.5, s.h);
        }
    ),
    model!(
        "M3_TABLE_COFFEE",
        "Coffee table 42×20",
        FURN,
        0.0,
        None,
        "table low lounge",
        wdh!(42.0, 24.0, 60.0; 20.0, 16.0, 36.0; 17.5, 12.0, 24.0),
        |p, s| p.rect((-s.w / 2.0, -s.d / 2.0), (s.w / 2.0, s.d / 2.0)),
        |b, s| {
            let (x, y) = (s.w / 2.0, s.d / 2.0);
            b.legs((-x + 1.0, -y + 1.0), (x - 1.0, y - 1.0), 2.0, s.h - 1.5);
            b.cube((-x, -y), (x, y), s.h - 1.5, s.h);
        }
    ),
    model!(
        "M3_SOFA",
        "Sofa 84×36",
        FURN,
        0.0,
        None,
        "couch lounge seat",
        wdh!(84.0, 48.0, 120.0; 36.0, 30.0, 42.0; 32.0, 26.0, 40.0),
        |p, s| {
            let (x, y) = (s.w / 2.0, s.d / 2.0);
            p.rect((-x, -y), (x, y));
            p.line((-x + 6.0, y - 8.0), (x - 6.0, y - 8.0));
        },
        |b, s| {
            let (x, y) = (s.w / 2.0, s.d / 2.0);
            b.cube((-x, -y), (x, y), 0.0, 17.0);
            b.cube((-x, y - 8.0), (x, y), 17.0, s.h);
            b.cube((-x, -y), (-x + 6.0, y - 8.0), 17.0, 25.0);
            b.cube((x - 6.0, -y), (x, y - 8.0), 17.0, 25.0);
        }
    ),
    model!(
        "M3_BED_QUEEN",
        "Queen bed 60×80",
        FURN,
        0.0,
        None,
        "bedroom mattress",
        &[sz("width", W, 60.0, 36.0, 90.0), sz("depth", D, 80.0, 72.0, 90.0), sz_about("height", H, 44.0, 30.0, 60.0, "to the top of the headboard")],
        bed_plan,
        bed_body
    ),
    model!(
        "M3_BED_KING",
        "King bed 76×80",
        FURN,
        0.0,
        None,
        "bedroom mattress",
        &[sz("width", W, 76.0, 36.0, 90.0), sz("depth", D, 80.0, 72.0, 90.0), sz_about("height", H, 44.0, 30.0, 60.0, "to the top of the headboard")],
        bed_plan,
        bed_body
    ),
    model!(
        "M3_CABINET_BASE",
        "Base cabinet 24 with counter",
        FURN,
        0.0,
        None,
        "kitchen casework counter",
        &[
            sz("width", W, 24.0, 9.0, 48.0),
            sz_about("depth", D, 25.0, 13.0, 31.0, "to the front of the counter"),
            sz_about("height", H, 36.0, 30.0, 42.0, "to the top of the counter"),
        ],
        |p, s| p.rect((-s.w / 2.0, -s.d), (s.w / 2.0, 0.0)),
        |b, s| {
            let x = s.w / 2.0;
            b.cube((-x, -(s.d - 4.0)), (x, 0.0), 0.0, 4.0);
            b.cube((-x, -(s.d - 1.0)), (x, 0.0), 4.0, s.h - 1.5);
            b.cube((-x, -s.d), (x, 0.0), s.h - 1.5, s.h);
        }
    ),
    model!(
        "M3_CABINET_WALL",
        "Wall cabinet 30×12",
        FURN,
        54.0,
        None,
        "kitchen casework upper",
        wdh!(30.0, 9.0, 48.0; 12.0, 10.0, 24.0; 30.0, 12.0, 42.0),
        |p, s| p.rect((-s.w / 2.0, -s.d), (s.w / 2.0, 0.0)),
        |b, s| b.cube((-s.w / 2.0, -s.d), (s.w / 2.0, 0.0), 0.0, s.h)
    ),
    model!(
        "M3_BOOKCASE",
        "Bookcase 36×12",
        FURN,
        0.0,
        None,
        "shelves shelving",
        wdh!(36.0, 18.0, 48.0; 12.0, 8.0, 24.0; 72.0, 30.0, 96.0),
        |p, s| p.rect((-s.w / 2.0, -s.d), (s.w / 2.0, 0.0)),
        |b, s| {
            let (x, y) = (s.w / 2.0, s.d);
            b.cube((-x, -y), (-x + 0.75, 0.0), 0.0, s.h);
            b.cube((x - 0.75, -y), (x, 0.0), 0.0, s.h);
            // Shelves every 18" from the bottom, and the top; none within 9" under the top.
            let top = s.h - 0.75;
            let shelves = (0..8).map(|i| f64::from(i) * 18.0).take_while(|z| *z < top - 9.0).chain([top]);
            for z in shelves {
                b.cube((-x + 0.75, -y), (x - 0.75, 0.0), z, z + 0.75);
            }
        }
    ),
    // ---------- plumbing fixtures (against the wall at Y 0) ----------
    model!(
        "M3_WATER_CLOSET",
        "Water closet (tank)",
        PLUMB,
        0.0,
        Some("PL_WATER_CLOSET"),
        "toilet wc",
        FIXED,
        |p, _| {
            p.rect((-10.0, -8.0), (10.0, 0.0));
            p.outline(&[(-7.0, -8.0), (7.0, -8.0), (8.0, -18.0), (5.0, -27.0), (-5.0, -27.0), (-8.0, -18.0)]);
        },
        |b, _| {
            b.prism(&[(-6.0, -9.0), (6.0, -9.0), (7.0, -18.0), (4.0, -26.0), (-4.0, -26.0), (-7.0, -18.0)], 0.0, 15.0);
            b.prism(&[(-7.0, -8.0), (7.0, -8.0), (8.0, -18.0), (5.0, -27.0), (-5.0, -27.0), (-8.0, -18.0)], 15.0, 16.0);
            b.cube((-10.0, -8.0), (10.0, 0.0), 15.0, 30.0);
        }
    ),
    model!(
        "M3_LAVATORY",
        "Lavatory (wall-hung)",
        PLUMB,
        28.0,
        Some("PL_LAVATORY"),
        "sink basin washbasin",
        FIXED,
        |p, _| {
            p.rect((-10.0, -18.0), (10.0, 0.0));
            p.circle((0.0, -9.0), 6.0);
        },
        |b, _| {
            b.prism(&[(-10.0, 0.0), (10.0, 0.0), (10.0, -15.0), (6.0, -18.0), (-6.0, -18.0), (-10.0, -15.0)], 0.0, 6.0);
            b.cylinder((0.0, -2.0), 0.6, 6.0, 10.0);
        }
    ),
    model!(
        "M3_SINK_KITCHEN",
        "Kitchen sink in counter",
        PLUMB,
        0.0,
        Some("PL_SINK"),
        "counter sink single bowl",
        &[sz_about("width", W, 30.0, 24.0, 48.0, "of the sink base and its counter")],
        |p, s| {
            let x = s.w / 2.0;
            p.rect((-x, -25.0), (x, 0.0));
            p.rect((-x + 3.0, -21.0), (x - 3.0, -5.0));
        },
        |b, s| {
            let x = s.w / 2.0;
            b.cube((-x, -21.0), (x, 0.0), 0.0, 4.0);
            b.cube((-x, -24.0), (x, 0.0), 4.0, 34.5);
            b.prism(&[(-x, 0.0), (x, 0.0), (x, -25.0), (-x, -25.0)], 34.5, 36.0);
            b.cylinder((0.0, -3.0), 0.75, 36.0, 46.0);
        }
    ),
    model!(
        "M3_URINAL",
        "Urinal",
        PLUMB,
        17.0,
        Some("PL_URINAL"),
        "wall hung",
        FIXED,
        |p, _| p.outline(&[(-9.0, 0.0), (9.0, 0.0), (8.0, -12.0), (4.0, -15.0), (-4.0, -15.0), (-8.0, -12.0)]),
        |b, _| b.prism(&[(-9.0, 0.0), (9.0, 0.0), (8.0, -12.0), (4.0, -15.0), (-4.0, -15.0), (-8.0, -12.0)], 0.0, 24.0)
    ),
    model!(
        "M3_SHOWER",
        "Shower 36×36",
        PLUMB,
        0.0,
        Some("PL_SHOWER"),
        "stall receptor",
        &[sz("width", W, 36.0, 30.0, 72.0), sz("depth", D, 36.0, 30.0, 60.0)],
        |p, s| {
            let x = s.w / 2.0;
            p.rect((-x, -s.d), (x, 0.0));
            p.circle((0.0, -s.d / 2.0), 1.5);
            p.line((-x, -s.d), (x, 0.0));
        },
        |b, s| {
            let x = s.w / 2.0;
            b.cube((-x, -s.d), (x, 0.0), 0.0, 4.0);
            b.cube((-x, -2.0), (x, 0.0), 4.0, 78.0);
            b.cube((-x, -s.d), (-x + 2.0, -2.0), 4.0, 78.0);
            b.cylinder((0.0, -3.0), 1.0, 70.0, 72.0);
        }
    ),
    model!(
        "M3_BATHTUB",
        "Bathtub 60×30",
        PLUMB,
        0.0,
        Some("PL_BATHTUB"),
        "tub bath",
        &[sz("width", W, 60.0, 48.0, 72.0), sz("depth", D, 30.0, 30.0, 42.0)],
        |p, s| {
            let x = s.w / 2.0;
            p.rect((-x, -s.d), (x, 0.0));
            p.rect((-x + 4.0, -s.d + 4.0), (x - 4.0, -4.0));
        },
        |b, s| {
            let (x, y) = (s.w / 2.0, s.d);
            b.cube((-x, -y), (x, -y + 4.0), 0.0, 15.0);
            b.cube((-x, -4.0), (x, 0.0), 0.0, 15.0);
            b.cube((-x, -y + 4.0), (-x + 4.0, -4.0), 0.0, 15.0);
            b.cube((x - 4.0, -y + 4.0), (x, -4.0), 0.0, 15.0);
            b.cube((-x + 4.0, -y + 4.0), (x - 4.0, -4.0), 0.0, 2.0);
        }
    ),
    // ---------- doors and windows (in a wall along X at Y 0; the wall's room face) ----------
    model!(
        "M3_DOOR_36",
        "Door 36×84 with frame",
        OPEN,
        0.0,
        None,
        "leaf swing single",
        &[
            sz_about("width", W, 40.0, 24.0, 76.0, "over the frame; the leaf is 4\" narrower"),
            sz_about("height", H, 86.0, 74.0, 122.0, "over the frame; the leaf is 2\" shorter"),
        ],
        |p, s| {
            let (x, leaf) = (s.w / 2.0, s.w - 4.0);
            p.rect((-x, -1.0), (-x + 2.0, 5.0));
            p.rect((x - 2.0, -1.0), (x, 5.0));
            p.line((-x + 2.0, 0.0), (-x + 2.0, -leaf));
            p.add(EntityKind::Arc(crate::Arc { center: Vec3::new(-x + 2.0, 0.0, 0.0), radius: leaf, start: -std::f64::consts::FRAC_PI_2, end: 0.0 }));
        },
        |b, s| {
            let (x, leaf) = (s.w / 2.0, s.w - 4.0);
            b.cube((-x, -1.0), (-x + 2.0, 5.0), 0.0, s.h);
            b.cube((x - 2.0, -1.0), (x, 5.0), 0.0, s.h);
            b.cube((-x, -1.0), (x, 5.0), s.h - 2.0, s.h);
            b.cube((-x + 2.0, -leaf), (-x + 3.75, 0.0), 0.0, s.h - 2.0);
        }
    ),
    model!(
        "M3_WINDOW_36",
        "Window 36×48",
        OPEN,
        36.0,
        None,
        "glazing opening sill",
        &[sz_about("width", W, 36.0, 12.0, 120.0, "over the frame"), sz_about("height", H, 48.0, 12.0, 96.0, "over the frame")],
        |p, s| {
            let x = s.w / 2.0;
            p.rect((-x, 0.0), (x, 4.0));
            p.line((-x, 2.0), (x, 2.0));
        },
        |b, s| {
            let x = s.w / 2.0;
            b.cube((-x, 0.0), (x, 4.0), 0.0, 1.5);
            b.cube((-x, 0.0), (x, 4.0), s.h - 1.5, s.h);
            b.cube((-x, 0.0), (-x + 1.5, 4.0), 1.5, s.h - 1.5);
            b.cube((x - 1.5, 0.0), (x, 4.0), 1.5, s.h - 1.5);
            b.cube((-x + 1.5, 1.75), (x - 1.5, 2.25), 1.5, s.h - 1.5);
        }
    ),
    // ---------- lighting ----------
    model!(
        "M3_TROFFER_2X4",
        "Troffer 2×4 (lay-in)",
        LIGHT,
        102.0,
        Some("EL_LIGHT_2X4"),
        "fluorescent led fixture ceiling recessed",
        TROFFER_2X4,
        troffer_plan,
        troffer_body
    ),
    model!(
        "M3_TROFFER_2X2",
        "Troffer 2×2 (lay-in)",
        LIGHT,
        102.0,
        Some("EL_LIGHT_2X2"),
        "led fixture ceiling recessed",
        TROFFER_2X2,
        troffer_plan,
        troffer_body
    ),
    model!(
        "M3_DOWNLIGHT",
        "Downlight 6\"",
        LIGHT,
        102.0,
        Some("EL_LIGHT_DOWNLIGHT"),
        "can recessed pot",
        FIXED,
        |p, _| p.circle((0.0, 0.0), 3.75),
        |b, _| {
            b.cylinder((0.0, 0.0), 3.75, 0.0, 0.5);
            b.cylinder((0.0, 0.0), 3.0, 0.5, 6.0);
        }
    ),
    model!(
        "M3_SCONCE",
        "Wall sconce",
        LIGHT,
        68.0,
        Some("EL_LIGHT_SCONCE"),
        "wall light",
        FIXED,
        |p, _| p.outline(&[(-5.0, 0.0), (5.0, 0.0), (3.0, -4.0), (-3.0, -4.0)]),
        |b, _| {
            b.cube((-2.5, -0.5), (2.5, 0.0), 0.0, 8.0);
            b.prism(&[(-5.0, -0.5), (5.0, -0.5), (3.0, -4.0), (-3.0, -4.0)], 2.0, 10.0);
        }
    ),
    model!(
        "M3_STRIP",
        "Strip light 4'",
        LIGHT,
        99.0,
        Some("EL_LIGHT_STRIP"),
        "linear surface",
        &[sz("length", D, 48.0, 12.0, 120.0)],
        |p, s| p.rect((-2.5, -s.d / 2.0), (2.5, s.d / 2.0)),
        |b, s| b.cube((-2.5, -s.d / 2.0), (2.5, s.d / 2.0), 0.0, 3.0)
    ),
    model!("M3_EXIT", "Exit sign", LIGHT, 84.0, Some("EL_LIGHT_EXIT"), "egress emergency", FIXED, |p, _| p.rect((-6.0, -1.5), (6.0, 0.0)), |b, _| b
        .cube((-6.0, -1.5), (6.0, 0.0), 0.0, 8.0)),
    // ---------- power and devices (cover plates on the wall at Y 0) ----------
    model!(
        "M3_RECEPTACLE",
        "Duplex receptacle",
        DEV,
        15.75,
        Some("EL_RECEPTACLE_DUPLEX"),
        "outlet plug",
        FIXED,
        |p, _| plate_plan(p, 2.75),
        |b, _| plate(b, 2.75, 4.5)
    ),
    model!(
        "M3_RECEPTACLE_GFCI",
        "GFCI receptacle",
        DEV,
        15.75,
        Some("EL_RECEPTACLE_GFCI"),
        "outlet ground fault",
        FIXED,
        |p, _| plate_plan(p, 2.75),
        |b, _| plate(b, 2.75, 4.5)
    ),
    model!(
        "M3_RECEPTACLE_QUAD",
        "Quad receptacle",
        DEV,
        15.75,
        Some("EL_RECEPTACLE_QUAD"),
        "outlet fourplex",
        FIXED,
        |p, _| plate_plan(p, 4.5),
        |b, _| plate(b, 4.5, 4.5)
    ),
    model!(
        "M3_RECEPTACLE_WP",
        "Weatherproof receptacle",
        DEV,
        15.75,
        Some("EL_RECEPTACLE_WP"),
        "outlet exterior",
        FIXED,
        |p, _| p.rect((-2.0, -1.5), (2.0, 0.0)),
        |b, _| b.cube((-2.0, -1.5), (2.0, 0.0), 0.0, 5.0)
    ),
    model!("M3_SWITCH", "Switch", DEV, 45.75, Some("EL_SWITCH"), "light toggle", FIXED, |p, _| plate_plan(p, 2.75), |b, _| plate(b, 2.75, 4.5)),
    model!("M3_SWITCH_3WAY", "3-way switch", DEV, 45.75, Some("EL_SWITCH_3WAY"), "light toggle three", FIXED, |p, _| plate_plan(p, 2.75), |b, _| {
        plate(b, 2.75, 4.5)
    }),
    model!("M3_SWITCH_DIMMER", "Dimmer switch", DEV, 45.75, Some("EL_SWITCH_DIMMER"), "light dimmer", FIXED, |p, _| plate_plan(p, 2.75), |b, _| {
        plate(b, 2.75, 4.5)
    }),
    model!("M3_DATA", "Data outlet", DEV, 15.75, Some("EL_DATA"), "network jack", FIXED, |p, _| plate_plan(p, 2.75), |b, _| plate(b, 2.75, 4.5)),
    model!(
        "M3_PANEL",
        "Panelboard 20×6×48",
        DEV,
        30.0,
        Some("EL_PANEL"),
        "electrical panel distribution",
        wdh!(20.0, 14.0, 44.0; 6.0, 4.0, 12.0; 48.0, 20.0, 90.0),
        |p, s| p.rect((-s.w / 2.0, -s.d), (s.w / 2.0, 0.0)),
        |b, s| b.cube((-s.w / 2.0, -s.d), (s.w / 2.0, 0.0), 0.0, s.h)
    ),
    model!(
        "M3_FA_PULL",
        "Fire alarm pull station",
        DEV,
        45.75,
        Some("EL_FA_PULL"),
        "manual station",
        FIXED,
        |p, _| p.rect((-2.5, -1.5), (2.5, 0.0)),
        |b, _| b.cube((-2.5, -1.5), (2.5, 0.0), 0.0, 5.5)
    ),
    model!(
        "M3_FA_HORN_STROBE",
        "Horn/strobe",
        DEV,
        80.0,
        Some("EL_FA_HORN_STROBE"),
        "notification appliance",
        FIXED,
        |p, _| p.rect((-2.5, -2.0), (2.5, 0.0)),
        |b, _| b.cube((-2.5, -2.0), (2.5, 0.0), 0.0, 5.0)
    ),
];

/// A cover plate `w` wide and `h` tall on the wall (its bottom at the mounting height: a 4½"
/// plate centred 18" above the floor mounts at 15¾").
fn plate(b: &mut Body, w: f64, h: f64) {
    b.cube((-w / 2.0, -0.3), (w / 2.0, 0.0), 0.0, h);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_twins_exist_in_the_2d_library() {
        let mut names: Vec<&str> = models().iter().map(|m| m.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), models().len());
        for m in models() {
            if let Some(t) = m.twin_of {
                assert!(super::super::symbols::symbol(t).is_some(), "{} names a 2D symbol {t} that doesn't exist", m.name);
            }
        }
    }

    #[test]
    fn sizes_are_checked_and_each_size_names_its_own_block() {
        for m in models() {
            let d = m.default_size();
            assert_eq!(m.block_name(d), m.name, "the default size is today's block");
            assert_eq!(block_model(m.name).map(|(b, s)| (b.name, s)), Some((m.name, d)));
            let mut names: Vec<&str> = m.params.iter().map(|p| p.name).collect();
            names.dedup();
            assert_eq!(names.len(), m.params.len(), "{}", m.name);
            for p in m.params {
                assert!(p.min > 0.0 && p.min <= p.default && p.default <= p.max, "{} {}", m.name, p.name);
                // Every size in range round-trips through its block name; out of range is refused.
                for v in [p.min, p.max] {
                    let s = m.size(&[(p.name, v)]).unwrap();
                    let b = m.block_name(s);
                    assert_eq!(v == p.default, b == m.name, "{b}");
                    assert_eq!(block_model(&b).map(|(x, y)| (x.name, y)), Some((m.name, s)), "{b}");
                    assert_eq!(block_model(&b.to_ascii_lowercase()).map(|(x, _)| x.name), Some(m.name), "{b}");
                }
                for v in [p.min - 0.5, p.max + 0.5, f64::NAN, f64::INFINITY] {
                    let e = m.size(&[(p.name, v)]).unwrap_err();
                    assert!(e.contains(p.name) && e.contains("inches"), "{e}");
                }
            }
            assert!(m.size(&[("colour", 1.0)]).is_err());
        }
        let desk = model("M3_DESK").unwrap();
        let s = desk.size(&[("WIDTH", 72.5), ("depth", 30.0)]).unwrap();
        assert_eq!(desk.block_name(s), "M3_DESK_72.5X30X30");
        // Not library blocks: twin bodies, other sizes counts, junk.
        for b in ["M3_DESK_BODY", "M3_DESK_72X30", "M3_DESK_72X30X30X1", "M3_DESK_", "M3_DESK_500X30X30", "M3_RECEPTACLE_2X2", "DESK"] {
            assert!(block_model(b).is_none(), "{b}");
        }
        assert_eq!(block_model("M3_CHAIR_TASK_26X40").map(|(m, s)| (m.name, s.w, s.h)), Some(("M3_CHAIR_TASK", 26.0, 40.0)));
    }
}
