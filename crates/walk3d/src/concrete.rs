//! Concrete in the building spec: slabs, footings, grade beams, piers and pole bases, equipment
//! housekeeping pads, ductbank encasement and handhole bases, each an element with its
//! reinforcing and what is cast into it; the pad decision for each piece of floor- or
//! grade-mounted equipment (required, why, whose scope); and the pours, with the electrical items
//! that must be in or under each before concrete (the hold points).
//!
//! The quantities (volume, forms, rebar, embeds) and the coordination checks are the engine's
//! (`concrete.*` commands); this module only holds what the prints and the project say.

use serde::{Deserialize, Serialize};

/// Elements, pads, pours and rebar or embeds per element, at most (hostile specs).
pub const MAX_CONCRETE: usize = 10_000;

/// The concrete of the building.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Concrete {
    /// Slabs, footings, grade beams, piers, pads, encasement, handhole bases.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<ConcreteElement>,
    /// A pad decision per piece of floor- or grade-mounted equipment (by its tag).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pads: Vec<PadDecision>,
    /// The pours, with their dates and hold points.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pours: Vec<Pour>,
    /// The project's rules (pad margin and height, chamfer, waste, covers, unit costs…) when
    /// they differ from the defaults; see the engine's `concrete.rules`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<serde_json::Value>,
    /// The delegated slab and foundation design as its pages draw it (Q6791): the PT tendon
    /// layouts and the forming/foundation plan, in each page's own units. The build fits each
    /// page onto the lowest level's floor and builds the pours, tendons, ribs and footings from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design: Option<FoundationDesign>,
}

impl Concrete {
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty() && self.pads.is_empty() && self.pours.is_empty() && self.rules.is_none() && self.design.is_none()
    }
}

/// A delegated slab and foundation design read off its pages (a PT supplier's tendon layouts,
/// forming plan, footing schedules and details).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FoundationDesign {
    pub pages: Vec<DesignPage>,
    /// The footing schedules' rows.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub footing_types: Vec<FootingType>,
    /// The slab's thickness as the design prints it, inches (0: not read), and where.
    pub slab_in: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub slab_source: String,
    /// The ribs' (grade beams') section as its note prints it, inches (0: not read), and where.
    pub rib_width_in: f64,
    pub rib_depth_in: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rib_source: String,
    /// What the read found worth saying (a page left out, a table that disagrees with the plan).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// One page of the design: a tendon layout (one pour's, or the whole slab's) or a forming /
/// foundation plan, in the page's own units.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignPage {
    /// `file p.N`.
    pub source: String,
    /// `tendon_layout` or `foundation_plan`.
    pub kind: String,
    /// The pour the page draws (`1`), from its title; empty: the whole slab.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pour: String,
    /// The plan's extent on the page: `[x0, y0, x1, y1]` (the slab's edges as drawn).
    pub plan: [f64; 4],
    /// The page's printed plan scale, inches per foot (0: none printed).
    pub scale_in_per_ft: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tendons: Vec<DesignTendon>,
    /// The strand list's total (its rows' quantities, else its TOTAL line; 0: no list).
    pub listed_tendons: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub footings: Vec<DesignMark>,
    /// Ribs (grade beams) as their centrelines, with the width the page draws them (page units).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ribs: Vec<DesignRib>,
    /// Pour labels (`POUR 1`) where the plan prints them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pour_labels: Vec<DesignMark>,
    /// A pour joint drawn across the plan: its two ends.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<[[f64; 2]; 2]>,
}

/// A tendon as its layout draws it: its count identifier, its mark (`S-40`), whether a slab or
/// a beam (banded) tendon, and its drawn line (page units).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignTendon {
    pub number: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mark: String,
    /// `slab` or `beam`, by the page's legend for the mark's prefix (empty: not said).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    pub path: Vec<[f64; 2]>,
    /// Its own line wasn't found: laid along the nearest drawn tendon's line through its
    /// identifier.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub derived: bool,
}

/// A mark printed on a plan and the point it marks (page units).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignMark {
    pub mark: String,
    pub at: [f64; 2],
    /// The symbol it labels was found (a footing's square); else `at` is the label's own point.
    pub on_symbol: bool,
}

/// A rib or grade beam drawn on the plan: its centreline and drawn width (page units).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignRib {
    pub path: Vec<[f64; 2]>,
    pub width: f64,
}

/// A footing schedule row.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FootingType {
    /// Its mark and the alternates printed with it (`F2B/P2B` → both).
    pub marks: Vec<String>,
    pub qty: u32,
    /// Width × length × depth, inches.
    pub size_in: [f64; 3],
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reinforcement: String,
    /// The schedule's title (`FOOTING SCHEDULE - POUR 1`) and pour.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub schedule: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pour: String,
    pub source: String,
}

/// One piece of concrete.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConcreteElement {
    /// Its mark or a made-up id (`F-1`, `SOG-L1`, `PB-3`).
    pub id: String,
    /// `slab`, `footing`, `grade_beam`, `pier`, `pole_base`, `pad`, `encasement`, `handhole_base`.
    pub kind: String,
    pub level: String,
    /// Plan corners (sheet units) of a slab, footing, pad or handhole base, or the box round a
    /// pier or pole base (`round`).
    pub min: [f64; 2],
    pub max: [f64; 2],
    /// A grade beam, continuous footing or ductbank: its centreline (sheet units); its width is
    /// `width_in`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<[f64; 2]>,
    pub width_in: f64,
    /// Thickness (a slab), depth (a footing, beam, pier, encasement) or height (a pad), inches.
    pub depth_in: f64,
    /// Top of the element above the level's floor, feet (a footing: negative).
    pub top_ft: f64,
    /// Round in plan (a drilled pier, a pole base): the diameter is the box's smaller side.
    pub round: bool,
    /// A pad's top edge chamfer, inches (0: none).
    pub chamfer_in: f64,
    /// A slab's thickened edge: width and total depth, inches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thickened_edge_in: Option<[f64; 2]>,
    /// A slab's depressions (recesses): plan corners and depth.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub depressions: Vec<Depression>,
    /// Placed against earth (footings, piers, encasement): no forms on the sides.
    pub earth_formed: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rebar: Vec<Rebar>,
    /// Welded wire reinforcement, as printed (`6x6-W2.9xW2.9`), over the whole top.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mesh: String,
    /// What is cast in: the Ufer electrode, conduits and stub-ups, sleeves, anchor bolts, embeds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<Embed>,
    /// Whose scope: `electrical`, `concrete`, `gc`, `utility`, `mechanical`… (empty: not given).
    pub owner: String,
    /// Where it came from: a sheet and detail, a spec section.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// The pour it is placed in (a `Pour::id`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pour: String,
    /// A pad: the equipment it carries (its tag).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub equipment: String,
}

impl Default for ConcreteElement {
    fn default() -> Self {
        ConcreteElement {
            id: String::new(),
            kind: "slab".into(),
            level: String::new(),
            min: [0.0; 2],
            max: [0.0; 2],
            path: Vec::new(),
            width_in: 0.0,
            depth_in: 0.0,
            top_ft: 0.0,
            round: false,
            chamfer_in: 0.0,
            thickened_edge_in: None,
            depressions: Vec::new(),
            earth_formed: false,
            rebar: Vec::new(),
            mesh: String::new(),
            embeds: Vec::new(),
            owner: String::new(),
            source: String::new(),
            pour: String::new(),
            equipment: String::new(),
        }
    }
}

/// A recess in a slab's top (a shower, a mat well, an equipment pit).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Depression {
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub depth_in: f64,
}

/// Reinforcing as drawn in the details.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rebar {
    /// Bar size: `#4`, `#5`.
    pub bar: String,
    /// `x`, `y` or `each_way` (a mat; bars across the plan box), `long` (along a path or a pier:
    /// `count` bars), `ties` (stirrups or ties round the section at `spacing_in`), `dowels`
    /// (`count` bars of `length_in`).
    pub direction: String,
    /// Spacing, inches (mats and ties).
    pub spacing_in: f64,
    /// Bars (long bars, dowels).
    pub count: u32,
    /// Dowel length, inches.
    pub length_in: f64,
    /// Clear cover, inches (0: the rules' cover for the element).
    pub cover_in: f64,
    /// Lap splice, inches (0: the rules' laps, by bar).
    pub lap_in: f64,
    /// Mats: top and bottom = 2.
    pub layers: u32,
}

impl Default for Rebar {
    fn default() -> Self {
        Rebar { bar: "#4".into(), direction: "each_way".into(), spacing_in: 12.0, count: 0, length_in: 0.0, cover_in: 0.0, lap_in: 0.0, layers: 1 }
    }
}

/// Something cast into the concrete.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Embed {
    /// `ufer` (the concrete-encased electrode), `conduit` (under-slab or through a footing),
    /// `stub_up` (conduit up through a pad or slab), `sleeve`, `anchor_bolt`, `embed_plate`,
    /// `ground_rod`, `bond` (a bond to the rebar).
    pub kind: String,
    /// Size as printed: `#4 bar`, `#4 Cu`, `2"`, `3/4" x 18"`.
    pub size: String,
    pub count: u32,
    /// Plan point (sheet units), or none: the element's centre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<[f64; 2]>,
    /// A run (a Ufer conductor, an under-slab conduit): its length, feet (0: a point item).
    pub length_ft: f64,
    /// Diameter, inches (conduit OD, sleeve, bolt) when the size doesn't give it.
    pub diameter_in: f64,
    /// Depth of its centre below the element's top, inches (0: mid-depth).
    pub depth_in: f64,
    /// An anchor bolt's embedment and projection, inches.
    pub embed_in: f64,
    pub projection_in: f64,
    /// Whose scope (empty: the element's owner).
    pub owner: String,
    /// The sheet or detail that calls for it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
}

impl Default for Embed {
    fn default() -> Self {
        Embed {
            kind: "conduit".into(),
            size: String::new(),
            count: 1,
            at: None,
            length_ft: 0.0,
            diameter_in: 0.0,
            depth_in: 0.0,
            embed_in: 0.0,
            projection_in: 0.0,
            owner: String::new(),
            source: String::new(),
        }
    }
}

/// Whether a piece of equipment sits on a housekeeping pad, why, and whose the pad is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PadDecision {
    /// The equipment's tag.
    pub equipment: String,
    /// `Some(true)`: a pad; `Some(false)`: none (on the slab, on a curb, on a stand); none:
    /// not decided yet.
    pub required: Option<bool>,
    /// Why: a spec section, a detail, a utility or manufacturer requirement.
    pub basis: String,
    /// Whose scope: `electrical`, `concrete`, `gc`, `utility`, `mechanical`.
    pub owner: String,
    /// Overrides of the rules for this pad: the margin beyond the equipment on each side, the
    /// height and the chamfer, inches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub margin_in: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height_in: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chamfer_in: Option<f64>,
    /// A size fixed by a detail (width × depth, inches); none: sized from the footprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_in: Option<[f64; 2]>,
    /// The side the equipment is worked from (`n`, `s`, `e`, `w`), for the clearance check;
    /// none: either long side.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub front: String,
    /// The pour it is placed in.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pour: String,
    /// Reinforcing and embeds of the pad (beyond the anchor bolts and stub-ups found from the
    /// equipment and its feeders).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rebar: Vec<Rebar>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<Embed>,
}

/// A concrete placement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pour {
    /// `P-1`, `FDN-A`.
    pub id: String,
    /// What it is (`Footings grid A–C`).
    pub name: String,
    /// The scheduled date, `YYYY-MM-DD` (from the 4D schedule or entered).
    pub date: String,
    /// Done: concrete is in (no more embeds can go in).
    pub placed: bool,
    /// Hold points confirmed in place before the pour.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub signoffs: Vec<Signoff>,
}

/// A hold point confirmed: the item (its key in the pour's checklist), by whom and when.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Signoff {
    pub item: String,
    pub by: String,
    /// `YYYY-MM-DD`.
    pub on: String,
}
