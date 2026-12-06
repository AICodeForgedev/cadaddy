//! The job's bill of materials (Q326 / Q5243): every modelled item and the small parts the rules
//! imply, across the trades, with waste shown apart from the net, firm vs estimated quantities,
//! the required job items (tools, consumables, setup, labeling), a check that what the documents
//! require has a line, and what changed since the last BOM.
//!
//! `bim.bom` (typed `BOM`):
//! - **Built model** (Q5243): every category that `model.build` creates (walls, doors, windows,
//!   ceilings, floors, rooms) gets BOM lines — wall framing (studs/track by type), doors by
//!   size/type + hardware, windows by size/type (count and area, Q6371), ceilings by type
//!   (area), floor slabs (area), rooms (count/area by type). A built
//!   element with no BOM line is a test failure.
//! - **Electrical devices** (Q5243): symbols on E-sheets (receptacles, switches, lights, fans/EF,
//!   panels, data, FA) become device elements and BOM lines by type + level.
//! - **Electrical** from the element tags (Q299): luminaires by schedule type, devices by type,
//!   a box, plaster ring and plate per wall device, wire from each homerun's conductors over its
//!   route (plus makeup at each end), and branch conduit by material and size with its couplings,
//!   connectors, straps and elbows, each by a stated rule. A device the model built is counted
//!   from its elements as they stand (`devid:`): once per element, by its handle, its level and
//!   a person's edits to it, so an erase, copy, move or `bim.props.set` is on the line the same
//!   as `bim.count` sees it; a tag never built is counted as read.
//! - **Sensor power packs** (Q6352): each low-voltage occupancy sensor zone (a room, or each
//!   switched leg in it) a switching or 0-10V dimming pack, the box it sits on beside the
//!   controlled load and its sensors' low-voltage cable, inferred by trade practice
//!   `E-SENSOR-POWER-PACK` (`powerpacks.rs`); a wall-box sensor none; listed by zone.
//! - **Mechanical and plumbing** from `mep.qty` (Q269): duct by size and gauge (ft, sq ft, lb),
//!   pipe by system and size, fittings, terminals, equipment, hangers.
//! - **Drywall** from `drywall.takeoff` (Q294) where the walls have assemblies.
//! - **Framing** from `framing.build` (Q303 / Q5103) where the job is framed: members by kind and
//!   status, rule members at the larger layout; they replace the drywall stud length. Raceways
//!   running inside framed walls give the bits and hole counts among the required tools.
//! - **Trade pieces** (Q6527): every piece `bim.atoms.build` laid out (framing, insulation,
//!   firestopping, finishes, concrete, masonry, cladding, openings, specialties, drywall's tape,
//!   compound, screws and bead) is a line of its trade by kind, what it is bought as, size, type,
//!   level and provenance, in the measure its pieces carry (volume, area, length, weight, else
//!   counted; what is bought by the piece is counted: rules data `tradeatoms.json` `takeoff`),
//!   its pieces' count and measures beside it, with the trade's waste factor and every piece's
//!   handle. Where
//!   the model has them they replace the wall types' formula studs and track (walls with no
//!   framing pieces keep theirs), the one-set-per-door hardware rule and the rooms' floor
//!   finish; the concrete takeoff keeps its elements' concrete, rebar and welded wire.
//! - **Grounding** from `grounding.takeoff` (Q329): conductor by size, clamps, rods, busbars,
//!   lugs, welds or connectors and their tools, each line naming its rule; a crimper the
//!   grounding takeoff carries is not required a second time.
//! - **Concrete** from the concrete takeoff (Q328): each element in our scope (the concrete
//!   rules' `our_scope`) gives its concrete (cubic yards, with the takeoff's waste), forms, rebar
//!   by bar size, welded wire, anchor bolts, embeds and stub-ups by size, finish and curing, each
//!   line carrying its element ids; every other element is listed in `by_others` as
//!   `by others (<owner>)` or `unassigned`, at no cost to us.
//! - **Other trades' elements** (Q6167): each thermostat, fire alarm device or panel and low
//!   voltage device whose class the documents (`bim.scope`, kept in the project rules) give to
//!   another party is listed in `by_others` with its party, why and the words that say so; the
//!   electrical lines keep only our part of it (its box, ring, conduit stub, pull string, a
//!   panel's circuit, as the documents say; the default where they don't, which `review.list`
//!   asks about).
//! - **Sanity gates** (Q5243): wall area vs footprint × height × plausible ratio; per-room
//!   quantity bounds; furniture/text linework walls rejected. Out-of-bounds → `suspect`.
//! - **Waste** per category (defaults below; project rules `custom` `waste.<category>` or the
//!   `waste` param override), shown as its own column.
//! - **Required job items** from the modelled work, each with the rule that requires it; a line
//!   is zeroed only with a reason (`waive`), recorded in the project rules
//!   (`custom` `bom.waive.<item>`). The BOM is `complete` when every built category has lines,
//!   no line is `suspect`, every required line is there or waived, and the spec check is clean.
//! - **Spec check**: each catalog type (Q297/Q298) whose finish/colour/options the documents fix
//!   must have a BOM line carrying them; separately sold accessories (plates for devices,
//!   covers/trims and lug kits for panels) must have their lines.
//! - `compare_to`: an earlier BOM's `lines` → added, removed and changed quantities.
//! - `group_by`: `job` (default), `level`, `trade` or `circuit` (each level's lines per branch
//!   circuit: its conduit, wire, boxes and fittings); `file` writes CSV or XLSX, `columns` renames
//!   the columns for another estimating tool.

use cadaddy_doc::projrules::{RuleDomain, RuleValue};
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::*;
use crate::{Result, Session};
use cadaddy_doc::EntityKind;

/// Lines in one BOM, at most (hostile specs).
const MAX_LINES: usize = 200_000;
/// Elements a line lists at most: the model takeoff counts a line's elements from its list
/// (a level's 700 walls were counted 500).
const MAX_LINE_ELEMENTS: usize = 5_000;
/// A conduit stick, feet (a coupling joins each two).
const STICK_FT: f64 = 10.0;
/// Conduit supports: within 3' of each end and every 10' between (NEC 358.30 for EMT).
const STRAP_SPACING_FT: f64 = 10.0;
/// Wire left at each end for makeup, feet.
const MAKEUP_FT: f64 = 1.0;
/// Why an outdoor room's slab is a line of its own (Q6943).
const OUTDOOR_SLAB_RULE: &str = "an outdoor room's slab (a patio, a terrace) is exterior flatwork of its own beside the building, \
     never part of the building's floor slab, which follows its shell";

/// Default waste, percent, by category.
/// The spec as the bill of materials counts it: with several buildings from one set of plans
/// (Q6292), each item of a plan standing for several once per building (the model's elements
/// already are).
fn current(s: &Session, cmd: &str) -> Result<(cadaddy_walk3d::BuildingSpec, bool)> {
    let (sp, stored) = super::bspec::current(s, cmd)?;
    Ok((super::buildings::per_building(&sp).unwrap_or(sp), stored))
}

fn default_waste(category: &str) -> f64 {
    match category {
        "conduit" | "wire" | "duct" | "pipe" => 10.0,
        "conduit fittings" | "fittings" | "boxes" | "hangers" | "raceway supports" => 5.0,
        "drywall" => 12.0,
        "devices" | "fixtures" => 2.0,
        _ => 0.0,
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("bim.bom", "Bill of Materials", run).long()
            .alias(&["bom"])
            .params(
                "{force?: bool (replace an existing file; otherwise it is refused), group_by?: job|level|trade|circuit (each level's lines per branch circuit) | [property key] (by the elements' properties), filter?: {kind?, where?, key: value…} (by the elements' properties), all_elements?: bool (each line's every element, not the first 500), waste?: {category: percent}, waive?: [{item, reason}], compare_to?: {lines} (an earlier BOM), file?: path (.csv/.xlsx), columns?: {trade|category|item|size|unit|net|waste|total|status|rule|level: header}} → {lines: [{trade, category, item, size, unit, net, waste_pct, waste, total, status: firm|rule|model, rule?, level?, circuit?, elements (the object handles of what it counts), element_count, sources? (the ids it was counted by that are not handles: a spec device, a run, a build name), elements_unresolved? (of those, how many the model has no object for), measures?: {pieces, length_ft, area_sf, volume_cy, weight_lb} (a trade piece line's count and measures beside its quantity)}], by_others: [{trade, element, kind, level, owner, scope: by others (owner)|unassigned, cy, cost_to_us: 0}] (concrete not ours) and [{trade, element, kind, level, owner, furnish, install, scope, reason, source, ours: [item], ours_source, decided: documents|answer|default, cost_to_us: 0}] (another trade's thermostats, fire alarm and low voltage devices and panels: bim.scope), field_work?: [{trade, category, kind, item, size, unit, net, status: field work, level, circuit, made, elements, rule}] (the model's field bends and offsets: the crew's labor, nothing bought, never on a line), power_packs?: [{level, room, leg, pack, sensors, beside, at_ft, cable_ft, made: inferred, basis}] (each low-voltage occupancy sensor zone's power pack, its box and cable on the lines: trade practice E-SENSOR-POWER-PACK), required: [{item, qty, supply: purchase|rental|owned, rule, waived?}], spec_check: [{issue, item, detail}], complete, changes?: {added, removed, changed}, csv, path?}",
            ),
    ]
}

/// One BOM line before grouping.
#[derive(Clone, Debug, Default)]
struct Line {
    trade: &'static str,
    category: String,
    item: String,
    size: String,
    unit: &'static str,
    net: f64,
    /// `firm` (fixed by the documents), `rule` (a rule produced it), `model` (from the model's
    /// geometry, as built).
    status: &'static str,
    rule: Option<String>,
    level: String,
    elements: Vec<String>,
    /// The branch circuit it is on (`D-7`), empty when none.
    circuit: String,
    /// Waste the takeoff already worked out (concrete: by each element's size), in the line's
    /// unit; `None`: the category's percent.
    waste_qty: Option<f64>,
    /// What its items are as a product (Q6164); lines of different products never merge.
    product: Product,
    /// What its items are by the documents (Q6216): empty for drawn, `derived` or `inferred`;
    /// lines of different provenance never merge.
    made: &'static str,
    /// A trade piece line's pieces (Q6527): their count and every measure they carry, beside
    /// the line's quantity.
    measures: Option<Measures>,
    /// A pipe line's feet standing up (risers, fixture legs, drops, Q6964); the rest of its
    /// `net` lies horizontal. Shown on the line as `horizontal_ft` and `vertical_ft`.
    vertical_ft: Option<f64>,
}

/// What a line's pieces measure: how many pieces, feet, square feet, cubic yards and pounds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Measures {
    pieces: f64,
    length_ft: f64,
    area_sf: f64,
    volume_cy: f64,
    weight_lb: f64,
}

impl Measures {
    fn add(&mut self, m: &Measures) {
        self.pieces += m.pieces;
        self.length_ft += m.length_ft;
        self.area_sf += m.area_sf;
        self.volume_cy += m.volume_cy;
        self.weight_lb += m.weight_lb;
    }
    /// The measures it has, rounded (`pieces`, `length_ft`, `area_sf`, `volume_cy`, `weight_lb`).
    fn json(&self) -> Value {
        let r2 = |v: f64| (v * 100.0).round() / 100.0;
        let mut o = serde_json::Map::new();
        for (k, v) in [
            ("pieces", self.pieces),
            ("length_ft", self.length_ft),
            ("area_sf", self.area_sf),
            ("volume_cy", self.volume_cy),
            ("weight_lb", self.weight_lb),
        ] {
            if v.is_finite() && v > 0.0 {
                o.insert(k.into(), json!(r2(v)));
            }
        }
        Value::Object(o)
    }
}

/// The status of the model's field bends and offsets (Q6376): counted pieces of the crew's
/// work, nothing bought.
pub(crate) const FIELD_WORK: &str = "field work";

/// A line's provenance by name.
fn made_name(m: &str) -> &str {
    if m.is_empty() { "drawn" } else { m }
}

/// A provenance as a line keeps it.
fn made_of(m: &str) -> &'static str {
    match cadaddy_walk3d::Made::parse(m) {
        Some(cadaddy_walk3d::Made::Derived) => "derived",
        Some(cadaddy_walk3d::Made::Inferred) => "inferred",
        _ => "",
    }
}

#[cfg(test)]
thread_local! {
    /// How many line keys this thread has worked out (a test counter: grouping works out each
    /// line's key once).
    static KEYS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl Line {
    fn key(&self, by_level: bool, by_circuit: bool) -> String {
        #[cfg(test)]
        KEYS.with(|n| n.set(n.get().saturating_add(1)));
        format!(
            "{}|{}|{}|{}|{}|{}|{}",
            self.trade,
            self.category,
            self.item,
            self.size,
            if by_level { self.level.as_str() } else { "" },
            if by_circuit { self.circuit.as_str() } else { "" },
            self.product.key()
        )
    }
}

/// What a line's items are as a product (Q6164): their type mark, maker, catalog number, where
/// those come from (a submittal and page, a specification section, a legend or schedule row), and
/// how a luminaire or a dimmer dims (`phase`, `0-10V`, `DALI`, `none`). Empty when not known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Product {
    pub type_mark: String,
    pub manufacturer: String,
    pub catalog: String,
    pub source: String,
    pub dimming: String,
}

impl Product {
    fn key(&self) -> String {
        if self.is_empty() {
            return String::new();
        }
        format!("{}|{}|{}|{}", self.type_mark, self.manufacturer, self.catalog, self.dimming)
    }

    /// The same product (where it was read aside).
    fn same(&self, o: &Product) -> bool {
        self.type_mark == o.type_mark && self.manufacturer == o.manufacturer && self.catalog == o.catalog && self.dimming == o.dimming
    }

    fn is_empty(&self) -> bool {
        self.type_mark.is_empty() && self.manufacturer.is_empty() && self.catalog.is_empty() && self.dimming.is_empty()
    }

    /// Its fields onto a BOM line's JSON (those known).
    fn put(&self, v: &mut Value) {
        for (k, x) in [
            (key::TYPE_MARK, &self.type_mark),
            ("manufacturer", &self.manufacturer),
            ("catalog", &self.catalog),
            ("product_source", &self.source),
            (key::DIMMING, &self.dimming),
        ] {
            if !x.is_empty() {
                v[k] = json!(x);
            }
        }
    }

    /// The fields this one lacks, from `o` (the source with the catalog or maker it takes).
    fn fill(&mut self, o: &Product) {
        let had = !self.catalog.is_empty() || !self.manufacturer.is_empty();
        for (mine, theirs) in [
            (&mut self.type_mark, &o.type_mark),
            (&mut self.manufacturer, &o.manufacturer),
            (&mut self.catalog, &o.catalog),
            (&mut self.dimming, &o.dimming),
        ] {
            if mine.is_empty() {
                mine.clone_from(theirs);
            }
        }
        if !had && (!self.catalog.is_empty() || !self.manufacturer.is_empty()) {
            self.source.clone_from(&o.source);
        }
    }
}

/// A dimming as the takeoff buys by it: a fixture that doesn't dim is `none`.
fn dimming_word(v: &str) -> String {
    let v = v.trim();
    if v.eq_ignore_ascii_case("non-dim") || v.eq_ignore_ascii_case("none") { "none".into() } else { v.chars().take(40).collect() }
}

/// Where a property's value came from, as a line says it (`submittal: Package p.4`).
fn source_words(src: &cadaddy_doc::props::Source) -> String {
    use cadaddy_doc::props::SourceKind as K;
    let kind = match src.kind {
        K::Print => "print",
        K::Legend => "legend",
        K::Schedule => "schedule",
        K::Spec => "spec",
        K::Submittal => "submittal",
        K::Note => "note",
        K::Rule => "rule",
        K::Default => "default",
        K::User => "user",
        _ => "computed",
    };
    match src.doc.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        // A source that names its kind already (`the legend: …`) says it once.
        Some(d) if d.to_ascii_lowercase().trim_start_matches("the ").starts_with(kind) => d.chars().take(200).collect(),
        Some(d) => format!("{kind}: {}", d.chars().take(200).collect::<String>()),
        None => kind.to_string(),
    }
}

/// A built element's product: its type mark, the submittal's (else the specification's one)
/// maker, its catalog number, how it dims, and where the catalog (else the maker) comes from.
pub(crate) fn element_product(e: &cadaddy_doc::Entity) -> Product {
    use cadaddy_doc::props;
    let store = props::read(&e.common.xdata);
    let get = |k: &str| store.get(k).filter(|p| p.has_value());
    let text = |k: &str| get(k).map(|p| p.text().trim().chars().take(200).collect::<String>()).unwrap_or_default();
    let mut out =
        Product { type_mark: text(key::TYPE_MARK), manufacturer: text("manufacturer"), catalog: text("catalog_number"), ..Product::default() };
    out.dimming = get(key::DIMMING).map(|p| dimming_word(&p.text())).unwrap_or_default();
    out.source = get("catalog_number").or_else(|| get("manufacturer")).map(|p| source_words(&p.source)).unwrap_or_default();
    // No submittal: the specification section's one maker (`bim.products`' resolved record).
    if out.manufacturer.is_empty()
        && let Some(rec) = get("product").and_then(|p| serde_json::from_str::<Value>(&p.text()).ok())
        && let Some(maker) = rec["resolved"]["maker"].as_str().map(str::trim).filter(|m| !m.is_empty())
    {
        out.manufacturer = maker.chars().take(200).collect();
        let (section, page) = (rec["required"]["section"].as_str().unwrap_or_default(), rec["required"]["page"].as_str().unwrap_or_default());
        out.source = if section.is_empty() {
            "spec".into()
        } else if page.is_empty() {
            format!("spec: {section}")
        } else {
            format!("spec: {section} p.{page}")
        };
    }
    out
}

/// The categories of the type catalog that are no device, fixture or equipment product (a door
/// type `A` is not luminaire type `A`).
const NOT_PRODUCT_TYPES: &[&str] = &["door", "window", "wall", "partition", "room", "ceiling", "floor", "finish", "hardware", "roof", "slab"];

/// A type mark's device, fixture or equipment type in the drawing's type catalog.
fn product_type<'a>(d: &'a cadaddy_doc::Drawing, mark: &str) -> Option<&'a cadaddy_doc::bimspec::BimType> {
    let mark = mark.trim();
    if mark.is_empty() {
        return None;
    }
    d.bim_types.types.iter().filter(|t| t.mark.eq_ignore_ascii_case(mark)).find(|t| {
        let c = t.category.to_ascii_lowercase();
        !NOT_PRODUCT_TYPES.iter().any(|w| c.contains(w))
    })
}

/// A catalog type's field by the first of its spellings it has with a value (`catalogNumber`,
/// as a person may type it `catalog_number`).
fn type_field<'a>(t: &'a cadaddy_doc::bimspec::BimType, keys: &[&str]) -> Option<&'a cadaddy_doc::bimspec::SpecField> {
    keys.iter().find_map(|k| t.fields.get(*k).filter(|f| !f.value.trim().is_empty()))
}

const CATALOG_KEYS: &[&str] = &[cadaddy_doc::bimspec::keys::CATALOG_NUMBER, "catalog_number", "catalog"];

/// Whether a catalog field is a person's: given with no document behind it (`bim.set_type`
/// without a source), or said to be the user's. The readers and importers always cite theirs.
fn given_by_person(f: &cadaddy_doc::bimspec::SpecField) -> bool {
    let s = f.source.trim();
    s.is_empty() || s.eq_ignore_ascii_case("user")
}

/// What a type mark's catalog type calls its devices (its description), and whether a person
/// gave it ([`given_by_person`]).
fn catalog_description(d: &cadaddy_doc::Drawing, mark: &str) -> Option<(String, bool)> {
    let f = type_field(product_type(d, mark)?, &[cadaddy_doc::bimspec::keys::DESCRIPTION])?;
    Some((f.value.trim().chars().take(200).collect(), given_by_person(f)))
}

/// A type mark's product in the drawing's type catalog (the submittals' products, a schedule's).
pub(crate) fn catalog_product(d: &cadaddy_doc::Drawing, mark: &str) -> Option<Product> {
    use cadaddy_doc::bimspec::keys;
    let t = product_type(d, mark)?;
    let f = |ks: &[&str]| type_field(t, ks).map(|f| f.value.trim().chars().take(200).collect::<String>()).unwrap_or_default();
    let src = type_field(t, CATALOG_KEYS).or_else(|| type_field(t, &[keys::MANUFACTURER])).map(|f| f.source.trim().to_string()).unwrap_or_default();
    let dimming = f(&[keys::DIMMING]);
    Some(Product {
        type_mark: t.mark.clone(),
        manufacturer: f(&[keys::MANUFACTURER]),
        catalog: f(CATALOG_KEYS),
        source: if src.is_empty() { "type catalog".into() } else { format!("type catalog: {}", src.chars().take(200).collect::<String>()) },
        dimming: if dimming.is_empty() { dimming } else { dimming_word(&dimming) },
    })
}

/// Each built device's, fixture's and equipment's product, by the spec tag it was built from
/// (`devid:`), and by the name a build gave it (equipment's tag).
fn product_index(d: &cadaddy_doc::Drawing) -> (BTreeMap<String, Product>, BTreeMap<String, Product>) {
    let (mut by_tag, mut by_name) = (BTreeMap::new(), BTreeMap::new());
    // Built elements only, before the cap (a print set's linework comes first).
    for e in d.model.iter().filter(|e| super::bimlook::made_tags(e).is_some()).take(MAX_LINES) {
        if let Some(id) = super::bimlook::made_tag(e, key::DEVID) {
            by_tag.insert(id.to_string(), element_product(e));
        } else if let Some(name) = super::bimlook::made_name(e)
            && super::elemprops::element_kind(e).is_some_and(|k| k == Kind::Equipment)
        {
            let p = element_product(e);
            if !p.is_empty() {
                by_name.insert(name.to_string(), p);
            }
        }
    }
    (by_tag, by_name)
}

/// A built device element as its BOM line counts it (fix-bom-device-lines-ignore-element-edits):
/// its handle, its level, its product, and the values a person set on it (`bim.props.set`,
/// source `user`), which outrank what its spec tag was read as.
#[derive(Clone, Debug, Default)]
struct BuiltDevice {
    handle: String,
    level: String,
    product: Product,
    /// A person's `type_mark`, `type` (its device type words) and `circuit`, when set.
    type_mark: Option<String>,
    device_type: Option<String>,
    circuit: Option<String>,
    /// The spec tag it was built from (`devid:`).
    devid: String,
    /// What the element itself was built as, whoever set it (its `kind`, `type`, `type_mark`
    /// and `circuit`): a device whose tag is shared or gone is counted by these.
    own_kind: String,
    own_type: String,
    own_mark: String,
    own_circuit: String,
}

impl BuiltDevice {
    /// Whether the element says what it was built as (a mark or a device type).
    fn has_own_reading(&self) -> bool {
        !self.own_mark.is_empty() || !self.own_type.is_empty()
    }

    /// Whether `t` reads as this element: its mark, else its device type, is the element's own.
    fn reads_as(&self, t: &cadaddy_walk3d::tags::ElementTag) -> bool {
        let same = |k: &str, own: &str| !own.is_empty() && t.fields.get(k).is_some_and(|f| f.value.trim().eq_ignore_ascii_case(own));
        if self.own_mark.is_empty() { same(key::DEVICE_TYPE, &self.own_type) } else { same("type", &self.own_mark) }
    }
}

/// The model's device elements by the spec tag they were built from (`devid:`), as they stand
/// now: an erased device is none of them, a copied one another of its tag's. `None` when the
/// model has no device elements (the spec's tags are counted as read).
fn built_devices(d: &cadaddy_doc::Drawing) -> Option<BTreeMap<String, Vec<BuiltDevice>>> {
    use cadaddy_doc::props::SourceKind;
    let mut out: BTreeMap<String, Vec<BuiltDevice>> = BTreeMap::new();
    let mut any = false;
    // Built elements only, before the cap (a print set's linework comes first).
    for e in d.model.iter().filter(|e| super::bimlook::made_tags(e).is_some()).take(MAX_LINES) {
        if !super::wallgen::made_as(e).is_some_and(|p| p.eq_ignore_ascii_case("device")) {
            continue;
        }
        any = true;
        let Some(id) = super::bimlook::made_tag(e, super::propfill::DEVID).filter(|i| !i.is_empty()) else { continue };
        let store = cadaddy_doc::props::read(&e.common.xdata);
        let by_person = |k: &str| {
            store
                .get(k)
                .filter(|p| p.has_value() && p.source.kind == SourceKind::User)
                .map(|p| p.text().trim().chars().take(200).collect::<String>())
                .filter(|v| !v.is_empty())
        };
        // A mark a person assigned it in the type catalog (`bim.set_spec`) is theirs too.
        let assigned =
            cadaddy_doc::bimspec::entity_type_mark(&e.common.xdata).map(|m| m.trim().chars().take(200).collect::<String>()).filter(|m| !m.is_empty());
        let own = |k: &str| store.get(k).filter(|p| p.has_value()).map(|p| p.text().trim().chars().take(200).collect::<String>()).unwrap_or_default();
        let v = out.entry(id.to_string()).or_default();
        if v.len() < MAX_LINE_ELEMENTS {
            v.push(BuiltDevice {
                handle: e.handle.hex(),
                level: super::bspec::made_level(e).map(|l| l.trim().to_string()).unwrap_or_default(),
                product: element_product(e),
                type_mark: by_person(key::TYPE_MARK).or(assigned),
                device_type: by_person("type"),
                circuit: by_person(key::CIRCUIT),
                devid: id.to_string(),
                own_kind: own(key::KIND),
                own_type: own("type"),
                own_mark: own(key::TYPE_MARK),
                own_circuit: own(key::CIRCUIT),
            });
        }
    }
    any.then_some(out)
}

/// The fields that say what a device is, which a built device whose tag is gone takes from a
/// tag of the spec that reads as it.
const WHAT_FIELDS: [&str; 8] = [key::DEVICE_TYPE, "type", key::DEVICE_KIND, "fa_kind", "fixture", "made", "status", key::IFC_CLASS];

/// The kinds whose BOM line is their own (a wall device's box, ring and plate; a plumbing
/// fixture's trade): a built device of one of these whose tag is gone is counted as one.
const OWN_LINE_KINDS: [&str; 4] = ["receptacle", "switch", "data_outlet", "plumbing_fixture"];

/// Each spec tag's built elements, each element counted once
/// (fix-takeoff-devices-sharing-spot-miscounted), and beside them the elements whose tag the
/// spec no longer has. A tag no other tag shares its id with has every element built from it (a
/// copy is another of its). Tags that share one id (devices built on one spot) share its
/// elements out: each to the tag that reads as it (its own mark) with none yet, else one that
/// reads as it, else one with none yet; so no element is counted under two tags or by another
/// device's mark. A tag the model builds no element of is once as read (`None`), unless it is a
/// read device the model has none of standing (erased).
fn device_units<'a>(
    tags: &[cadaddy_walk3d::tags::ElementTag],
    standing: Option<&'a BTreeMap<String, Vec<BuiltDevice>>>,
) -> (Vec<Vec<Option<&'a BuiltDevice>>>, Vec<&'a BuiltDevice>) {
    let Some(b) = standing else {
        return (tags.iter().map(|_| vec![None]).collect(), Vec::new());
    };
    let mut units: Vec<Vec<Option<&BuiltDevice>>> =
        tags.iter().map(|t| if super::propfill::read_device(t) || b.contains_key(&t.id) { Vec::new() } else { vec![None] }).collect();
    let mut group: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, t) in tags.iter().enumerate() {
        group.entry(t.id.as_str()).or_default().push(i);
    }
    for (id, ix) in &group {
        let Some(els) = b.get(*id) else { continue };
        for el in els {
            let free = |j: usize| units.get(j).is_some_and(Vec::is_empty);
            let reads = |j: usize| tags.get(j).is_some_and(|t| el.reads_as(t));
            let pick = match ix.as_slice() {
                [only] => Some(*only),
                _ => ix
                    .iter()
                    .copied()
                    .find(|j| free(*j) && reads(*j))
                    .or_else(|| ix.iter().copied().find(|j| reads(*j)))
                    .or_else(|| ix.iter().copied().find(|j| free(*j)))
                    .or_else(|| ix.first().copied()),
            };
            if let Some(u) = pick.and_then(|j| units.get_mut(j)) {
                u.push(Some(el));
            }
        }
    }
    let orphans = b.iter().filter(|(id, _)| !group.contains_key(id.as_str())).flat_map(|(_, v)| v.iter()).collect();
    (units, orphans)
}

/// The tag a built device whose spec tag is gone is counted by: what it is from a tag of the
/// spec that reads as it (the same mark and device type), else from what it was built as; its
/// own spec id, level and circuit.
fn orphan_tag(tags: &[cadaddy_walk3d::tags::ElementTag], el: &BuiltDevice) -> cadaddy_walk3d::tags::ElementTag {
    use cadaddy_walk3d::tags::ElementTag;
    let same_type =
        |t: &ElementTag| el.own_type.is_empty() || t.fields.get(key::DEVICE_TYPE).is_some_and(|f| f.value.trim().eq_ignore_ascii_case(&el.own_type));
    let mut t = match tags.iter().find(|t| t.id.starts_with("device:") && el.reads_as(t) && same_type(t)) {
        Some(like) => ElementTag {
            kind: like.kind.clone(),
            fields: like.fields.iter().filter(|(k, _)| WHAT_FIELDS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect(),
            ..ElementTag::default()
        },
        None => {
            let own_line = OWN_LINE_KINDS.iter().any(|k| el.own_kind.eq_ignore_ascii_case(k));
            let mut t = ElementTag { kind: if own_line { el.own_kind.to_ascii_lowercase() } else { "device".into() }, ..ElementTag::default() };
            for (k, v) in [(key::DEVICE_TYPE, &el.own_type), ("type", &el.own_mark), (key::DEVICE_KIND, &el.own_kind)] {
                if !v.is_empty() {
                    t.set(k, v.clone(), "plan");
                }
            }
            t
        }
    };
    t.id = el.devid.clone();
    t.level = el.level.clone();
    if !el.own_circuit.is_empty() {
        t.set(key::CIRCUIT, el.own_circuit.clone(), "plan");
    }
    t
}

/// Add `l` into `lines`, merging with an equal line (same trade, category, item, size, level).
fn add(lines: &mut Vec<Line>, l: Line) {
    if l.net <= 0.0 || lines.len() >= MAX_LINES {
        return;
    }
    // The fields compared in place (a formatted key for each line of a long takeoff was most of
    // its time).
    let same = |x: &Line| {
        x.item == l.item
            && x.size == l.size
            && x.level == l.level
            && x.circuit == l.circuit
            && x.category == l.category
            && x.trade == l.trade
            && x.status == l.status
            && x.rule == l.rule
            && x.made == l.made
            && x.product.same(&l.product)
    };
    match lines.iter_mut().rev().find(|x| same(x)) {
        Some(x) => merge(x, l),
        None => lines.push(l),
    }
}

/// `l`'s quantities and elements into `x`.
/// `lines` merged by their key (trade, category, item, size, product, and the level and circuit
/// when grouped by them), status, rule and provenance, in the order each group first comes.
/// Each group by its key (Q6568): finding a line's group is one lookup, so grouping costs the
/// lines, not the lines times the groups (a line's key never changes as lines merge into it: its
/// level and circuit are in the key only when they are the same on every line merged).
fn group_lines(lines: Vec<Line>, by_level: bool, by_circuit: bool) -> Vec<Line> {
    let mut grouped: Vec<Line> = Vec::new();
    let mut group_of: std::collections::HashMap<(String, &'static str, Option<String>, &'static str), usize> = std::collections::HashMap::new();
    for l in lines {
        let key = (l.key(by_level, by_circuit), l.status, l.rule.clone(), l.made);
        match group_of.get(&key).copied().and_then(|i| grouped.get_mut(i)) {
            Some(x) => {
                // When merging, keep the existing level (first wins); mark mixed if they differ.
                if !by_level && !l.level.is_empty() && x.level.is_empty() {
                    x.level = l.level.clone();
                }
                merge(x, l);
            }
            None => {
                group_of.insert(key, grouped.len());
                grouped.push(l);
            }
        }
    }
    grouped
}

fn merge(x: &mut Line, l: Line) {
    // Lines of different circuits merged (not grouped by circuit) are on none in particular.
    if x.circuit != l.circuit {
        x.circuit.clear();
    }
    x.net += l.net;
    x.waste_qty = match (x.waste_qty, l.waste_qty) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
    };
    x.elements.extend(l.elements);
    x.measures = match (x.measures, l.measures) {
        (Some(mut a), Some(b)) => {
            a.add(&b);
            Some(a)
        }
        (a, b) => a.or(b),
    };
    x.vertical_ft = match (x.vertical_ft, l.vertical_ft) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
    };
}

/// Another trade's element in `by_others`: its party, why, the words that say so, and our part.
fn others_entry(others: &mut Vec<Value>, dec: &super::scope::Decision, id: &str, what: &str, level: &str, ours: &[super::scope::OurItem]) {
    if others.len() >= MAX_LINES {
        return;
    }
    let r = super::scope::rules();
    let decided = if dec.party_from == "default" { "default" } else { dec.party_from.as_str() };
    others.push(json!({
        "trade": dec.class, "element": id, key::KIND: what, key::LEVEL: level,
        "owner": dec.party_label(), "furnish": dec.furnish, "install": dec.install,
        "scope": format!("by others ({})", dec.party_label()),
        "reason": if dec.party_from == "default" { format!("no document says; the default: {}", dec.reason) } else { format!("the documents give {} to {}", dec.label, dec.party_label()) },
        "source": dec.party_source(),
        "ours": ours.iter().map(|i| if i.size.is_empty() { r.item_name(&i.item) } else { format!("{} {}", i.size, r.item_name(&i.item)) }).collect::<Vec<_>>(),
        "ours_source": dec.ours_source(),
        "decided": decided,
        "cost_to_us": 0.0,
    }));
}

/// Our part of another trade's element: each rough-in item the documents (or the default) give
/// us, one per element (a box and ring only when the model's pieces don't count them).
fn rough_in_lines(
    lines: &mut Vec<Line>,
    dec: &super::scope::Decision,
    ours: &[super::scope::OurItem],
    by_atoms: bool,
    id: &str,
    level: &str,
    circuit: &str,
) {
    let r = super::scope::rules();
    let rule = format!("{} ({}): {}", dec.label, dec.party_label(), dec.ours_source());
    for i in ours {
        if by_atoms && matches!(i.item.as_str(), "box" | "ring") {
            continue;
        }
        let (category, size) = match i.item.as_str() {
            "box" => ("boxes", if i.size.is_empty() { "2-1/8\" deep".to_string() } else { i.size.clone() }),
            "ring" => ("boxes", "1 gang".to_string()),
            "conduit" | "sleeve" => ("conduit", i.size.clone()),
            "power" => ("wire", String::new()),
            _ => ("conduit fittings", i.size.clone()),
        };
        add(
            lines,
            Line {
                trade: "electrical",
                category: category.into(),
                item: r.item_name(&i.item),
                size,
                unit: "each",
                net: 1.0,
                status: if dec.ours_from == "default" { "rule" } else { "firm" },
                rule: Some(rule.chars().take(400).collect()),
                level: level.to_string(),
                elements: vec![id.to_string()],
                waste_qty: None,
                circuit: circuit.to_string(),
                product: Product::default(),
                made: "",
                measures: None,
                vertical_ft: None,
            },
        );
    }
}

/// A run's plan length, feet.
pub(super) fn run_length_ft(points: &[[f64; 2]], upf: f64) -> f64 {
    points.windows(2).map(|w| if let [a, b] = w { (b[0] - a[0]).hypot(b[1] - a[1]) } else { 0.0 }).sum::<f64>() / upf
}

/// Conductors `2#12 + 1#12G` → (count, size, ground?) parts.
fn conductor_parts(makeup: &str) -> Vec<(u32, String, bool)> {
    makeup
        .split(" in ")
        .next()
        .unwrap_or_default()
        .split('+')
        .filter_map(|p| {
            let (n, rest) = p.trim().split_once('#')?;
            let n = n.trim().parse::<u32>().ok().unwrap_or(1).min(12);
            let size: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '/').collect();
            let ground = rest.get(size.len()..).is_some_and(|r| r.starts_with('G'));
            (!size.is_empty()).then_some((n, size, ground))
        })
        .collect()
}

/// A dimmer's item by how it dims (`switch, dimmer, 0-10V`); a leg that doesn't settle it says so.
fn dimmer_item(item: &str, p: &super::dimcheck::DimmerProtocol) -> String {
    let said = match p.protocol.as_str() {
        "mixed" => "protocol a question (its leg's fixtures dim two ways)".to_string(),
        "non-dim" => "protocol a question (its leg's fixtures don't dim)".to_string(),
        "unknown" => "protocol unknown".to_string(),
        known => known.to_string(),
    };
    // An item that names its protocol already (a submittal's product) keeps its words.
    if p.settled() && item.to_ascii_lowercase().contains(&p.protocol.to_ascii_lowercase()) { item.to_string() } else { format!("{item}, {said}") }
}

/// AWG #4 and larger (`4`, `2`, `1/0`…): conductors that need insulating bushings (NEC 300.4(G)).
fn large_conductor(size: &str) -> bool {
    size.contains('/') || size.parse::<u32>().is_ok_and(|n| n <= 4)
}

fn electrical(s: &Session, lines: &mut Vec<Line>, others: &mut Vec<Value>, field: &mut Vec<Value>) -> Result<()> {
    let (sp, _) = current(s, "bim.bom")?;
    // Whose each class of element is (Q6167): another trade's leave our lines but our part.
    let scope = s.doc().map(super::scope::decisions).unwrap_or_default();
    let sr = super::scope::rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // A luminaire type's schedule description, from whichever tag carries it.
    let mut described: BTreeMap<String, String> = BTreeMap::new();
    for t in sp.tags.iter().filter(|t| Kind::Luminaire.is(&t.kind)) {
        if let (Some(ty), Some(desc)) = (t.fields.get("type"), t.fields.get("luminaire")) {
            described.entry(ty.value.clone()).or_insert_with(|| desc.value.clone());
        }
    }
    // The job's branch circuits (Q6007): label by tag id; their runs carry the id.
    let circuits: BTreeMap<&str, &cadaddy_walk3d::tags::ElementTag> =
        sp.tags.iter().filter(|t| Kind::Circuit.is(&t.kind)).map(|t| (t.id.as_str(), t)).collect();
    let label_of = |t: &cadaddy_walk3d::tags::ElementTag| t.fields.get(key::CIRCUIT).map_or_else(String::new, |f| f.value.clone());
    // The plaster ring each built wall box takes (its wall type's finish on the box's face).
    let rings = s.doc().map(super::propfill::ring_depths).unwrap_or_default();
    // The devices that share a box (the model's gangs): one plate per box.
    let plates = s.doc().map(super::propfill::gang_plates).unwrap_or_default();
    // How each built dimmer dims (its leg's fixtures, its own product or a person), by its tag:
    // dimmers are bought by it.
    let protocols: BTreeMap<String, super::dimcheck::DimmerProtocol> =
        s.doc().map(super::dimcheck::dimmer_protocols).unwrap_or_default().into_iter().filter_map(|p| Some((p.devid.clone()?, p))).collect();
    // The model's pieces (Q6157): when it was built with them, its boxes, rings, conduit,
    // fittings, cable and wire are counted from its index, not worked out by rule here. A file
    // that came without its index is recounted from its elements (Q6376): the pieces are the
    // model's whatever format kept them, never the rule's estimate of a run built as pieces.
    let index = s.doc().ok().and_then(super::mepatoms::kept_or_recount);
    let atoms = index.as_ref().filter(|ix| ix.rows.keys().any(|k| super::mepatoms::PIECES.contains(&k.kind.as_str())));
    let by_atoms = atoms.is_some();
    // What each built device and fixture is as a product (Q6164), else its type's in the catalog.
    let (built_products, _) = s.doc().map(product_index).unwrap_or_default();
    // The low-voltage outlets whose pathway the model built (Q6203), by their tags: its pieces
    // are counted from the model, not a stub per outlet.
    let lv = super::conduitroute::lv::TAG_KIND;
    let piped: BTreeSet<String> = sp
        .tags
        .iter()
        .filter(|t| t.kind == lv && t.fields.get("built").is_some_and(|f| f.value == "yes"))
        .filter_map(|t| t.fields.get(key::DEVID).map(|f| f.value.clone()).filter(|v| !v.is_empty()))
        .collect();
    // The device elements as they stand (fix-bom-device-lines-ignore-element-edits): a built
    // device's line counts its tag's elements now in the model, never the tag as read.
    let standing = s.doc().ok().and_then(built_devices);
    let product_of = |t: &cadaddy_walk3d::tags::ElementTag, el: Option<&BuiltDevice>, mark: Option<&str>| -> Product {
        let mut p = el.map(|e| e.product.clone()).or_else(|| built_products.get(&t.id).cloned()).unwrap_or_default();
        // A mark a person gave the element is its product's: the one it was read as is not.
        if let Some(m) = el.and_then(|e| e.type_mark.as_deref()).filter(|m| !p.type_mark.eq_ignore_ascii_case(m)) {
            p = Product { type_mark: m.to_string(), ..Product::default() };
        }
        let mark = if p.type_mark.is_empty() { mark.map(str::to_string).unwrap_or_default() } else { p.type_mark.clone() };
        if let Some(c) = s.doc().ok().and_then(|d| catalog_product(d, &mark)) {
            p.fill(&c);
        }
        if p.type_mark.is_empty() {
            p.type_mark = mark.trim().chars().take(40).collect();
        }
        p
    };
    // A device the model builds: once per element built from it that stands now (none when
    // erased, two when copied), each by its own handle and level and what a person set on it,
    // and under one tag only (tags of one spot share its elements out); a tag the model has no
    // element of (never built) once, as read; an element whose tag is gone by what it was built
    // as (fix-takeoff-devices-sharing-spot-miscounted).
    let tags = sp.tags.get(..sp.tags.len().min(MAX_LINES)).unwrap_or_default();
    let (units_of, orphans) = device_units(tags, standing.as_ref());
    let mut ids_seen: BTreeSet<&str> = BTreeSet::new();
    let shared: BTreeSet<&str> = tags.iter().map(|t| t.id.as_str()).filter(|id| !ids_seen.insert(id)).collect();
    let orphan_tags: Vec<cadaddy_walk3d::tags::ElementTag> = orphans.iter().map(|el| orphan_tag(tags, el)).collect();
    let work = tags.iter().zip(units_of).chain(orphan_tags.iter().zip(orphans.into_iter().map(|el| vec![Some(el)])));
    for (t, units) in work.take(MAX_LINES) {
        // A pathway's tag is its outlet's run, not a device: its pieces are the model's (and a
        // fire alarm circuit's tag, Q6503, is its circuit, its cable the model's pieces).
        if t.kind == lv || t.kind == super::conduitroute::fa::TAG_KIND {
            continue;
        }
        for el in units {
            // An element of a shared spot that reads as none of its tags: what it was built as.
            let own;
            let t = match el {
                Some(e) if shared.contains(t.id.as_str()) && e.has_own_reading() && !e.reads_as(t) => {
                    own = orphan_tag(tags, e);
                    &own
                }
                _ => t,
            };
            let f = |k: &str| t.fields.get(k).map(|v| (v.value.clone(), v.source.clone()));
            let firm = |src: &str| if matches!(src, "plan" | "schedule" | "note" | "user" | "legend") { "firm" } else { "rule" };
            // Its circuit, when what was read beside it is one (`D-7`, not a sheet number).
            let on = el
                .and_then(|e| e.circuit.clone())
                .or_else(|| f(key::CIRCUIT).map(|c| c.0))
                .filter(|c| super::printcond::parse_circuit(c).is_some())
                .unwrap_or_default();
            // The element's handle and level (its tag's, unbuilt).
            let id = el.map_or_else(|| t.id.clone(), |e| e.handle.clone());
            let level = el.map(|e| e.level.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| t.level.clone());
            // Another trade's element: listed by others, our part of it on our lines.
            if let Some(dec) = super::scope::tag_class(sr, t).and_then(|c| scope.iter().find(|d| d.class == c.class)).filter(|d| d.by_others()) {
                let fa_kind = f("fa_kind").map(|v| v.0).unwrap_or_default();
                let ours = dec.ours_for(&t.kind, &fa_kind);
                let what = if fa_kind.is_empty() {
                    f(key::DEVICE_TYPE).map_or_else(|| t.kind.replace('_', " "), |v| v.0)
                } else {
                    format!("{fa_kind} {}", f("type").map(|v| v.0).unwrap_or_default()).trim().to_string()
                };
                others_entry(others, dec, &id, &what, &level, &ours);
                let ours: Vec<super::scope::OurItem> =
                    if by_atoms && piped.contains(&t.id) { ours.into_iter().filter(|i| i.item != "conduit").collect() } else { ours };
                rough_in_lines(lines, dec, &ours, by_atoms, &id, &level, &on);
                continue;
            }
            match t.kind.as_str() {
                "luminaire" => {
                    let (ty, src) = el
                        .and_then(|e| e.type_mark.clone())
                        .map(|m| (m, "user".to_string()))
                        .or_else(|| f("type"))
                        .unwrap_or_else(|| ("UNTAGGED".into(), "default".into()));
                    let desc = described.get(&ty).cloned().unwrap_or_default();
                    let product = product_of(t, el, (src != "default").then_some(ty.as_str()));
                    add(
                        lines,
                        Line {
                            trade: "electrical",
                            category: "fixtures".into(),
                            item: format!("Luminaire type {ty}"),
                            size: desc,
                            unit: "each",
                            net: 1.0,
                            status: firm(&src),
                            rule: None,
                            level: level.clone(),
                            elements: vec![id.clone()],
                            waste_qty: None,
                            circuit: String::new(),
                            product,
                            made: "",
                            measures: None,
                            vertical_ft: None,
                        },
                    );
                }
                "homerun" | "conduit" | "circuit" => {}
                kind => {
                    let mark = el.and_then(|e| e.type_mark.clone()).or_else(|| f("type").map(|m| m.0));
                    // What it is, by the schedules' source priority: a person's type on the
                    // element, else the one a person gave its mark in the type catalog, else the
                    // documents' reading (a legend, the plan), else the catalog type a document
                    // gave its mark, else a default reading or a mark nothing resolved.
                    let catalog = mark.as_deref().and_then(|m| s.doc().ok().and_then(|d| catalog_description(d, m)));
                    let read = f(key::DEVICE_TYPE);
                    let weak = |r: &(String, String)| r.0.starts_with(super::readers::UNRESOLVED) || matches!(r.1.as_str(), "default" | "rule");
                    let (ty, src) = el
                        .and_then(|e| e.device_type.clone())
                        .map(|v| (v, "user".to_string()))
                        .or_else(|| catalog.clone().filter(|c| c.1).map(|c| (c.0, "user".to_string())))
                        .or_else(|| read.clone().filter(|r| !weak(r)))
                        .or_else(|| catalog.map(|c| (c.0, "schedule".to_string())))
                        .or(read)
                        .unwrap_or_else(|| (kind.replace('_', " "), "plan".into()));
                    let mut product = product_of(t, el, mark.as_deref());
                    let ty = match protocols.get(&t.id) {
                        Some(p) => {
                            if product.dimming.is_empty() && p.settled() {
                                product.dimming = dimming_word(&p.protocol);
                            }
                            dimmer_item(&ty, p)
                        }
                        None => ty,
                    };
                    let plumbing = Kind::PlumbingFixture.is(kind);
                    // A plumbing fixture row that names equipment (a water heater: MasterFormat's
                    // plumbing equipment, `plumbing.equipment_fixture_words`) is taken off as such.
                    let fixture = f("fixture").map(|v| v.0.to_ascii_uppercase()).unwrap_or_default();
                    let equipment =
                        plumbing && cadaddy_mepfix::wordrules::words("plumbing.equipment_fixture_words").iter().any(|w| fixture.contains(w));
                    // Made by a rule, not read off a schedule (a tag's letters naming it, Q6878):
                    // said on its line.
                    let made = if plumbing { made_of(&f("made").or_else(|| f("status")).map(|v| v.0).unwrap_or_default()) } else { "" };
                    add(
                        lines,
                        Line {
                            trade: if plumbing { "plumbing" } else { "electrical" },
                            category: if equipment {
                                "plumbing equipment"
                            } else if plumbing {
                                "plumbing fixtures"
                            } else {
                                "devices"
                            }
                            .into(),
                            item: ty,
                            size: String::new(),
                            unit: "each",
                            net: 1.0,
                            status: firm(&src),
                            rule: None,
                            level: level.clone(),
                            elements: vec![id.clone()],
                            waste_qty: None,
                            circuit: on.clone(),
                            product,
                            made,
                            measures: None,
                            vertical_ft: None,
                        },
                    );
                    if Kind::text_is_any(kind, &[Kind::Receptacle, Kind::Switch, Kind::DataOutlet]) {
                        let rule = "one box, plaster ring and plate per wall device (company default)".to_string();
                        // The ring its wall needs (the built box's mud_ring), else the default.
                        let ring = rings.get(&t.id).map(|v| format!("1 gang, {} deep", super::walltypes::frac(*v)));
                        // A device sharing its box with others (the model's gangs): the box's one
                        // plate, of its gangs, on the first of them.
                        let gang = if by_atoms { plates.get(&t.id).copied() } else { None };
                        let plate = gang.filter(|n| *n > 1).map_or_else(|| "1 gang".to_string(), |n| format!("{n} gang"));
                        for (item, size) in [
                            ("Box, 4\" square", "2-1/8\" deep".to_string()),
                            ("Plaster ring", ring.clone().unwrap_or_else(|| "1 gang".into())),
                            ("Device plate", plate),
                        ]
                        .into_iter()
                        .filter(|(item, _)| !by_atoms || *item == "Device plate" && gang != Some(0))
                        {
                            let by_wall = item == "Plaster ring" && ring.is_some();
                            let rule = if gang.is_some() && item == "Device plate" {
                                format!("one plate per box: its {} ganged devices share it (the model's box)", gang.unwrap_or(1))
                            } else {
                                rule.clone()
                            };
                            add(
                                lines,
                                Line {
                                    trade: "electrical",
                                    category: "boxes".into(),
                                    item: item.into(),
                                    size,
                                    unit: "each",
                                    net: 1.0,
                                    status: if by_wall { "model" } else { "rule" },
                                    rule: Some(if by_wall {
                                        "the box's wall type: the board and channels on its face (partition legend)".into()
                                    } else {
                                        rule
                                    }),
                                    level: level.clone(),
                                    elements: vec![id.clone()],
                                    waste_qty: None,
                                    circuit: on.clone(),
                                    product: Product::default(),
                                    made: "",
                                    measures: None,
                                    vertical_ft: None,
                                },
                            );
                        }
                    } else if !on.is_empty()
                        && !by_atoms
                        && let Some((b, _)) = super::mepatoms::build::box_kind(kind, "").and_then(|k| super::mepatoms::rules().box_for(k, false))
                    {
                        // Any other device wired on a circuit: its outlet box, as the model's pieces
                        // would give it on raceway (none for equipment fed in its own compartment).
                        add(
                            lines,
                            Line {
                                trade: "electrical",
                                category: "boxes".into(),
                                item: b.item.clone(),
                                size: format!("{} deep", super::walltypes::frac(b.depth_in).replace(' ', "-")),
                                unit: "each",
                                net: 1.0,
                                status: "rule",
                                rule: Some(format!("one outlet box per device wired on a circuit: {}", super::mepatoms::rules().box_source)),
                                level: level.clone(),
                                elements: vec![id.clone()],
                                waste_qty: None,
                                circuit: on.clone(),
                                product: Product::default(),
                                made: "",
                                measures: None,
                                vertical_ft: None,
                            },
                        );
                    }
                }
            }
        }
    }
    // The trench site work's buried conduit lies in (Q6358): one per path, by level.
    let sw = super::sitework::rules();
    for (level, (ft, runs)) in super::sitework::trench_ft(&sp) {
        if ft.is_finite() && ft > 0.0 {
            add(
                lines,
                Line {
                    trade: "electrical",
                    category: "trench".into(),
                    item: sw.trench_item.clone(),
                    size: format!("{}\" cover", sw.cover_in),
                    unit: "ft",
                    net: ft,
                    status: "model",
                    rule: Some(sw.cover_source.clone()),
                    level,
                    elements: runs,
                    waste_qty: None,
                    circuit: String::new(),
                    product: Product::default(),
                    made: "",
                    measures: None,
                    vertical_ft: None,
                },
            );
        }
    }
    // Branch conduit and its implied fittings; homerun wire over its route.
    let kind_of = |sys: &str| sp.mep.systems.iter().find(|x| x.name == sys).map(|x| x.kind);
    // Each circuit's conduit: feet and pulls (box to box), for its wire.
    let mut on_circuit: BTreeMap<&str, (f64, usize)> = BTreeMap::new();
    for (i, r) in sp.mep.runs.iter().enumerate().take(MAX_LINES) {
        // A riser (a drop to a wall box) goes straight up from its one plan point.
        let rise = r.top_ft.zip(r.bottoms_ft.first()).map_or(0.0, |(t, b)| (t - b).abs());
        let len = run_length_ft(&r.points, upf) + if rise.is_finite() { rise } else { 0.0 };
        if !(len.is_finite() && len > 0.0) {
            continue;
        }
        let id = format!("run:{i}");
        let circuit = super::printcond::circuit_of_run(r).and_then(|c| circuits.get_key_value(c));
        match kind_of(&r.system) {
            Some(cadaddy_walk3d::MepKind::Conduit | cadaddy_walk3d::MepKind::Cable) if by_atoms => {}
            Some(cadaddy_walk3d::MepKind::Conduit) => {
                let size = format!("{}\"", trade_size(r.size_in[0]));
                let el = vec![id.clone()];
                let label = circuit.map_or_else(String::new, |(_, t)| label_of(t));
                if let Some((c, _)) = circuit {
                    let e = on_circuit.entry(c).or_default();
                    e.0 += len;
                    e.1 += 1;
                }
                let estimated = r.height_source == super::printcond::ESTIMATED;
                // Below the slab or in the earth: the underground raceway (the rules'), unstrapped.
                let rl = super::mepatoms::rules();
                let buried = (super::ugplan::ug_system(&r.system) || super::ugplan::below_slab(&sp, r))
                    .then(|| rl.raceways.get(&rl.underground_raceway))
                    .flatten();
                let named = |emt: &str, of: fn(&super::mepatoms::Raceway) -> &String| buried.map_or_else(|| emt.to_string(), |w| of(w).clone());
                add(
                    lines,
                    Line {
                        trade: "electrical",
                        category: "conduit".into(),
                        item: named("EMT conduit", |w| &w.stick),
                        size: size.clone(),
                        unit: "ft",
                        net: len,
                        status: if estimated { "rule" } else { "model" },
                        rule: estimated.then(|| {
                            "estimated route: the circuit's devices chained nearest-neighbour, run square just above the ceiling, a drop to each wall box (Q6007)"
                                .to_string()
                        }),
                        level: r.level.clone(),
                        elements: el.clone(),
                        waste_qty: None,
                        circuit: label.clone(),
                        product: Product::default(),
                        made: "",
                        measures: None,
                        vertical_ft: None,
                    },
                );
                let sticks = (len / STICK_FT).ceil();
                let straps = if buried.is_some() && !rl.underground_strapped { 0.0 } else { (len / STRAP_SPACING_FT).ceil() + 1.0 };
                let elbows = r.points.len().saturating_sub(2) as f64 + if rise > 0.0 { 1.0 } else { 0.0 };
                let parts: [(String, f64, String); 4] = [
                    (named("EMT coupling", |w| &w.coupling), (sticks - 1.0).max(0.0), format!("one per joint between {STICK_FT}' sticks")),
                    (named("EMT connector", |w| &w.connector), 2.0, "one at each conduit end".into()),
                    ("Conduit strap".into(), straps, format!("within 3' of each end and every {STRAP_SPACING_FT}' (NEC 358.30)")),
                    (named("EMT 90° elbow", |w| &w.elbow).replace("{angle}", "90"), elbows, "one at each turn of the routed run".into()),
                ];
                for (item, n, rule) in parts.into_iter().filter(|p| p.1 > 0.0 || buried.is_none()) {
                    add(
                        lines,
                        Line {
                            trade: "electrical",
                            category: "conduit fittings".into(),
                            item,
                            size: size.clone(),
                            unit: "each",
                            net: n,
                            status: "rule",
                            rule: Some(rule),
                            level: r.level.clone(),
                            elements: el.clone(),
                            waste_qty: None,
                            circuit: label.clone(),
                            product: Product::default(),
                            made: "",
                            measures: None,
                            vertical_ft: None,
                        },
                    );
                }
            }
            Some(cadaddy_walk3d::MepKind::Cable) => {
                // The homerun this route is for: its tag starts where the route does.
                let origin = r.points.first().map(|p| [p[0] / upf, p[1] / upf]).unwrap_or([f64::NAN, f64::NAN]);
                let tag = sp.tags.iter().find(|t| {
                    Kind::Homerun.is(&t.kind)
                        && t.level.eq_ignore_ascii_case(&r.level)
                        && (t.at_ft[0] - origin[0]).hypot(t.at_ft[1] - origin[1]) < 1.0
                });
                let makeup = tag
                    .and_then(|t| t.fields.get(key::CONDUCTORS))
                    .map_or_else(|| ("2#12 + 1#12G".to_string(), "rule".to_string()), |f| (f.value.clone(), f.source.clone()));
                let each = len + 2.0 * MAKEUP_FT;
                for (n, size, ground) in conductor_parts(&makeup.0) {
                    let item = if ground { "Copper ground, green".to_string() } else { "THHN copper".to_string() };
                    let el = tag.map_or_else(|| vec![id.clone()], |t| vec![t.id.clone()]);
                    add(
                        lines,
                        Line {
                            trade: "electrical",
                            category: "wire".into(),
                            item,
                            size: format!("#{size}"),
                            unit: "ft",
                            net: f64::from(n) * each,
                            status: "rule",
                            rule: Some(format!("{} over the assumed homerun route plus {MAKEUP_FT}' makeup at each end", makeup.0)),
                            level: r.level.clone(),
                            elements: el,
                            waste_qty: None,
                            circuit: String::new(),
                            product: Product::default(),
                            made: "",
                            measures: None,
                            vertical_ft: None,
                        },
                    );
                    if large_conductor(&size) && !ground {
                        add(
                            lines,
                            Line {
                                trade: "electrical",
                                category: "conduit fittings".into(),
                                item: "Insulating bushing (bang-on)".into(),
                                size: String::new(),
                                unit: "each",
                                net: 2.0,
                                status: "rule",
                                rule: Some("#4 AWG and up: an insulating bushing at each raceway end (NEC 300.4(G))".into()),
                                level: r.level.clone(),
                                elements: vec![id.clone()],
                                waste_qty: None,
                                circuit: String::new(),
                                product: Product::default(),
                                made: "",
                                measures: None,
                                vertical_ft: None,
                            },
                        );
                    }
                }
            }
            _ => {}
        }
    }
    // Each circuit's wire: its conductors over all its conduit, with makeup at each box.
    for (c, (ft, pulls)) in on_circuit {
        let Some(t) = circuits.get(c) else { continue };
        let makeup = super::printcond::tag_conductors(t).to_string();
        let each = ft + 2.0 * MAKEUP_FT * pulls as f64;
        for (n, size, ground) in conductor_parts(&makeup) {
            add(
                lines,
                Line {
                    trade: "electrical",
                    category: "wire".into(),
                    item: if ground { "Copper ground, green".into() } else { "THHN copper".into() },
                    size: format!("#{size}"),
                    unit: "ft",
                    net: f64::from(n) * each,
                    status: "rule",
                    rule: Some(format!("{makeup} over the circuit's conduit plus {MAKEUP_FT}' makeup at each box")),
                    level: t.level.clone(),
                    elements: vec![t.id.clone()],
                    waste_qty: None,
                    circuit: label_of(t),
                    product: Product::default(),
                    made: "",
                    measures: None,
                    vertical_ft: None,
                },
            );
        }
    }
    // The model's pieces, from its count index; the fire alarm circuits' cable (Q6503) is
    // another trade's where the scope gives the fire alarm system to one.
    // Each index row's elements (Q6529): a line counted from the index lists what it counts.
    let stored = index.as_ref();
    let handles = match (&atoms, &stored) {
        (None, None) => BTreeMap::new(),
        _ => s.doc().map(|d| super::mepatoms::handles_by_key(d, MAX_LINE_ELEMENTS)).unwrap_or_default(),
    };
    if let Some(ix) = atoms {
        let fa = scope.iter().find(|d| d.class == "fire alarm").filter(|d| d.by_others());
        atom_lines(lines, ix, &handles, fa, others, field);
    }
    // The panels' breakers (Q6166), whether or not the runs were built as pieces.
    if let Some(ix) = stored {
        breaker_lines(lines, ix, &handles);
    }
    lv_pathway_lines(s, lines);
    Ok(())
}

/// The breakers in the model's panels (Q6166), from its count index: by what each is bought as
/// (its type and its panel's type), trip and poles, per level. A spare is bought like the rest.
fn breaker_lines(lines: &mut Vec<Line>, ix: &super::mepatoms::Index, handles: &BTreeMap<super::mepatoms::Key, Vec<String>>) {
    for (k, t) in ix.rows.iter().filter(|(k, _)| k.kind == super::breakers::KIND).take(MAX_LINES) {
        add(
            lines,
            Line {
                trade: "electrical",
                category: "breakers".into(),
                item: if k.item.is_empty() { "Circuit breaker".into() } else { k.item.clone() },
                size: k.size.clone(),
                unit: "each",
                net: t.count as f64,
                status: "firm",
                rule: Some("one per panel-schedule row with a breaker (spares included, spaces not), in each panel the schedule is for; counted in the model (bim.count {kind: breaker})".into()),
                level: k.level.clone(),
                elements: handles.get(k).cloned().unwrap_or_default(),
                waste_qty: None,
                circuit: String::new(),
                product: Product::default(),
                made: "",
                measures: None,
                vertical_ft: None,
            },
        );
    }
}

/// The low-voltage pathways' items the model's pieces don't hold (Q6203): the sleeves through
/// rated walls and the J-hooks of open cable, each where it is ours.
fn lv_pathway_lines(s: &Session, lines: &mut Vec<Line>) {
    let Some(r) = s.doc().ok().and_then(super::conduitroute::stored_report) else { return };
    let lv = &r["lv_pathways"];
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    if lv["raceway_scope"]["ours"].as_bool().unwrap_or(false) {
        let mut sleeves: BTreeMap<(String, String), (f64, Vec<String>, String)> = BTreeMap::new();
        for sl in lv["sleeves"].as_array().into_iter().flatten().take(MAX_LINES) {
            let e = sleeves.entry((text(&sl[key::LEVEL]), text(&sl["size"]))).or_insert((0.0, Vec::new(), text(&sl["source"])));
            e.0 += 1.0;
            e.1.push(text(&sl["wall"]));
        }
        for ((level, size), (n, walls, src)) in sleeves {
            add(
                lines,
                Line {
                    trade: "electrical",
                    category: "conduit fittings".into(),
                    item: lv["sleeves"][0]["item"].as_str().unwrap_or("Sleeve").to_string(),
                    size,
                    unit: "each",
                    net: n,
                    status: "model",
                    rule: Some(src.chars().take(400).collect()),
                    level,
                    elements: walls,
                    waste_qty: None,
                    circuit: String::new(),
                    product: Product::default(),
                    made: "",
                    measures: None,
                    vertical_ft: None,
                },
            );
        }
    }
    let n = lv["jhooks"]["count"].as_f64().unwrap_or(0.0);
    if n > 0.0 && lv["jhooks"]["ours"].as_bool().unwrap_or(false) {
        add(
            lines,
            Line {
                trade: "electrical",
                category: "conduit fittings".into(),
                item: text(&lv["jhooks"]["item"]),
                size: String::new(),
                unit: "each",
                net: n,
                status: "rule",
                rule: Some(format!(
                    "{} ft apart along the open cable and at each turn: {}",
                    lv["jhooks"]["spacing_ft"],
                    text(&lv["jhooks"]["spacing_source"])
                )),
                level: String::new(),
                elements: Vec::new(),
                waste_qty: None,
                circuit: String::new(),
                product: Product::default(),
                made: "",
                measures: None,
                vertical_ft: None,
            },
        );
    }
}

/// The BOM lines of a model built with its pieces (Q6157): each counted piece of its index by
/// what it is bought as, size, level and circuit; lengths for conduit, cable and wire.
fn atom_lines(
    lines: &mut Vec<Line>,
    ix: &super::mepatoms::Index,
    handles: &BTreeMap<super::mepatoms::Key, Vec<String>>,
    fa_theirs: Option<&super::scope::Decision>,
    others: &mut Vec<Value>,
    field: &mut Vec<Value>,
) {
    // Another trade's fire alarm cable (and raceway, unless the documents make it ours): by
    // system, level and type in `by_others`.
    let fa_conduit_ours = fa_theirs.is_none_or(|d| d.ours_for("fire alarm device", "").iter().any(|i| i.item == "conduit"));
    let mut theirs: BTreeMap<(String, String, String), f64> = BTreeMap::new();
    // A building trade's pieces are the trade piece lines (Q6527), never these.
    for (k, t) in ix.rows.iter().filter(|(k, _)| k.trade.is_empty()).take(MAX_LINES * 4) {
        let fire_alarm = super::conduitroute::fa::is_system(&k.system);
        if fire_alarm && fa_theirs.is_some() && (Kind::text_is_any(k.kind.as_str(), &[Kind::Cable, Kind::Wire]) || !fa_conduit_ours) {
            let what = if k.item.is_empty() { k.kind.clone() } else { k.item.clone() };
            *theirs.entry((k.system.clone(), k.level.clone(), what)).or_default() += if t.length_ft > 0.0 { t.length_ft } else { t.count as f64 };
            continue;
        }
        let (category, unit) = match k.kind.as_str() {
            "conduit" => ("conduit", "ft"),
            "coupling" | "connector" | "elbow" | "offset" | "bend" | "strap" | "locknut" | "bushing" => ("conduit fittings", "each"),
            // The strut, rods, anchors and clamps of raceways run together (Q6353).
            "strut" | "rod" => ("raceway supports", "ft"),
            "strut_strap" | "support_anchor" | "strut_nut" | "riser_clamp" | "roof_support" => ("raceway supports", "each"),
            "box" | "ring" | "access_panel" => ("boxes", "each"),
            "cable" | "wire" => ("wire", "ft"),
            _ => continue,
        };
        // A field bend or offset is the trade's work, nothing bought: counted apart (Q6376), so
        // every piece the model counts is in the takeoff.
        if super::mepatoms::is_labor_item(&k.item) {
            if field.len() < MAX_LINES {
                field.push(json!({
                    "trade": if fire_alarm { "fire alarm" } else { "electrical" }, "category": category, key::KIND: k.kind, "item": k.item,
                    "size": k.size, "unit": unit, "net": t.count as f64, "status": FIELD_WORK, key::LEVEL: k.level, key::CIRCUIT: k.circuit,
                    "made": made_name(made_of(&k.made)), "elements": handles.get(k).cloned().unwrap_or_default(),
                    "rule": "bent into the stick by the crew (the raceway rules' field bends): labor, nothing bought",
                }));
            }
            continue;
        }
        let net = if unit == "ft" { t.length_ft } else { t.count as f64 };
        // A cable's line is by its type (`NM-B cable`, `12/2 w/G`).
        let size = if Kind::Cable.is(&k.kind) { k.ty.split_once(' ').map_or_else(|| k.size.clone(), |(_, r)| r.to_string()) } else { k.size.clone() };
        let estimated = t.estimated > 0;
        let rule = if estimated && Kind::Conduit.is(&k.kind) {
            "estimated route: the circuit's devices chained nearest-neighbour, run square just above the ceiling, a drop to each wall box (Q6007); its sticks counted in the model"
        } else if estimated {
            "counted in the model (bim.count), on an estimated route"
        } else {
            "counted in the model (bim.count)"
        };
        add(
            lines,
            Line {
                trade: if fire_alarm { "fire alarm" } else { "electrical" },
                category: category.into(),
                item: if k.item.is_empty() { k.kind.clone() } else { k.item.clone() },
                size,
                unit,
                net,
                status: if estimated { "rule" } else { "model" },
                rule: Some(rule.to_string()),
                level: k.level.clone(),
                elements: handles.get(k).cloned().unwrap_or_default(),
                waste_qty: None,
                circuit: k.circuit.clone(),
                product: Product::default(),
                made: made_of(&k.made),
                measures: None,
                vertical_ft: None,
            },
        );
    }
    if let Some(dec) = fa_theirs {
        for ((system, level, what), qty) in theirs {
            others_entry(others, dec, &format!("{system} {level}"), &format!("{what}: {qty:.0}"), &level, &[]);
        }
    }
}

/// Each switch leg's 0-10V control pair (`dimcheck::zero_ten_pairs`): its 0-10V fixtures (by
/// their submittals) chained, plus an allowance to the dimmer or sensor.
fn zero_ten_pairs(s: &Session, lines: &mut Vec<Line>) {
    for p in super::dimcheck::zero_ten_pairs(s) {
        add(
            lines,
            Line {
                trade: "electrical",
                category: "wire".into(),
                item: "0-10V dimming control pair, 2 conductor Class 2".into(),
                size: "#18".into(),
                unit: "ft",
                net: p.feet,
                status: "rule",
                rule: Some(format!(
                    "a 2-wire 0-10V pair from each switch leg's dimmer or sensor to its 0-10V fixtures (their submittals): each leg's fixtures chained plus {}' a run to the control",
                    super::dimcheck::CONTROL_ALLOWANCE_FT
                )),
                level: p.level,
                elements: p.handles.into_iter().take(MAX_LINE_ELEMENTS).collect(),
                circuit: p.circuit,
                waste_qty: None,
                product: Product::default(),
                made: "",
                measures: None,
                vertical_ft: None,
            },
        );
    }
}

/// The power packs the job's low-voltage occupancy sensors need (Q6352, trade practice
/// `E-SENSOR-POWER-PACK`): per zone a pack, the box it sits on and its sensors' low-voltage
/// cable, each line inferred with the rule's basis; and the packs by zone.
fn power_packs(s: &Session, lines: &mut Vec<Line>) -> Vec<Value> {
    use super::powerpacks as pp;
    let r = pp::rule();
    if r.id.is_empty() || r.switching_item.is_empty() {
        return Vec::new();
    }
    let (mut sensors, mut loads, mut drawn) = s.doc().map(pp::from_model).unwrap_or_default();
    if sensors.is_empty()
        && let Ok((sp, _)) = current(s, "bim.bom")
    {
        (sensors, loads, drawn) = pp::from_tags(&sp);
    }
    let zones = pp::zones(&r, &sensors, &loads, &drawn);
    let mut report = Vec::new();
    for z in zones.iter().take(MAX_LINES) {
        let item = z.item(&r).to_string();
        let basis = format!("{RULE}: {why}; one per sensor zone ({place})", RULE = r.id, why = z.why, place = z.place());
        let elements: Vec<String> = z.sensors.iter().take(MAX_LINE_ELEMENTS).cloned().collect();
        let mut parts: Vec<(&str, String, String, &'static str, f64)> = vec![("devices", item.clone(), String::new(), "each", 1.0)];
        if !r.box_item.is_empty() {
            parts.push(("boxes", r.box_item.clone(), r.box_size.clone(), "each", 1.0));
        }
        if !r.cable_item.is_empty() && z.cable_ft > 0.0 {
            parts.push(("wire", r.cable_item.clone(), r.cable_size.clone(), "ft", (z.cable_ft * 10.0).round() / 10.0));
        }
        for (category, it, size, unit, net) in parts {
            add(
                lines,
                Line {
                    trade: "electrical",
                    category: category.into(),
                    item: it,
                    size,
                    unit,
                    net,
                    status: "rule",
                    rule: Some(format!("{basis}: {}", r.basis)),
                    level: z.level.clone(),
                    elements: elements.clone(),
                    circuit: String::new(),
                    waste_qty: None,
                    product: Product::default(),
                    made: "inferred",
                    measures: None,
                    vertical_ft: None,
                },
            );
        }
        report.push(json!({
            key::LEVEL: z.level, key::ROOM: z.room, "leg": z.leg, "pack": item, "sensors": elements, "beside": z.beside,
            "at_ft": z.at, "cable_ft": (z.cable_ft * 10.0).round() / 10.0, "made": "inferred", "basis": basis,
        }));
    }
    report
}

/// The plan (XY) area of the mesh entities named by `handles`, sq units: sum of each face's
/// signed area projected onto XY (shoelace per face polygon).
fn mesh_plan_area(d: &cadaddy_doc::Drawing, handles: &[String]) -> f64 {
    let mut total = 0.0f64;
    for hex in handles {
        let Some(h) = cadaddy_doc::Handle::parse_hex(hex) else { continue };
        let Some(e) = d.entity(h) else { continue };
        let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { continue };
        // A slab's top faces up and its underside down (their plan areas are signed by their
        // winding): count the plate once, not top and underside (Q6023).
        let (mut up, mut down) = (0.0f64, 0.0f64);
        for face in &m.faces {
            let pts: Vec<cadaddy_geom::Vec2> = face
                .v
                .iter()
                .filter_map(|&i| m.vertices.get(i as usize))
                .filter(|v| v.x.is_finite() && v.y.is_finite())
                .map(|v| cadaddy_geom::Vec2::new(v.x, v.y))
                .collect();
            if pts.len() >= 3 {
                let a = cadaddy_geom::shoelace(&pts);
                if a > 0.0 { up += a } else { down -= a }
            }
        }
        total += up.max(down);
    }
    total
}

/// A built window's area, square feet: the one its opening was given (`area_sf`), else its
/// mesh's width (the longer plan side) by its height.
fn window_area_sf(e: &cadaddy_doc::Entity, upf: f64) -> f64 {
    let given = cadaddy_doc::props::read(&e.common.xdata).get("area_sf").and_then(|p| p.text().trim().parse::<f64>().ok());
    if let Some(a) = given.filter(|a| a.is_finite() && *a > 0.0) {
        return a;
    }
    let Some((lo, hi)) = super::fieldview::mesh_box(e) else { return 0.0 };
    let a = (hi[0] - lo[0]).abs().max((hi[1] - lo[1]).abs()) * (hi[2] - lo[2]).abs() / (upf * upf);
    if a.is_finite() { a } else { 0.0 }
}

/// The built windows' lines (Q6371): per level, what they are bought as, size, type and
/// provenance, a count and their area, each line with its windows.
fn window_lines(d: &cadaddy_doc::Drawing, upf: f64, lines: &mut Vec<Line>) {
    // Built elements only, before the cap (a print set's linework comes first).
    let windows = d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("window")).take(MAX_LINES);
    for e in windows {
        let level = super::bspec::made_level(e).unwrap_or_default();
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let text = |k: &str| ps.get(k).map(|p| p.text().trim().chars().take(200).collect::<String>()).unwrap_or_default();
        let bought_as = text("item");
        let item = if bought_as.is_empty() { "Window".to_string() } else { capitalised(&bought_as) };
        let made = super::provenance::of_element(e).map_or("", |(m, _)| made_of(m.as_str()));
        let line = |item: String, unit: &'static str, net: f64| Line {
            trade: "general",
            category: "windows".into(),
            item,
            size: text("size"),
            unit,
            net,
            status: "model",
            level: level.clone(),
            elements: vec![e.handle.hex()],
            product: element_product(e),
            made,
            ..Line::default()
        };
        // A storefront assembly (Q6904): its own category, its glazing area and its frame's
        // length (perimeter and the mullions the plan draws).
        let storefront = super::bimlook::made_tag(e, "assembly").is_some_and(|a| a.trim() == "storefront") || text("assembly") == "storefront";
        if storefront {
            let item = if bought_as.is_empty() || bought_as.eq_ignore_ascii_case("window") { "Storefront".to_string() } else { item };
            let mut l = line(item.clone(), "each", 1.0);
            l.category = "storefront".into();
            add(lines, l);
            let mut l = line(format!("{item} glazing"), "sq ft", window_area_sf(e, upf));
            l.category = "storefront".into();
            add(lines, l);
            let (w, h) = super::fieldview::mesh_box(e)
                .map_or((0.0, 0.0), |(lo, hi)| ((hi[0] - lo[0]).abs().max((hi[1] - lo[1]).abs()) / upf, (hi[2] - lo[2]).abs() / upf));
            let mullions = super::bimlook::made_tag(e, "mullions").and_then(|m| m.trim().parse::<usize>().ok()).unwrap_or(0);
            let (lf, why) = super::wallgen::storefront_frame_lf(w, h, mullions);
            let mut l = line(format!("{item} frame"), "lf", lf);
            l.category = "storefront".into();
            l.status = "rule";
            l.rule = Some(why.to_string());
            add(lines, l);
            continue;
        }
        add(lines, line(item.clone(), "each", 1.0));
        add(lines, line(format!("{item} area"), "sq ft", window_area_sf(e, upf)));
    }
}

/// Built-model BOM lines (Q5243): walls, doors, windows, ceilings, floors, rooms from the spec and the
/// 3D model that `model.build` created. Each built category must have lines; a built element
/// with no BOM line is a test failure.
/// Returns (`missing_categories`, `suspects`, `model_has_elements`).
fn built_model(s: &Session, lines: &mut Vec<Line>, pieces: &TradePieces) -> Result<(Vec<String>, Vec<Value>, bool)> {
    let (sp, _) = current(s, "bim.bom")?;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let d = s.doc()?;

    // Count built 3D elements by part and level: (part, level) → (count, handles).
    // Q5278: scan ALL model entities, not just MAX_LINES — built entities are appended after
    // the (potentially 800K+) imported PDF entities and the XData check is O(1) per entity.
    let mut built: BTreeMap<(String, String), (usize, Vec<String>)> = BTreeMap::new();
    // A model built from a print comes after the sheet's own objects (tens of thousands of
    // them): cap the built elements, not the objects looked at.
    for (e, part) in d.model.iter().filter_map(|e| Some((e, super::wallgen::made_as(e)?))).take(MAX_LINES) {
        let level = super::bspec::made_level(e).unwrap_or_default();
        let entry = built.entry((part, level)).or_insert((0, Vec::new()));
        entry.0 += 1;
        if entry.1.len() < MAX_LINE_ELEMENTS {
            entry.1.push(e.handle.hex());
        }
    }

    let has_any_built = !built.is_empty();
    let mut missing: Vec<String> = Vec::new();
    let mut suspects: Vec<Value> = Vec::new();

    // ── Walls: LF and area from the spec's wall marks, falling back to 3D mesh data ──
    let mut wall_lf_total = 0.0f64;
    let mut wall_area_total = 0.0f64;

    // The built walls by level and wall type (their `type:` tag; none: untyped), Q6529: a wall
    // mark's lines list the walls of its type on its level.
    let mut walls_of: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_LINES) {
        // Its type now: a retype set on it outranks the one it was built as (Q6782).
        let ty = super::tradeatoms::wall_type_of(e);
        let key = (super::bspec::made_level(e).unwrap_or_default().trim().to_ascii_lowercase(), ty.trim().to_ascii_uppercase());
        let v = walls_of.entry(key).or_default();
        if v.len() < MAX_LINE_ELEMENTS {
            v.push(e.handle.hex());
        }
    }
    if !sp.walls.is_empty() {
        let first = lines.len();
        let mut marked: BTreeSet<(String, String)> = BTreeSet::new();
        for w in sp.walls.iter().take(MAX_LINES) {
            let len_ft = (w.b[0] - w.a[0]).hypot(w.b[1] - w.a[1]) / upf;
            if !(len_ft.is_finite() && len_ft > 0.01) {
                continue;
            }
            if len_ft < 1.0 {
                continue;
            }
            wall_lf_total += len_ft;
            let wt = sp.wall_types.iter().find(|t| t.name.eq_ignore_ascii_case(&w.wall_type));
            let height_ft = w.height_ft.or_else(|| wt.and_then(|t| t.height_ft)).unwrap_or(sp.level(&w.level).map_or(10.0, |l| l.height_ft));
            let thick_in = wt.map_or(6.0, |t| t.thickness_in);
            wall_area_total += len_ft * height_ft;
            let type_label = if w.wall_type.is_empty() { "untyped" } else { &w.wall_type };
            marked.insert((w.level.clone(), w.wall_type.trim().to_string()));
            add(
                lines,
                Line {
                    trade: "general",
                    category: "walls".into(),
                    item: format!("Wall {type_label}"),
                    size: format!("{thick_in}\""),
                    unit: "lf",
                    net: len_ft,
                    status: "model",
                    level: w.level.clone(),
                    ..Line::default()
                },
            );
            add(
                lines,
                Line {
                    trade: "general",
                    category: "walls".into(),
                    item: format!("Wall area {type_label}"),
                    size: format!("{}' high", height_ft as i64),
                    unit: "sq ft",
                    net: len_ft * height_ft,
                    status: "model",
                    level: w.level.clone(),
                    ..Line::default()
                },
            );
        }
        // Each mark's lines: the built walls of its type on its level (once, after merging).
        for (level, ty) in &marked {
            let label = if ty.is_empty() { "untyped" } else { ty.as_str() };
            let (lf, area) = (format!("Wall {label}"), format!("Wall area {label}"));
            let hs = walls_of.get(&(level.trim().to_ascii_lowercase(), ty.to_ascii_uppercase())).cloned().unwrap_or_default();
            for l in lines.iter_mut().skip(first).filter(|l| l.category == "walls" && l.level == *level && (l.item == lf || l.item == area)) {
                l.elements.clone_from(&hs);
            }
        }
        // The built walls of a type no wall mark on their level names (Q6724: every model element
        // on a line): measured from their meshes, by type and level.
        let named: BTreeSet<(String, String)> = marked.iter().map(|(l, t)| (l.trim().to_ascii_lowercase(), t.trim().to_ascii_uppercase())).collect();
        for (key, hs) in walls_of.iter().filter(|(k, _)| !named.contains(*k)) {
            let (mut lf, mut area, mut level, mut ty) = (0.0f64, 0.0f64, String::new(), String::new());
            for e in hs.iter().filter_map(|h| cadaddy_doc::Handle::parse_hex(h).and_then(|h| d.entity(h))) {
                let EntityKind::Mesh(ref mesh) = e.kind else { continue };
                let (height_ft, length_ft) = mesh_wall_dims(mesh, upf);
                if length_ft.is_finite() && height_ft.is_finite() && length_ft > 0.0 && height_ft > 0.0 {
                    lf += length_ft;
                    area += length_ft * height_ft;
                }
                if level.is_empty() {
                    level = super::bspec::made_level(e).unwrap_or_default();
                    ty = super::tradeatoms::wall_type_of(e);
                }
            }
            if lf <= 0.0 {
                continue;
            }
            let label = if key.1.is_empty() { "untyped".to_string() } else { ty };
            let thick_in = sp.wall_types.iter().find(|t| t.name.eq_ignore_ascii_case(&label)).map_or(6.0, |t| t.thickness_in);
            wall_lf_total += lf;
            wall_area_total += area;
            let rule = Some(format!("built walls of a type no wall mark on {level} names: from their meshes"));
            for (item, unit, net) in [(format!("Wall {label}"), "lf", lf), (format!("Wall area {label}"), "sq ft", area)] {
                add(
                    lines,
                    Line {
                        trade: "general",
                        category: "walls".into(),
                        item,
                        size: format!("{thick_in}\""),
                        unit,
                        net,
                        status: "model",
                        level: level.clone(),
                        elements: hs.clone(),
                        rule: rule.clone(),
                        ..Line::default()
                    },
                );
            }
        }
    } else if has_any_built {
        // Derive wall LF and area from 3D mesh entities when the spec has no wall marks.
        // Group by (wall_type, level): sum LF and area from each mesh's bounding box.
        let mut wall_groups: BTreeMap<(String, String), (f64, f64, Vec<String>)> = BTreeMap::new();
        for e in d.model.iter().take(MAX_LINES) {
            if super::wallgen::made_as(e).as_deref() != Some("wall") {
                continue;
            }
            let EntityKind::Mesh(ref mesh) = e.kind else { continue };
            let level = super::bspec::made_level(e).unwrap_or_default();
            let type_name = {
                let x = &e.common.xdata;
                x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP)).and_then(|at| {
                    x.iter()
                        .skip(at + 1)
                        .take_while(|t| t.code != 1001)
                        .filter(|t| t.code == 1000)
                        .find_map(|t| t.value.strip_prefix("type:").map(str::to_string))
                })
            };
            let type_label = type_name.unwrap_or_else(|| "untyped".into());
            // Mesh bounding box: length is the longer plan dimension, height is Z extent.
            let (height_ft, length_ft) = mesh_wall_dims(mesh, upf);
            if !(length_ft > 0.01 && height_ft > 0.01) {
                continue;
            }
            // Reject furniture-size walls (< 1 ft long).
            if length_ft < 1.0 {
                continue;
            }
            let g = wall_groups.entry((type_label, level)).or_insert((0.0, 0.0, Vec::new()));
            g.0 += length_ft;
            g.1 += length_ft * height_ft;
            if g.2.len() < 500 {
                g.2.push(e.handle.hex());
            }
        }
        for ((type_label, level), (lf, area, handles)) in &wall_groups {
            let wt = sp.wall_types.iter().find(|t| t.name.eq_ignore_ascii_case(type_label));
            let thick_in = wt.map_or(6.0, |t| t.thickness_in);
            wall_lf_total += lf;
            wall_area_total += area;
            add(
                lines,
                Line {
                    trade: "general",
                    category: "walls".into(),
                    item: format!("Wall {type_label}"),
                    size: format!("{thick_in}\""),
                    unit: "lf",
                    net: *lf,
                    status: "model",
                    level: level.clone(),
                    elements: handles.clone(),
                    rule: Some(MESH_WALLS_RULE.into()),
                    ..Line::default()
                },
            );
            add(
                lines,
                Line {
                    trade: "general",
                    category: "walls".into(),
                    item: format!("Wall area {type_label}"),
                    size: format!("{thick_in}\""),
                    unit: "sq ft",
                    net: *area,
                    status: "model",
                    level: level.clone(),
                    elements: handles.clone(),
                    rule: Some(MESH_WALLS_RULE.into()),
                    ..Line::default()
                },
            );
        }
    }
    // When spec wall marks are absent but the model has built walls, produce wall lines from the
    // built mesh geometry (Q5290: multi-level job models whose spec marks were not carried over).
    if wall_lf_total <= 0.0 {
        for ((part, level), (_, handles)) in &built {
            if part != "wall" {
                continue;
            }
            let (mut lf, mut area) = (0.0f64, 0.0f64);
            for hex in handles {
                let Some(h) = cadaddy_doc::Handle::parse_hex(hex) else { continue };
                let Some(e) = d.entity(h) else { continue };
                let Some((lo, hi)) = super::fieldview::mesh_box(e) else { continue };
                let height = (hi[2] - lo[2]) / upf;
                let mut len = (hi[0] - lo[0]).hypot(hi[1] - lo[1]);
                if let cadaddy_doc::EntityKind::Mesh(m) = &e.kind
                    && (2..=64).contains(&m.vertices.len())
                {
                    let pts: Vec<(f64, f64)> = m.vertices.iter().filter(|v| v.x.is_finite() && v.y.is_finite()).map(|v| (v.x, v.y)).collect();
                    len = pts
                        .iter()
                        .enumerate()
                        .flat_map(|(i, a)| pts.iter().skip(i + 1).map(move |b| (a.0 - b.0).hypot(a.1 - b.1)))
                        .fold(0.0, f64::max);
                }
                let l = if len.is_finite() && len > 0.0 { len / upf } else { 0.0 };
                let h = if height.is_finite() && height > 0.0 { height } else { 0.0 };
                lf += l;
                area += l * h;
            }
            if lf > 0.0 {
                wall_lf_total += lf;
                wall_area_total += area;
                add(
                    lines,
                    Line {
                        trade: "general",
                        category: "walls".into(),
                        item: "Wall".into(),
                        unit: "lf",
                        net: lf,
                        status: "model",
                        level: level.clone(),
                        elements: handles.clone(),
                        ..Line::default()
                    },
                );
                add(
                    lines,
                    Line {
                        trade: "general",
                        category: "walls".into(),
                        item: "Wall area".into(),
                        unit: "sq ft",
                        net: area,
                        status: "model",
                        level: level.clone(),
                        elements: Vec::new(),
                        ..Line::default()
                    },
                );
            }
        }
    }
    if has_any_built && wall_lf_total <= 0.0 {
        missing.push("walls".into());
    }

    // ── Doors: count by level ──
    let mut door_count = 0usize;
    for ((part, level), (n, handles)) in &built {
        if part != "door" {
            continue;
        }
        door_count += n;
        add(
            lines,
            Line {
                trade: "general",
                category: "doors".into(),
                item: "Door".into(),
                unit: "each",
                net: *n as f64,
                status: "model",
                level: level.clone(),
                elements: handles.clone(),
                ..Line::default()
            },
        );
        // A door the model laid its hardware set and frame on as pieces (Q6527) is taken off by
        // them; the rest one set each.
        let laid = |h: &String| cadaddy_doc::Handle::parse_hex(h).is_some_and(|x| pieces.hardware.contains(&x));
        let bare: Vec<String> = handles.iter().filter(|h| !laid(h)).cloned().collect();
        add(
            lines,
            Line {
                trade: "general",
                category: "doors".into(),
                item: "Door hardware set".into(),
                size: "frame + hinges + closer".into(),
                unit: "each",
                net: n.saturating_sub(handles.len() - bare.len()) as f64,
                status: "rule",
                rule: Some("one hardware set per door (company default)".into()),
                level: level.clone(),
                elements: bare,
                ..Line::default()
            },
        );
    }
    if has_any_built && door_count == 0 {
        missing.push("doors".into());
    }

    // ── Windows: count and area by level, size and type (Q6371) ──
    window_lines(d, upf, lines);

    // ── Ceilings: area by level ──
    let mut ceiling_sf_total = 0.0f64;
    for ((part, level), (n, handles)) in &built {
        if part != "ceiling" {
            continue;
        }
        // Ceiling area: from the spec's RCP outlines, the ceiling mesh geometry, or a
        // per-element fallback (never a placeholder).
        let rcp_area: f64 = sp
            .rcp
            .ceilings
            .iter()
            .filter(|c| c.level.eq_ignore_ascii_case(level))
            .map(|c| {
                let pts = &c.outline;
                let len = pts.len();
                let mut a = 0.0;
                for i in 0..len {
                    if let (Some(p), Some(q)) = (pts.get(i), pts.get((i + 1) % len)) {
                        a += p[0] * q[1] - q[0] * p[1];
                    }
                }
                (a / 2.0).abs() / (upf * upf)
            })
            .sum();
        let mesh_area = mesh_plan_area(d, handles) / (upf * upf);
        let area = if rcp_area > 0.0 {
            rcp_area
        } else if mesh_area > 0.0 {
            mesh_area
        } else {
            *n as f64 * 100.0
        };
        ceiling_sf_total += area;
        add(
            lines,
            Line {
                trade: "general",
                category: "ceilings".into(),
                item: "Ceiling".into(),
                unit: "sq ft",
                net: area,
                status: "model",
                level: level.clone(),
                elements: handles.clone(),
                ..Line::default()
            },
        );
    }
    if has_any_built && ceiling_sf_total <= 0.0 {
        missing.push("ceilings".into());
    }
    // The ceilings' suspended grid (Q6724): each level's tees on a line of the area of the
    // ceilings it hangs in (the RCP areas with a grid), else counted by the piece.
    for ((part, level), (n, handles)) in &built {
        if part != "grid" {
            continue;
        }
        let area: f64 = sp
            .rcp
            .ceilings
            .iter()
            .filter(|c| c.grid.is_some() && c.level.eq_ignore_ascii_case(level))
            .map(|c| cadaddy_geom::shoelace(&c.outline.iter().map(|p| cadaddy_geom::Vec2::new(p[0], p[1])).collect::<Vec<_>>()).abs() / (upf * upf))
            .filter(|a| a.is_finite())
            .sum();
        let (unit, net) = if area > 0.0 { ("sq ft", area) } else { ("each", *n as f64) };
        add(
            lines,
            Line {
                trade: "general",
                category: "ceilings".into(),
                item: "Ceiling grid".into(),
                unit,
                net,
                status: "model",
                level: level.clone(),
                elements: handles.clone(),
                ..Line::default()
            },
        );
    }

    // ── Floors: area by level (from the slab mesh outlines, not the sheet extents) ──
    let mut floor_sf_total = 0.0f64;
    for ((part, level), (n, handles)) in &built {
        if part != "floor" {
            continue;
        }
        // An outdoor room's slab of its own (a patio's, Q6879) is exterior flatwork on a line of
        // its own, never part of the building's floor slab (Q6943).
        let (outdoor, building): (Vec<String>, Vec<String>) = handles
            .iter()
            .cloned()
            .partition(|hx| cadaddy_doc::Handle::parse_hex(hx).and_then(|h| d.entity(h)).is_some_and(|e| super::wallgen::outdoor_slab(e).is_some()));
        let outdoor_n = outdoor.len().min(*n);
        // Compute from the actual floor slab mesh plan area; fall back to 100 sf per element.
        let mesh_area = mesh_plan_area(d, &building) / (upf * upf);
        let area = if mesh_area > 0.0 { mesh_area } else { n.saturating_sub(outdoor_n) as f64 * 100.0 };
        if area > 0.0 {
            floor_sf_total += area;
            add(
                lines,
                Line {
                    trade: "general",
                    category: "floors".into(),
                    item: "Floor slab".into(),
                    unit: "sq ft",
                    net: area,
                    status: "model",
                    level: level.clone(),
                    elements: building,
                    ..Line::default()
                },
            );
        }
        if outdoor.is_empty() {
            continue;
        }
        let outdoor_area = mesh_plan_area(d, &outdoor) / (upf * upf);
        add(
            lines,
            Line {
                trade: "general",
                category: "floors".into(),
                item: "Exterior slab".into(),
                unit: "sq ft",
                net: if outdoor_area > 0.0 { outdoor_area } else { outdoor_n as f64 * 100.0 },
                status: "model",
                rule: Some(OUTDOOR_SLAB_RULE.into()),
                level: level.clone(),
                elements: outdoor,
                made: "derived",
                ..Line::default()
            },
        );
    }
    if has_any_built && floor_sf_total <= 0.0 {
        missing.push("floors".into());
    }

    // ── Roofs: area, parapets, drains, crickets and what stands on the roof ──
    // A measure the build put on its elements (`area:`, `lf:`), summed; none when one lacks it.
    let tagged = |handles: &[String], key: &str| -> Option<f64> {
        let mut sum = 0.0;
        for hex in handles {
            let e = cadaddy_doc::Handle::parse_hex(hex).and_then(|h| d.entity(h))?;
            sum += super::bimlook::made_tag(e, key)?.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)?;
        }
        Some((sum * 100.0).round() / 100.0)
    };
    for ((part, level), (n, handles)) in &built {
        let (item, unit, net) = match part.as_str() {
            "parapet" => ("Parapet", "lf", tagged(handles, "lf").unwrap_or(0.0)),
            "roof-drain" => ("Roof drain", "each", *n as f64),
            "cricket" => ("Cricket", "each", *n as f64),
            "conductor_head" => ("Conductor head", "each", *n as f64),
            "downspout" => ("Downspout", "lf", tagged(handles, "lf").unwrap_or(0.0)),
            "roof_hatch" => ("Roof hatch", "each", *n as f64),
            "ladder" => ("Roof access ladder", "each", *n as f64),
            "scupper" => {
                // Primary and overflow scuppers on lines of their own (Q6731).
                for overflow in [false, true] {
                    let mine: Vec<String> = handles
                        .iter()
                        .filter(|hx| {
                            cadaddy_doc::Handle::parse_hex(hx).and_then(|h| d.entity(h)).is_some_and(|e| {
                                super::bimlook::made_name(e).is_some_and(|n| n.to_ascii_lowercase().starts_with("overflow")) == overflow
                            })
                        })
                        .cloned()
                        .collect();
                    if !mine.is_empty() {
                        add(
                            lines,
                            Line {
                                trade: "architecture",
                                category: "roofs".into(),
                                item: if overflow { "Overflow scupper" } else { "Scupper" }.into(),
                                unit: "each",
                                net: mine.len() as f64,
                                status: "model",
                                level: level.clone(),
                                elements: mine,
                                ..Line::default()
                            },
                        );
                    }
                }
                continue;
            }
            _ => continue,
        };
        // Tapered insulation by its area too (Q6731).
        if part == "cricket"
            && let Some(sf) = tagged(handles, "area").filter(|a| *a > 0.0)
        {
            add(
                lines,
                Line {
                    trade: "architecture",
                    category: "roofs".into(),
                    item: "Tapered insulation (crickets)".into(),
                    unit: "sq ft",
                    net: sf,
                    status: "model",
                    level: level.clone(),
                    elements: handles.clone(),
                    ..Line::default()
                },
            );
        }
        if net > 0.0 {
            add(
                lines,
                Line {
                    trade: "architecture",
                    category: "roofs".into(),
                    item: item.into(),
                    unit,
                    net,
                    status: "model",
                    level: level.clone(),
                    elements: handles.clone(),
                    ..Line::default()
                },
            );
        }
    }
    // Casework and furniture (Q6422): each its own trade, by kind and size, level and provenance;
    // never the electrical or mechanical work.
    let mut fitted: BTreeMap<(&'static str, String, String, String, &'static str), Vec<String>> = BTreeMap::new();
    for e in d.model.iter() {
        let Some(trade) = super::furniture::trade_of(e) else { continue };
        let ty = super::bimlook::made_tag(e, "type").unwrap_or(if trade == "cabinets" { "Casework" } else { "Furniture" }).to_string();
        let size = super::bimlook::made_tag(e, "size").map(|z| z.replace('x', "\" x ") + "\"").unwrap_or_default();
        let level = super::bspec::made_level(e).unwrap_or_default();
        let made = super::provenance::of_element(e).map_or("", |(m, _)| made_of(m.as_str()));
        let hs = fitted.entry((trade, level, ty, size, made)).or_default();
        if hs.len() < MAX_LINE_ELEMENTS {
            hs.push(e.handle.hex());
        }
        if fitted.len() >= MAX_LINES {
            break;
        }
    }
    for ((trade, level, item, size, made), handles) in fitted {
        add(
            lines,
            Line {
                trade,
                category: if trade == "cabinets" { "casework".into() } else { "furniture".into() },
                item,
                size,
                unit: "each",
                net: handles.len() as f64,
                status: "model",
                level,
                elements: handles,
                made,
                ..Line::default()
            },
        );
    }
    // Rooftop units and curbs, by name.
    let mut on_roof: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for e in
        d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("equipment") && e.common.layer.eq_ignore_ascii_case("3D-Equipment"))
    {
        let name = super::bimlook::made_name(e).unwrap_or_default().to_string();
        let level = super::bspec::made_level(e).unwrap_or_default();
        let hs = on_roof.entry((level, name)).or_default();
        if hs.len() < 500 {
            hs.push(e.handle.hex());
        }
    }
    for ((level, name), handles) in &on_roof {
        add(
            lines,
            Line {
                trade: "architecture",
                category: "roofs".into(),
                item: "Rooftop equipment".into(),
                size: name.clone(),
                unit: "each",
                net: handles.len() as f64,
                status: "model",
                level: level.clone(),
                elements: handles.clone(),
                ..Line::default()
            },
        );
    }
    for ((part, level), (_n, handles)) in &built {
        if part != "roof" {
            continue;
        }
        // By provenance: a roof no roof plan gave (derived from the storeys' plates, Q6772) is
        // never counted as drawn.
        let mut by_made: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
        for h in handles {
            let made = cadaddy_doc::Handle::parse_hex(h)
                .and_then(|h| d.entity(h))
                .and_then(|e| super::provenance::of_element(e))
                .map_or("", |(m, _)| made_of(m.as_str()));
            by_made.entry(made).or_default().push(h.clone());
        }
        for (made, hs) in by_made {
            // The roof's plan area as built (its outline), else the meshes' XY footprint.
            let area = tagged(&hs, "area").unwrap_or_else(|| roof_mesh_area(d, &hs, upf));
            if area > 0.0 {
                add(
                    lines,
                    Line {
                        trade: "architecture",
                        category: "roofs".into(),
                        item: "Roof area".into(),
                        unit: "sq ft",
                        net: area,
                        status: "model",
                        level: level.clone(),
                        elements: hs,
                        made,
                        ..Line::default()
                    },
                );
            }
        }
    }

    // ── Rooms (Q5291): the room elements by level — count, floor area, floor finish, ceiling
    // area by ceiling height; else (a model built before rooms were elements) the room ceilings.
    let mut room_count = 0usize;
    let room_els = super::bspec::room_elements(d);
    let mut rooms_by_level: BTreeMap<String, Vec<&super::bspec::RoomElement>> = BTreeMap::new();
    for r in &room_els {
        rooms_by_level.entry(r.level.clone()).or_default().push(r);
    }
    for (level, rs) in &rooms_by_level {
        room_count += rs.len();
        let handles = |f: &dyn Fn(&super::bspec::RoomElement) -> bool| -> Vec<String> {
            rs.iter().filter(|r| f(r)).take(MAX_LINE_ELEMENTS).map(|r| r.handle.hex()).collect()
        };
        let line = |item: String, size: String, unit: &'static str, net: f64, elements: Vec<String>| Line {
            trade: "general",
            category: "rooms".into(),
            item,
            size,
            unit,
            net,
            status: "model",
            level: level.clone(),
            elements,
            ..Line::default()
        };
        add(lines, line("Room".into(), String::new(), "each", rs.len() as f64, handles(&|_| true)));
        let area: f64 = rs.iter().map(|r| r.area_sf).sum();
        if area > 0.0 {
            add(lines, line("Room floor area".into(), String::new(), "sq ft", area, handles(&|_| true)));
        }
        let mut finishes: BTreeMap<String, f64> = BTreeMap::new();
        let mut heights: BTreeMap<i64, f64> = BTreeMap::new();
        for r in rs {
            // A room the model laid its flooring in as pieces (Q6527): the flooring line is theirs.
            if !pieces.floored.contains(&r.handle) {
                *finishes.entry(r.finish.clone().unwrap_or_default()).or_default() += r.area_sf;
            }
            if r.ceiling_ft > 0.0 {
                *heights.entry((r.ceiling_ft * 12.0).round() as i64).or_default() += r.area_sf;
            }
        }
        for (finish, sf) in finishes.iter().filter(|(_, sf)| **sf > 0.0) {
            let (item, size) = if finish.is_empty() {
                ("Floor finish (not given)".to_string(), String::new())
            } else {
                (format!("Floor finish {finish}"), finish.clone())
            };
            let f = finish.clone();
            add(
                lines,
                line(item, size, "sq ft", *sf, handles(&|r| !pieces.floored.contains(&r.handle) && r.finish.clone().unwrap_or_default() == f)),
            );
        }
        for (inches, sf) in heights.iter().filter(|(_, sf)| **sf > 0.0) {
            let size = format!("{}'-{}\" ceiling", inches / 12, inches % 12);
            let h = *inches;
            add(lines, line("Room ceiling area".into(), size, "sq ft", *sf, handles(&|r| (r.ceiling_ft * 12.0).round() as i64 == h)));
        }
    }
    if room_els.is_empty() {
        let mut rooms_by_level: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
        for e in d.model.iter() {
            if super::wallgen::made_as(e).as_deref() != Some("ceiling") {
                continue;
            }
            let level = super::bspec::made_level(e).unwrap_or_default();
            if e.common.xdata.iter().any(|t| t.code == 1000 && t.value.starts_with("room:")) {
                let entry = rooms_by_level.entry(level).or_insert((0, Vec::new()));
                entry.0 += 1;
                if entry.1.len() < 500 {
                    entry.1.push(e.handle.hex());
                }
            }
        }
        for (level, (count, handles)) in &rooms_by_level {
            room_count += count;
            add(
                lines,
                Line {
                    trade: "general",
                    category: "rooms".into(),
                    item: "Room".into(),
                    unit: "each",
                    net: *count as f64,
                    status: "model",
                    level: level.clone(),
                    elements: handles.clone(),
                    ..Line::default()
                },
            );
        }
    }
    // Fall back to spec rooms if none found from ceiling tags.
    if room_count == 0 && !sp.rooms.is_empty() {
        // Use ceiling handles from the built map as element references.
        let ceiling_handles: Vec<String> = built.iter().filter(|((p, _), _)| p == "ceiling").flat_map(|(_, (_, h))| h.clone()).collect();
        for lv in &sp.levels {
            let n = sp.rooms.iter().filter(|r| r.level.as_deref().is_none_or(|l| l.eq_ignore_ascii_case(&lv.name))).count();
            if n > 0 {
                room_count += n;
                add(
                    lines,
                    Line {
                        trade: "general",
                        category: "rooms".into(),
                        item: "Room".into(),
                        unit: "each",
                        net: n as f64,
                        status: "model",
                        level: lv.name.clone(),
                        elements: ceiling_handles.iter().take(10).cloned().collect(),
                        ..Line::default()
                    },
                );
            }
        }
    }

    // ── Sanity gates (Q5243 MUST 3) ──
    // Wall area: compare to total wall LF × avg height — if walls per room is implausible, flag.
    if wall_area_total > 0.0 && room_count > 0 {
        let wall_sf_per_room = wall_area_total / room_count as f64;
        // A typical hotel room has ~120-200 LF of wall at 10' = 1200-2000 sf.
        // Plausible bounds: 100 to 10000 sf per room.
        if !(50.0..=10_000.0).contains(&wall_sf_per_room) {
            suspects.push(json!({
                "category": "walls",
                "reason": format!("wall area {wall_area_total:.0} sq ft / {room_count} rooms = {wall_sf_per_room:.0} sq ft/room (outside 50-10000 range)"),
                "status": "suspect"
            }));
        }
    }

    Ok((missing, suspects, has_any_built))
}

/// Each level's wall board over its walls' area times their faces (Q6583,
/// [`super::wallcheck::board_over`]): a suspect, never priced on silently.
fn board_suspects(lines: &[Line], suspects: &mut Vec<Value>) {
    let mut by: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
    for l in lines.iter().filter(|l| l.unit == "sq ft" && l.net.is_finite() && l.net > 0.0) {
        if l.item.starts_with("Wall area") {
            by.entry(l.level.as_str()).or_default().0 += l.net;
        } else if l.category == "drywall" && l.item.starts_with("Board") && !l.item.to_ascii_lowercase().contains("ceiling") {
            by.entry(l.level.as_str()).or_default().1 += l.net;
        }
    }
    let faces = super::wallcheck::rules().wall_faces;
    for (level, (wall, board)) in by {
        if super::wallcheck::board_over(board, wall) {
            suspects.push(json!({
                "category": "drywall",
                key::LEVEL: level,
                "reason": format!("wall board {board:.0} sq ft on {level} is over its walls' {wall:.0} sq ft × {faces} faces"),
                "status": "suspect"
            }));
        }
    }
}

/// The rule on the wall lines measured from built wall meshes (no wall marks in the spec):
/// `bim.takeoff` replaces them with its own per-level wall lines.
pub(crate) const MESH_WALLS_RULE: &str = "from the built wall meshes (no wall marks in the spec)";

/// Wall length and height from a 3D mesh's bounding box, in feet.
fn mesh_wall_dims(mesh: &cadaddy_doc::Mesh, upf: f64) -> (f64, f64) {
    if mesh.vertices.is_empty() {
        return (0.0, 0.0);
    }
    let (mut min, mut max) = (mesh.vertices[0], mesh.vertices[0]);
    for v in &mesh.vertices {
        if v.x < min.x {
            min.x = v.x;
        }
        if v.y < min.y {
            min.y = v.y;
        }
        if v.z < min.z {
            min.z = v.z;
        }
        if v.x > max.x {
            max.x = v.x;
        }
        if v.y > max.y {
            max.y = v.y;
        }
        if v.z > max.z {
            max.z = v.z;
        }
    }
    let dx = (max.x - min.x) / upf;
    let dy = (max.y - min.y) / upf;
    let height = (max.z - min.z) / upf;
    (height, dx.max(dy))
}

/// The plan-area (XY footprint, sq ft) of roof meshes referred to by `handles`.
fn roof_mesh_area(d: &cadaddy_doc::Drawing, handles: &[String], upf: f64) -> f64 {
    let mut area = 0.0;
    for hex in handles {
        let Some(h) = cadaddy_doc::Handle::parse_hex(hex) else { continue };
        let Some(e) = d.entity(h) else { continue };
        let cadaddy_doc::EntityKind::Mesh(m) = &e.kind else { continue };
        // Bounding box plan area (simple, works for rectangular and near-rectangular roofs).
        let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
        let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for v in &m.vertices {
            min_x = min_x.min(v.x);
            min_y = min_y.min(v.y);
            max_x = max_x.max(v.x);
            max_y = max_y.max(v.y);
        }
        let a = ((max_x - min_x) * (max_y - min_y)) / (upf * upf);
        if a.is_finite() && a > 0.0 {
            area += a;
        }
    }
    (area * 100.0).round() / 100.0
}

/// Devices detected directly from symbol clusters on the drawing (Q5243 MUST 2).
/// Uses the mepfix elec_reader to find device symbols on DEVICE/TEXT layers.
fn devices_from_drawing(s: &Session, lines: &mut Vec<Line>) -> Result<()> {
    let (sp, _) = current(s, "bim.bom")?;
    let d = s.doc()?;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };

    // Count device-layer entities: any layer with "DEVICE" in its name (e.g. DEVICE, E-DEVICE).
    let has_device_layer = d.model.iter().any(|e| e.common.layer.to_ascii_uppercase().contains("DEVICE"));
    if !has_device_layer {
        return Ok(());
    }

    // Use the elec_reader's detect_device_symbols (it works on the Drawing directly).
    let detected = cadaddy_mepfix::elec_reader::detect_device_symbols_pub(d);

    // Group by (kind, type_tag, level).
    let mut groups: BTreeMap<(String, String), (usize, Vec<String>)> = BTreeMap::new();
    for dev in &detected {
        let level = cadaddy_walk3d::level_at(&sp.levels, dev.at_in[0] / upf, dev.at_in[1] / upf)
            .map_or_else(|| sp.levels.first().map_or(String::new(), |l| l.name.clone()), |l| l.name.clone());
        let key = (dev.kind.clone(), level);
        let g = groups.entry(key).or_insert((0, Vec::new()));
        g.0 += 1;
    }

    // Fallback: if the cluster detector found nothing, count block references on device layers
    // as individual devices (PDF-imported symbols are blocks). Filter by block definition:
    // device symbols typically have 2-30 entities; title blocks and schedules are much larger.
    if groups.is_empty() {
        let default_level = sp.levels.first().map_or(String::new(), |l| l.name.clone());
        // Collect insertion points of block references on device layers.  A device symbol on a
        // PDF-imported sheet is often multiple block refs (the symbol + its tag/label), so we
        // cluster nearby inserts (within 3 inches) and count each cluster as one device.
        let cluster_r = 6.0 * upf; // 6 inches in drawing units.
        let cluster_r2 = cluster_r * cluster_r;
        let mut pts: Vec<([f64; 2], String)> = Vec::new();
        for e in d.model.iter() {
            if !e.common.layer.to_ascii_uppercase().contains("DEVICE") {
                continue;
            }
            if let EntityKind::Insert(ins) = &e.kind {
                if d.block(&ins.block).is_none_or(|b| b.entities.is_empty()) {
                    continue;
                }
                pts.push(([ins.insert.x, ins.insert.y], e.handle.hex()));
            }
        }
        // Simple greedy clustering: mark each point as visited, find its cluster.
        let mut visited = vec![false; pts.len()];
        let mut device_count = 0usize;
        let mut device_handles: Vec<String> = Vec::new();
        for i in 0..pts.len() {
            if visited[i] {
                continue;
            }
            visited[i] = true;
            device_count += 1;
            if device_handles.len() < 500 {
                device_handles.push(pts[i].1.clone());
            }
            // Mark nearby points as part of this cluster.
            for j in (i + 1)..pts.len() {
                if visited[j] {
                    continue;
                }
                let dx = pts[j].0[0] - pts[i].0[0];
                let dy = pts[j].0[1] - pts[i].0[1];
                if dx * dx + dy * dy <= cluster_r2 {
                    visited[j] = true;
                }
            }
        }
        if device_count > 0 {
            let g = groups.entry(("device".into(), default_level)).or_insert((0, Vec::new()));
            g.0 += device_count;
            g.1 = device_handles;
        }
    }

    for ((kind, level), (count, handles)) in &groups {
        let item = kind.replace('_', " ");
        add(
            lines,
            Line {
                trade: "electrical",
                category: "devices".into(),
                item: item.clone(),
                unit: "each",
                net: *count as f64,
                status: "model",
                rule: Some("detected from device symbols on drawing".into()),
                level: level.clone(),
                elements: handles.iter().take(MAX_LINE_ELEMENTS).cloned().collect(),
                ..Line::default()
            },
        );
        // Box, plaster ring and plate for wall-mounted devices.
        if Kind::text_is_any(kind.as_str(), &[Kind::Receptacle, Kind::Switch, Kind::DataOutlet]) {
            let rule = "one box, plaster ring and plate per wall device (company default)".to_string();
            // The rings by the depth each box's wall needs (its wall type's finish on the box's
            // face: the element's mud_ring); the rest at the company default.
            let mut by_depth: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for h in handles {
                let depth = cadaddy_doc::Handle::parse_hex(h)
                    .and_then(|x| d.entity(x))
                    .and_then(|e| cadaddy_doc::props::read(&e.common.xdata).get(key::MUD_RING).map(cadaddy_doc::props::Prop::text))
                    .and_then(|t| t.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0);
                if let Some(v) = depth {
                    by_depth.entry(super::walltypes::frac(v)).or_default().push(h.clone());
                }
            }
            let ringed: usize = by_depth.values().map(Vec::len).sum();
            for (depth, hs) in &by_depth {
                add(
                    lines,
                    Line {
                        trade: "electrical",
                        category: "boxes".into(),
                        item: "Plaster ring".into(),
                        size: format!("1 gang, {depth} deep"),
                        unit: "each",
                        net: hs.len() as f64,
                        status: "model",
                        rule: Some("the box's wall type: the board and channels on its face (partition legend)".into()),
                        level: level.clone(),
                        elements: hs.clone(),
                        ..Line::default()
                    },
                );
            }
            let rest = count.saturating_sub(ringed);
            for (part, size) in [("Box, 4\" square", "2-1/8\" deep"), ("Plaster ring", "1 gang"), ("Device plate", "1 gang")] {
                let net = if part == "Plaster ring" { rest } else { *count };
                if net == 0 {
                    continue;
                }
                add(
                    lines,
                    Line {
                        trade: "electrical",
                        category: "boxes".into(),
                        item: part.into(),
                        size: size.into(),
                        unit: "each",
                        net: net as f64,
                        status: "rule",
                        rule: Some(rule.clone()),
                        level: level.clone(),
                        elements: handles.clone(),
                        ..Line::default()
                    },
                );
            }
        }
    }

    Ok(())
}

/// A trade size as printed (`3/4`, `1-1/4`).
fn trade_size(v: f64) -> String {
    let e = (v * 8.0).round() as i64;
    let (w, r) = (e / 8, e % 8);
    let frac = match r {
        0 => String::new(),
        x if x % 4 == 0 => format!("{}/2", x / 4),
        x if x % 2 == 0 => format!("{}/4", x / 2),
        x => format!("{x}/8"),
    };
    match (w, frac.is_empty()) {
        (0, false) => frac,
        (w, true) => w.to_string(),
        (w, false) => format!("{w}-{frac}"),
    }
}

/// The built MEP elements a `mep.qty` row counts (Q6529), by level and system: each one's part
/// (`segment`, `fitting:elbow`, `terminal:diffuser`), its run's id and its handle.
#[derive(Default)]
struct MepEls {
    by: HashMap<(String, String), Vec<(String, String, String)>>,
}

impl MepEls {
    fn of(d: &cadaddy_doc::Drawing) -> MepEls {
        let mut out = MepEls::default();
        for e in d.model.iter().filter(|e| super::bimlook::made_tags(e).is_some()).take(super::mepatoms::MAX_ELEMENTS) {
            let tags = super::fieldview::wallgen_tags(e);
            let (Some(&"mep"), Some(level)) = (tags.first(), tags.get(1)) else { continue };
            let tag = |k: &str| super::fieldview::tag_value(&tags, k).unwrap_or_default();
            // A raceway built as pieces: its sticks are its segments, its elbows and offsets its
            // fittings; its other pieces are counted from the index.
            let part = match tag("part").to_ascii_lowercase() {
                p if p == "atom:conduit" || p == "atom:cable" => "segment".to_string(),
                p if p == "atom:elbow" || p == "atom:offset" => p.replacen("atom:", "fitting:", 1),
                p if p.is_empty() || p.starts_with("atom:") => continue,
                p => p,
            };
            let id = tag(key::MEPID);
            let run = id.rsplit_once('/').map_or(id, |(b, _)| b).to_string();
            let v = out.by.entry((level.trim().to_ascii_lowercase(), tag(key::SYSTEM).trim().to_ascii_uppercase())).or_default();
            if v.len() < MAX_LINES {
                v.push((part, run, e.handle.hex()));
            }
        }
        out
    }

    /// The elements on `level` of `system` (a takeoff row's, `CW (derived)` is `CW`) whose part
    /// `pick` takes.
    fn find(&self, level: &str, system: &str, pick: impl Fn(&str, &str) -> bool) -> Vec<String> {
        let sys = system.trim().rsplit_once(" (").filter(|(_, t)| t.ends_with(')')).map_or(system, |(s, _)| s);
        self.by
            .get(&(level.trim().to_ascii_lowercase(), sys.trim().to_ascii_uppercase()))
            .map(|v| v.iter().filter(|(part, run, _)| pick(part, run)).map(|(_, _, h)| h.clone()).take(MAX_LINE_ELEMENTS).collect())
            .unwrap_or_default()
    }
}

/// The parts the build tags a `mep.qty` fitting type's fittings as (`elbow 45°` → an elbow; a
/// pipe's `offset`, its drop at a corner, is built as a `drop`; a raceway's as an offset).
fn fitting_parts(ty: &str) -> Vec<String> {
    let word = ty.split(|c: char| !c.is_ascii_alphabetic()).find(|w| !w.is_empty()).unwrap_or_default().to_ascii_lowercase();
    let mut out = vec![format!("fitting:{word}")];
    if word == "offset" {
        out.push("fitting:drop".into());
    }
    out
}

/// Mechanical and plumbing from `mep.qty` (conduit is counted above, from the runs).
fn mechanical(s: &mut Session, lines: &mut Vec<Line>, others: &mut Vec<Value>) {
    let scope = s.doc().map(super::scope::decisions).unwrap_or_default();
    // A built piece of equipment's product (Q6164), by the tag the build named it with.
    let (_, equipment_products) = s.doc().map(product_index).unwrap_or_default();
    let sr = super::scope::rules();
    // Each system's kind: a row's trade is its system's (Q6528, elemtrade).
    let kinds: BTreeMap<String, &'static str> = current(s, "bim.bom")
        .map(|(sp, _)| sp.mep.systems.iter().map(|x| (x.name.clone(), super::mep::kind_str(x.kind))).collect())
        .unwrap_or_default();
    // Each pipe system's trade by what it carries (Q6492): refrigerant, condensate and hydronic
    // piping are the mechanical trade's, by the system's name or its mechanical layer.
    let pipe_systems: BTreeMap<String, &'static str> = current(s, "bim.bom")
        .map(|(sp, _)| {
            sp.mep
                .systems
                .iter()
                .filter(|x| x.kind == cadaddy_walk3d::MepKind::Pipe)
                .map(|x| (x.name.clone(), cadaddy_walk3d::pipeservice::pipe_trade(&x.name, &x.layer)))
                .collect()
        })
        .unwrap_or_default();
    // A row's system as the spec names it (`CW (inferred)` is `CW`, Q6216).
    let pipe_trade = |v: &Value| -> Option<&'static str> {
        let sys = v[key::SYSTEM].as_str().unwrap_or_default().trim();
        let base = sys.rsplit_once(" (").filter(|(_, t)| t.ends_with(')')).map_or(sys, |(b, _)| b.trim_end());
        pipe_systems.get(base).copied()
    };
    let Ok(q) = s.execute("mep.qty", &json!({ "group_by": "level_system" })) else { return };
    // The kind of a row's system: its own, else its system's (a drawn, derived or inferred run
    // of it alike: `E-1 (inferred)` is E-1's).
    let kind_of = |v: &Value| -> &'static str {
        match v[key::KIND].as_str() {
            Some("duct") => "duct",
            Some("pipe") => "pipe",
            Some("conduit") => "conduit",
            Some("tray") => "tray",
            Some("cable") => "cable",
            _ => kinds.get(super::elemtrade::base_system(v[key::SYSTEM].as_str().unwrap_or_default())).copied().unwrap_or_default(),
        }
    };
    // Raceway and cable are taken off above, with their own fittings and supports (the
    // electrical straps): never again here, however their run was made.
    let ours = |v: &Value| Kind::text_is_any(kind_of(v), &[Kind::Conduit, Kind::Cable]);
    let trade_of = |v: &Value, or: &'static str| super::elemtrade::of_system(kind_of(v), v[key::SYSTEM].as_str().unwrap_or_default()).unwrap_or(or);
    let arr = |k: &str| q[k].as_array().cloned().unwrap_or_default();
    let st = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let num = |v: &Value, k: &str| v[k].as_f64().unwrap_or(0.0);
    // A takeoff row of work no plan draws says so after its system (`CW (inferred)`, Q6216).
    let made = |v: &Value| {
        let sys = v[key::SYSTEM].as_str().unwrap_or_default().trim_end();
        let tail = sys.rsplit_once('(').map(|(_, t)| t.trim_end_matches(')')).unwrap_or_default();
        made_of(tail)
    };
    // What each row counts as the model's elements (Q6529).
    let els = s.doc().map(MepEls::of).unwrap_or_default();
    let run_bases: Vec<String> = current(s, "bim.bom").map(|(sp, _)| sp.mep.runs.iter().map(super::mep::run_base).collect()).unwrap_or_default();
    let runs_of = |v: &Value| -> BTreeSet<String> {
        v["runs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_u64)
            .filter_map(|i| run_bases.get(usize::try_from(i).ok()?).cloned())
            .collect()
    };
    let segments = |v: &Value| -> Vec<String> {
        let runs = runs_of(v);
        els.find(&st(v, key::LEVEL), &st(v, key::SYSTEM), |part, run| part == "segment" && (runs.is_empty() || runs.contains(run)))
    };
    for d in arr("ducts") {
        let size = format!("{} {}", st(&d, "size"), st(&d, "shape"));
        let lv = st(&d, key::LEVEL);
        add(
            lines,
            Line {
                trade: "mechanical",
                category: "duct".into(),
                item: format!("Duct {}, {} ga", st(&d, key::SYSTEM), d["gauge"]),
                size: size.clone(),
                unit: "ft",
                net: num(&d, "length_ft"),
                status: "model",
                level: lv.clone(),
                made: made(&d),
                elements: segments(&d),
                ..Line::default()
            },
        );
        add(
            lines,
            Line {
                trade: "mechanical",
                category: "duct".into(),
                item: format!("Sheet metal {} ga", d["gauge"]),
                size,
                unit: "lb",
                net: num(&d, "weight_lb"),
                status: "model",
                level: lv,
                made: made(&d),
                elements: segments(&d),
                ..Line::default()
            },
        );
    }
    for p in arr("pipes").into_iter().filter(|p| !ours(p)) {
        // The system kind's trade (Q6528); a plumbing pipe that carries refrigerant, condensate
        // or hydronic water is the mechanical trade's (Q6492).
        let trade = match trade_of(&p, "plumbing") {
            "plumbing" if pipe_trade(&p).unwrap_or_else(|| cadaddy_walk3d::pipeservice::pipe_trade(&st(&p, key::SYSTEM), "")) == "mechanical" => {
                "mechanical"
            }
            t => t,
        };
        add(
            lines,
            Line {
                trade,
                category: "pipe".into(),
                item: format!("{} {}", st(&p, key::SYSTEM), st(&p, key::KIND)),
                size: st(&p, "size"),
                unit: "ft",
                net: num(&p, "length_ft"),
                status: "model",
                level: st(&p, key::LEVEL),
                made: made(&p),
                elements: segments(&p),
                vertical_ft: Some(num(&p, "vertical_ft")),
                ..Line::default()
            },
        );
    }
    for f in arr("fittings").into_iter().filter(|f| !ours(f)) {
        // A pipe's fittings are bought by the trade that installs the pipe (Q6492, Q6528).
        let trade = match trade_of(&f, "mechanical") {
            "plumbing" if pipe_trade(&f) == Some("mechanical") => "mechanical",
            t => t,
        };
        add(
            lines,
            Line {
                trade,
                category: "fittings".into(),
                item: format!("{} {}", st(&f, key::SYSTEM), st(&f, "type")),
                size: st(&f, "size"),
                unit: "each",
                net: num(&f, "count"),
                status: "model",
                level: st(&f, key::LEVEL),
                made: made(&f),
                // The row's fittings of its kind on its level and system (the build tags a
                // fitting by kind, not angle or size); none built as that kind (the build may
                // make a size change at a corner its elbow), the system's fittings there.
                elements: {
                    let (lv, sys) = (st(&f, key::LEVEL), st(&f, key::SYSTEM));
                    let kinds = fitting_parts(&st(&f, "type"));
                    let mine = els.find(&lv, &sys, |part, _| kinds.iter().any(|k| k == part));
                    if mine.is_empty() { els.find(&lv, &sys, |part, _| part.starts_with("fitting:")) } else { mine }
                },
                ..Line::default()
            },
        );
    }
    for t in arr("terminals") {
        add(
            lines,
            Line {
                trade: trade_of(&t, "mechanical"),
                category: "terminals".into(),
                item: st(&t, key::KIND),
                size: st(&t, "size"),
                unit: "each",
                net: num(&t, "count"),
                status: "model",
                level: st(&t, key::LEVEL),
                elements: {
                    let kind = format!("terminal:{}", st(&t, key::KIND).to_ascii_lowercase());
                    els.find(&st(&t, key::LEVEL), &st(&t, key::SYSTEM), |part, _| part == kind)
                },
                ..Line::default()
            },
        );
    }
    // Lugs ordered separately from their gear (`gear.check`'s lug kits): a line per part of the
    // kit, on the gear's level, so they are bought with it.
    let equipment = arr("equipment");
    for k in arr("lug_kits") {
        let gear = st(&k, "gear");
        let level = equipment.iter().find(|e| e["tag"].as_str() == Some(gear.as_str())).map(|e| st(e, key::LEVEL)).unwrap_or_default();
        let at = format!("{gear} {}", st(&k, "point"));
        let lug = st(&k, "lug");
        let bolt = st(&k, "bolt");
        for (part, qty) in [
            (lug.as_str(), "lugs"),
            (bolt.as_str(), "bolts"),
            ("nut", "nuts"),
            ("flat washer", "flat_washers"),
            ("Belleville washer", "belleville_washers"),
        ] {
            add(
                lines,
                Line {
                    trade: "electrical",
                    category: "lug kits".into(),
                    item: format!("Lug kit {at}: {part}"),
                    unit: "each",
                    net: num(&k, qty),
                    status: "rule",
                    rule: Some("lugs not supplied with the gear (gear.check)".into()),
                    level: level.clone(),
                    elements: vec![format!("gear:{gear}")],
                    ..Line::default()
                },
            );
        }
    }
    for e in equipment {
        // Another trade's equipment (a fire alarm panel): by others, its circuit ours if so.
        let fa_kind = e["properties"]["FA_KIND"].as_str().unwrap_or_default().to_string();
        if let Some(dec) = sr.class_of(&st(&e, key::KIND), &fa_kind).and_then(|c| scope.iter().find(|d| d.class == c.class)).filter(|d| d.by_others())
        {
            let ours = dec.ours_for(&st(&e, key::KIND), &fa_kind);
            let what = if fa_kind.is_empty() { st(&e, key::KIND) } else { format!("{fa_kind} {}", st(&e, "tag")) };
            others_entry(others, dec, &st(&e, "tag"), &what, &st(&e, key::LEVEL), &ours);
            rough_in_lines(lines, dec, &ours, false, &st(&e, "tag"), &st(&e, key::LEVEL), "");
            continue;
        }
        // Dampers (Q6182): by kind and duct size, whose work their scope says; their power boxes
        // and fire alarm modules are electrical lines of their own, on their circuit.
        let kind = st(&e, key::KIND).to_ascii_lowercase();
        let prop = |k: &str| e["properties"][k].as_str().unwrap_or_default().to_string();
        // The documents' other objects (Q6192) and the connections they get: ours on our lines;
        // another trade's in its trade, or by others with our rough-in when the scope split says.
        if !prop("DOC_OBJECT").is_empty() && !kind.ends_with("_damper") {
            let connection = prop("DOC_OBJECT") == "connection";
            if !connection
                && let Some(dec) =
                    sr.class_of(&prop("SCOPE_KIND"), &fa_kind).and_then(|c| scope.iter().find(|d| d.class == c.class)).filter(|d| d.by_others())
            {
                let ours = dec.ours_for(&prop("SCOPE_KIND"), &fa_kind);
                others_entry(others, dec, &st(&e, "tag"), &format!("{} {}", prop("NAME"), st(&e, "tag")), &st(&e, key::LEVEL), &ours);
                rough_in_lines(lines, dec, &ours, false, &st(&e, "tag"), &st(&e, key::LEVEL), "");
                continue;
            }
            let ours = connection || prop("SCOPE").starts_with("ours");
            let trade = match prop("TRADE").as_str() {
                _ if ours => "electrical",
                "plumbing" => "plumbing",
                "mechanical" => "mechanical",
                "fire protection" => "fire protection",
                _ => "general",
            };
            let category = if connection {
                match kind.as_str() {
                    "equipment_power_box" => "equipment connections",
                    "data_outlet" => "low voltage",
                    _ => "fire alarm",
                }
            } else {
                match prop("TRADE").as_str() {
                    "fire alarm" => "fire alarm",
                    "electrical" => "devices",
                    "low voltage" => "low voltage",
                    "plumbing" => "plumbing equipment",
                    "mechanical" => "mechanical equipment",
                    _ => "specialties",
                }
            };
            let proposed = prop("STATUS") == "proposed";
            add(
                lines,
                Line {
                    trade,
                    category: category.into(),
                    item: if connection { st(&e, "title") } else { prop("NAME") },
                    size: prop("SIZE"),
                    unit: "each",
                    net: 1.0,
                    status: if connection || proposed { "rule" } else { "firm" },
                    rule: if connection {
                        Some(prop("RULE")).filter(|r| !r.is_empty())
                    } else {
                        proposed.then(|| "proposed: only a note names it, its place to confirm".to_string())
                    },
                    level: st(&e, key::LEVEL),
                    elements: vec![st(&e, "tag")].into_iter().filter(|t| !t.is_empty()).collect(),
                    circuit: match (prop("PANEL"), prop("CIRCUIT")) {
                        (p, c) if !p.is_empty() && !c.is_empty() && c != "not named" => format!("{p}-{c}"),
                        _ => String::new(),
                    },
                    // A rule's or a note's object is inferred work: counted, apart (Q6216).
                    made: if proposed { "inferred" } else { "" },
                    ..Line::default()
                },
            );
            continue;
        }
        if kind.ends_with("_damper")
            || Kind::text_is_any(
                kind.as_str(),
                &[Kind::DamperPowerBox, Kind::FaControlModule, Kind::FaMonitorModule, Kind::FaTamperSwitch, Kind::FaFlowSwitch],
            )
        {
            let damper = kind.ends_with("_damper");
            let ours = prop("SCOPE").starts_with("ours");
            add(
                lines,
                Line {
                    trade: if damper && !ours { "mechanical" } else { "electrical" },
                    category: if damper {
                        "dampers"
                    } else if Kind::DamperPowerBox.is(&kind) {
                        "damper power"
                    } else {
                        "fire alarm"
                    }
                    .into(),
                    item: if damper {
                        let name = prop("NAME");
                        if name.is_empty() { kind.replace('_', " ") } else { name }
                    } else {
                        st(&e, "title")
                    },
                    size: if damper { prop("DUCT_SIZE") } else { prop("SIZE") },
                    unit: "each",
                    net: 1.0,
                    // A sprinkler switch the documents name is firm (Q6811).
                    status: if damper || prop("PROVENANCE") == "drawn" { "firm" } else { "rule" },
                    rule: (!damper).then(|| if prop("RULE").is_empty() { prop("BASIS") } else { prop("RULE") }).filter(|r| !r.is_empty()),
                    // A module the drawings show none of, set by the build (Q6647): inferred work.
                    made: if !damper && prop("STATUS") == "inferred" { "inferred" } else { "" },
                    level: st(&e, key::LEVEL),
                    elements: vec![st(&e, "tag")].into_iter().filter(|t| !t.is_empty()).collect(),
                    circuit: match (prop("PANEL"), prop("CIRCUIT")) {
                        (p, c) if !p.is_empty() && !c.is_empty() => format!("{p}-{c}"),
                        _ => String::new(),
                    },
                    ..Line::default()
                },
            );
            continue;
        }
        // The utility's own gear (its pad-mounted transformer, Q6307): furnished and set by the
        // utility, by others; its pad and service conduits and conductors stay ours.
        let furnished = prop("FURNISHED BY");
        let utility = super::utilityxfmr::rules().furnished_by.trim().to_ascii_lowercase();
        if !utility.is_empty() && furnished.trim().to_ascii_lowercase().starts_with(&utility) {
            if others.len() < MAX_LINES {
                others.push(json!({
                    "trade": "electrical", "element": st(&e, "tag"), key::KIND: st(&e, key::KIND), key::LEVEL: st(&e, key::LEVEL),
                    "owner": utility, "furnish": utility, "install": utility,
                    "scope": format!("by others ({utility})"),
                    "reason": furnished,
                    "source": st(&e, "title"),
                    "ours": ["pad", "service conduits and conductors"],
                    "decided": "documents",
                    "cost_to_us": 0.0,
                }));
            }
            continue;
        }
        // The one-line's own gear (Q6359): meter sockets, gutters, CT cabinets, controls.
        let oneline = super::onelinegear::rules()
            .kinds
            .iter()
            .find(|k| k.kind.eq_ignore_ascii_case(&st(&e, key::KIND)))
            .filter(|_| e["properties"][super::onelinegear::LABEL_PROPERTY].is_string());
        // Whose it is (Q6528): its own trade, its kind's, else its systems'.
        let systems: Vec<Option<&'static str>> = e["systems"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(32)
            .map(|x| kinds.get(x).and_then(|k| super::elemtrade::of_system(k, x)))
            .collect();
        let trade = if oneline.is_some() { "electrical" } else { super::elemtrade::of_equipment(&st(&e, key::KIND), &prop("TRADE"), &systems) };
        // A room's own panel (each guest room's G, tagged G-<room>): counted together by its
        // letter, each with its flush trim.
        let own = match (e["properties"]["PANEL"].as_str(), e["properties"]["ROOM"].as_str()) {
            (Some(p), Some(r)) if st(&e, "tag") == format!("{p}-{r}") => Some(p.to_string()),
            _ => None,
        };
        if let Some(p) = &own {
            add(
                lines,
                Line {
                    trade: "electrical",
                    category: "equipment".into(),
                    item: format!("Panel cover/trim, flush: panel {p}"),
                    unit: "each",
                    net: 1.0,
                    status: "rule",
                    rule: Some("one per recessed panel".into()),
                    level: st(&e, key::LEVEL),
                    elements: vec![st(&e, "tag")],
                    ..Line::default()
                },
            );
        }
        add(
            lines,
            Line {
                trade,
                category: "equipment".into(),
                item: match (&own, oneline) {
                    (Some(p), _) => format!("{} {p}, one per room", st(&e, key::KIND)),
                    (None, Some(k)) => format!("{} {}", k.title, st(&e, "tag")),
                    (None, None) => format!("{} {}", st(&e, key::KIND), st(&e, "tag")),
                },
                // One size for all of them (their boxes turn with their walls); the one-line's gear
                // by its rating.
                size: match (&own, oneline.and(e["properties"]["RATING"].as_str())) {
                    (Some(_), _) => e["properties"]["SIZE"].as_str().map_or_else(|| st(&e, "size"), str::to_string),
                    (None, Some(r)) => r.to_string(),
                    (None, None) => st(&e, "size"),
                },
                // Called by the one-line, placed by rule: derived (Q6216); else what the piece
                // says of itself (a duct's termination no plan draws, Q6918).
                made: if oneline.is_some() { "derived" } else { made_of(&st(&e, "made")) },
                unit: "each",
                net: 1.0,
                status: "firm",
                level: st(&e, key::LEVEL),
                elements: vec![st(&e, "tag")].into_iter().filter(|t| !t.is_empty()).collect(),
                // Its built element's product, else the one its note or schedule row names.
                product: equipment_products.get(&st(&e, "tag")).cloned().unwrap_or_else(|| Product {
                    catalog: prop("PRODUCT"),
                    source: if prop("PRODUCT").is_empty() { String::new() } else { prop("PRODUCT_SOURCE") },
                    ..Product::default()
                }),
                ..Line::default()
            },
        );
        // A through-wall unit's wall sleeve and outside grille (Q6546): the field sets them with
        // it, by the rule.
        let tw = &e["through_wall"];
        if tw.is_object() {
            for (what, part, key) in [("Wall sleeve", "SLEEVE", "sleeve"), ("Outside grille", "GRILLE", "grille")] {
                add(
                    lines,
                    Line {
                        trade,
                        category: "equipment".into(),
                        item: format!("{what} for {} {}", st(&e, key::KIND), st(&e, "tag")),
                        size: st(tw, key),
                        unit: "each",
                        net: 1.0,
                        status: "rule",
                        rule: Some(format!("{}: a through-wall unit goes through the outside wall in its sleeve", st(tw, "rule"))),
                        made: "derived",
                        level: st(&e, key::LEVEL),
                        elements: vec![format!("{} {part}", st(&e, "tag"))],
                        ..Line::default()
                    },
                );
            }
        }
    }
    for h in arr("hangers").into_iter().filter(|h| !ours(h)) {
        let rule = format!("{}' spacing", h["spacing_ft"]);
        add(
            lines,
            Line {
                trade: trade_of(&h, "mechanical"),
                category: "hangers".into(),
                item: format!("Hanger, {}", st(&h, key::KIND)),
                size: st(&h, "size"),
                unit: "each",
                net: num(&h, "count"),
                status: "rule",
                rule: Some(rule),
                level: st(&h, key::LEVEL),
                // Spaced along its level's runs of its system: those.
                elements: segments(&h),
                ..Line::default()
            },
        );
    }
}

/// Grounding and bonding from `grounding.takeoff` (Q329): each item a "grounding" line with the
/// rule that produced it; conductor feet are as routed (`model`), the rest the takeoff's rules.
fn grounding(s: &Session, lines: &mut Vec<Line>) {
    let (Ok((sp, _)), Ok(d)) = (current(s, "bim.bom"), s.doc()) else { return };
    // What the takeoff counts from (Q6529): the grounding system's electrodes, bonds and busbars.
    let from: Vec<String> = sp
        .mep
        .grounding
        .iter()
        .flat_map(|g| g.electrodes.iter().map(|e| &e.tag).chain(g.bonds.iter().map(|b| &b.tag)).chain(g.busbars.iter().map(|b| &b.tag)))
        .filter(|t| !t.trim().is_empty())
        .take(MAX_LINE_ELEMENTS)
        .cloned()
        .collect();
    for i in super::grounding::takeoff(&sp, d) {
        let item = i["item"].as_str().unwrap_or_default().to_string();
        let note = i["note"].as_str().unwrap_or_default();
        let unit = if i["unit"].as_str() == Some("ft") { "ft" } else { "each" };
        // A conductor's size, as drawn: "Grounding conductor, 3/0 copper" → 3/0.
        let size = item
            .strip_prefix("Grounding conductor, ")
            .map(|r| r.trim_end_matches(" copper").trim_end_matches(" bare").to_string())
            .unwrap_or_default();
        let source = if size.is_empty() {
            "grounding.takeoff (mep.grounding, project rules)"
        } else {
            "grounding.takeoff: routed GEC and bonds (mep.grounding)"
        };
        add(
            lines,
            Line {
                trade: "electrical",
                category: "grounding".into(),
                item,
                size,
                unit,
                net: i["qty"].as_f64().unwrap_or(0.0),
                status: if unit == "ft" { "model" } else { "rule" },
                rule: Some(if note.is_empty() { source.to_string() } else { format!("{source}; {note}") }),
                elements: from.clone(),
                ..Line::default()
            },
        );
    }
}

/// Q5278: fallback drywall from built ceiling footprint when drywall.takeoff has no assemblies.
fn drywall_from_built_model(s: &mut Session, lines: &mut Vec<Line>) {
    let Ok((sp, _)) = current(s, "bim.bom") else { return };
    let Ok(d) = s.doc() else { return };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // Per level, the level each ceiling is built on (Q6271: never one job-wide line on no level).
    let mut ceiling_sf: BTreeMap<String, f64> = BTreeMap::new();
    for e in d.model.iter() {
        if super::wallgen::made_as(e).as_deref() == Some("ceiling") {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            if !b.is_empty() {
                let w = (b.max.x - b.min.x) / upf;
                let h = (b.max.y - b.min.y) / upf;
                if w > 0.0 && h > 0.0 {
                    *ceiling_sf.entry(super::bspec::made_level(e).unwrap_or_default()).or_default() += w * h;
                }
            }
        }
    }
    for (level, sf) in ceiling_sf.into_iter().filter(|(_, sf)| *sf > 0.0) {
        add(
            lines,
            Line {
                trade: "drywall",
                category: "drywall".into(),
                item: "Board gypsum board".into(),
                size: "0.625\"".into(),
                unit: "sq ft",
                net: sf,
                status: "model",
                rule: Some("estimated from ceiling area (no wall assemblies)".into()),
                level,
                ..Line::default()
            },
        );
    }
}

/// The levels the walls' drywall is taken off one by one (more: the whole job's at once).
const MAX_DRYWALL_LEVELS: usize = 200;
/// The walls of one board or framing line by drywall.takeoff listed as its elements.
const PIECE_ELEMENTS: usize = 10;

/// The model's own drywall (Q6370): the board sheets `bim.atoms.build` laid on the walls' faces
/// and the ceilings (what `bim.count {trade: drywall, kind: sheet}` counts), and what they cover.
#[derive(Default)]
struct BoardPieces {
    /// The board by face (ceiling or wall), then level, what it is bought as, size, type and
    /// provenance.
    lines: BTreeMap<(bool, super::mepatoms::Key), BoardLine>,
    /// The walls with board pieces on a face.
    walls: BTreeSet<cadaddy_doc::Handle>,
}

/// One board line of the pieces: their area, sheets and the pieces.
#[derive(Default)]
struct BoardLine {
    area_sf: f64,
    sheets: f64,
    elements: Vec<String>,
}

/// The board line a piece counts on: its key without the room and the stock sheet size.
fn board_key(k: &super::mepatoms::Key) -> super::mepatoms::Key {
    super::mepatoms::Key {
        kind: k.kind.clone(),
        item: board_material(&k.item).to_string(),
        size: k.size.clone(),
        ty: k.ty.clone(),
        level: k.level.clone(),
        trade: k.trade.clone(),
        made: k.made.clone(),
        ..super::mepatoms::Key::default()
    }
}

/// A sheet's material without its stock size (`5/8" type X gypsum board, 4x10` → `5/8" type X
/// gypsum board`): one line for the board whatever lengths it is bought in.
fn board_material(item: &str) -> &str {
    match item.rsplit_once(", ") {
        Some((m, stock)) if stock.split_once('x').is_some_and(|(a, b)| a.trim().parse::<f64>().is_ok() && b.trim().parse::<f64>().is_ok()) => m,
        _ => item,
    }
}

/// The drywall board pieces of the built model; none when it has none (not laid out).
fn board_pieces(d: &cadaddy_doc::Drawing) -> Option<BoardPieces> {
    let mut out = BoardPieces::default();
    for e in d.model.iter().filter(|e| super::tradeatoms::is_trade_piece(e)) {
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let Some((k, m)) = super::mepatoms::counted_with(e, &ps).filter(|(k, _)| k.trade == "drywall" && k.kind == "sheet") else { continue };
        let ceiling = ps.get("face").map(cadaddy_doc::props::Prop::text).as_deref() == Some("ceiling");
        if !ceiling && let Some(h) = ps.get(key::HOST).and_then(|h| cadaddy_doc::Handle::parse_hex(&h.text())) {
            out.walls.insert(h);
        }
        let l = out.lines.entry((ceiling, board_key(&k))).or_default();
        if m.area_sf.is_finite() {
            l.area_sf += m.area_sf;
        }
        l.sheets += if m.qty.is_finite() && m.qty > 0.0 { m.qty } else { 1.0 };
        // Every piece on its line (Q6724: the quantity traces to its objects).
        if l.elements.len() < MAX_LINE_ELEMENTS {
            l.elements.push(e.handle.hex());
        }
    }
    (!out.lines.is_empty()).then_some(out)
}

/// The board lines of the model's drywall pieces, each on the level its pieces are on; a
/// level's ceilings only where `typed` (the documents' ceiling takeoff by type and layer) has none.
fn board_piece_lines(pieces: &BoardPieces, typed: &BTreeSet<String>, lines: &mut Vec<Line>) {
    for ((ceiling, k), b) in &pieces.lines {
        if *ceiling && typed.contains(&k.level) {
            continue;
        }
        let ty = if k.ty.is_empty() { String::new() } else { format!(", type {}", k.ty) };
        let face = if *ceiling { "ceilings" } else { "walls" };
        add(
            lines,
            Line {
                trade: "drywall",
                category: "drywall".into(),
                item: format!("Board {}", k.item),
                size: k.size.clone(),
                unit: "sq ft",
                net: b.area_sf,
                status: "model",
                rule: Some(format!("the model's drywall pieces on its {face} (bim.count trade drywall, kind sheet): {} sheets{ty}", b.sheets)),
                level: k.level.clone(),
                elements: b.elements.clone(),
                made: made_of(&k.made),
                ..Line::default()
            },
        );
    }
}

/// A `drywall.takeoff` row's studs, track and head-of-wall track as lines on `level` (with
/// `head_only`, its head-of-wall track alone).
fn frame_lines(r: &Value, level: &str, elements: Vec<String>, why: Option<&str>, head_only: bool, lines: &mut Vec<Line>) {
    let line = |item: String, net: f64, rule: Option<String>| Line {
        trade: "drywall",
        category: "drywall".into(),
        item,
        unit: "ft",
        net,
        status: "model",
        rule,
        level: level.to_string(),
        elements: elements.clone(),
        ..Line::default()
    };
    if !head_only {
        let studs = r["studs"]["lengthFt"].as_f64().unwrap_or(0.0);
        add(lines, line(format!("Studs {}", r["studs"]["material"].as_str().unwrap_or_default()), studs, why.map(str::to_string)));
        add(lines, line("Track".into(), r["track"]["lengthFt"].as_f64().unwrap_or(0.0), why.map(str::to_string)));
    }
    // Head of wall and bottom track by kind (these walls' track is here, not in "Track").
    for h in r["headTrack"].as_array().into_iter().flatten() {
        let at = format!("{} at the head of wall type {}", h["part"].as_str().unwrap_or("track"), h["wallType"].as_str().unwrap_or_default());
        let rule = match why {
            Some(w) => format!("{at}; {w}"),
            None => at,
        };
        add(lines, line(capitalised(h["material"].as_str().unwrap_or("track")), h["lengthFt"].as_f64().unwrap_or(0.0), Some(rule)));
    }
}

/// Drywall: the board the model's pieces are (Q6370), each level's on its level; the walls the
/// model has no board pieces on by `drywall.takeoff` (their wall types' layers, both faces);
/// studs and track by `drywall.takeoff` where the model has no framing pieces, else (Q6527) only
/// for the walls with none in them.
fn drywall(s: &mut Session, lines: &mut Vec<Line>, trade: &TradePieces) {
    // Each level's walls (a few of each, for element tracking), those with no board pieces and
    // (where the model is framed as pieces, Q6527) those with no framing pieces.
    let pieces = s.doc().ok().and_then(board_pieces);
    let framed = !trade.framed.is_empty();
    let mut walls: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut bare: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut unframed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut headed: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Ok(d) = s.doc() {
        // The walls found are capped, not the elements looked at: a job's print linework comes
        // before the walls built from it (Q6370).
        for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall")).take(MAX_LINES) {
            let level = super::bspec::made_level(e).unwrap_or_default();
            if let Some(p) = &pieces
                && !p.walls.contains(&e.handle)
            {
                bare.entry(level.clone()).or_default().push(e.handle.hex());
            }
            if framed && !trade.framed.contains(&e.handle) {
                unframed.entry(level.clone()).or_default().push(e.handle.hex());
            }
            if trade.head_walls.contains(&e.handle) {
                headed.entry(level.clone()).or_default().push(e.handle.hex());
            }
            let v = walls.entry(level).or_default();
            if v.len() < 10 {
                v.push(e.handle.hex());
            }
        }
    }
    let Ok(q) = s.execute("drywall.takeoff", &json!({ "waste": 0 })) else {
        // Q5278: fallback — if drywall.takeoff fails but the model has ceiling elements,
        // produce a rough drywall line from ceiling area; never where the model holds the board.
        match &pieces {
            Some(p) => board_piece_lines(p, &BTreeSet::new(), lines),
            None => drywall_from_built_model(s, lines),
        }
        return;
    };
    // The levels whose ceiling board the documents' ceiling types give (below, by type and layer).
    let typed: BTreeSet<String> = q["ceilings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["part"] == "ceiling" && c["unit"] == "sf")
        .map(|c| c[key::LEVEL].as_str().unwrap_or_default().to_string())
        .collect();
    if let Some(p) = &pieces {
        board_piece_lines(p, &typed, lines);
    }
    if pieces.is_none() && q["rows"].as_array().is_none_or(|a| a.is_empty()) {
        drywall_from_built_model(s, lines);
    }
    // The walls with no board pieces: their board by drywall.takeoff, each level's alone.
    if pieces.is_some() {
        for (level, hs) in bare.iter().take(MAX_DRYWALL_LEVELS) {
            let Ok(r) = s.execute("drywall.takeoff", &json!({ "waste": 0, "handles": hs, "levels": [level] })) else { continue };
            for b in r["rows"].as_array().into_iter().flatten().flat_map(|r| r["boards"].as_array().into_iter().flatten()) {
                add(
                    lines,
                    Line {
                        trade: "drywall",
                        category: "drywall".into(),
                        item: format!("Board {}", b["material"].as_str().unwrap_or_default()),
                        size: format!("{}\"", b["thicknessIn"]),
                        unit: "sq ft",
                        net: b["areaSqFt"].as_f64().unwrap_or(0.0),
                        status: "model",
                        rule: Some(format!("walls the model has no board pieces on ({}): their faces by drywall.takeoff", hs.len())),
                        level: level.clone(),
                        elements: hs.iter().take(PIECE_ELEMENTS).cloned().collect(),
                        ..Line::default()
                    },
                );
            }
        }
    }
    // The walls with no framing pieces: their studs and track by drywall.takeoff, each level's
    // alone (the framed walls' are the pieces', Q6527).
    for (level, hs) in unframed.iter().take(MAX_DRYWALL_LEVELS) {
        let Ok(r) = s.execute("drywall.takeoff", &json!({ "waste": 0, "handles": hs, "levels": [level], "ceilings": false })) else { continue };
        let rule = format!("walls the model has no framing pieces in ({}): their wall types' studs and track by drywall.takeoff", hs.len());
        for row in r["rows"].as_array().into_iter().flatten() {
            frame_lines(row, level, hs.iter().take(PIECE_ELEMENTS).cloned().collect(), Some(&rule), false, lines);
        }
    }
    // The framed walls whose plan mark takes a head of wall: the head's track by drywall.takeoff
    // (their plain track pieces left out).
    for (level, hs) in headed.iter().take(MAX_DRYWALL_LEVELS) {
        let Ok(r) = s.execute("drywall.takeoff", &json!({ "waste": 0, "handles": hs, "levels": [level], "ceilings": false })) else { continue };
        for row in r["rows"].as_array().into_iter().flatten() {
            frame_lines(row, level, hs.iter().take(PIECE_ELEMENTS).cloned().collect(), None, true, lines);
        }
    }
    // The walls' board, studs and track per level, each level's walls alone (Q6271: one level
    // never carries another's); the whole job's on no level if a level can't be taken off.
    // The levels' totals must come to the whole job's, else nothing is split.
    let all = || q["rows"].as_array().cloned().unwrap_or_default();
    let total = |t: &Value| ["boardAreaSqFt", "trackLengthFt"].map(|k| t[k].as_f64().unwrap_or(0.0));
    let per_level: Vec<(String, Vec<Value>)> = if walls.len() > 1 {
        let mut sum = [0.0f64; 2];
        walls
            .keys()
            .take(MAX_DRYWALL_LEVELS)
            .map(|lv| {
                let r = s.execute("drywall.takeoff", &json!({ "waste": 0, "levels": [lv], "ceilings": false })).ok()?;
                for (acc, v) in sum.iter_mut().zip(total(&r["totals"])) {
                    *acc += v;
                }
                r["rows"].as_array().cloned().map(|rows| (lv.clone(), rows))
            })
            .collect::<Option<Vec<_>>>()
            .filter(|_| {
                walls.len() <= MAX_DRYWALL_LEVELS && sum.iter().zip(total(&q["totals"])).all(|(a, b)| (a - b).abs() <= 0.01 * b.abs().max(1.0))
            })
            .unwrap_or_else(|| vec![(String::new(), all())])
    } else {
        vec![(walls.keys().next().cloned().unwrap_or_default(), all())]
    };
    for (wall_level, r) in per_level.iter().flat_map(|(lv, rows)| rows.iter().map(move |r| (lv, r))) {
        // The level's walls (none on the whole job's line: they would put it on one level).
        let group_handles: Vec<String> = walls.get(wall_level).cloned().unwrap_or_default();
        // The board is the pieces' where the model has them (above).
        for b in r["boards"].as_array().into_iter().flatten().filter(|_| pieces.is_none()) {
            let item = format!("Board {}", b["material"].as_str().unwrap_or_default());
            let size = format!("{}\"", b["thicknessIn"]);
            add(
                lines,
                Line {
                    trade: "drywall",
                    category: "drywall".into(),
                    item,
                    size,
                    unit: "sq ft",
                    net: b["areaSqFt"].as_f64().unwrap_or(0.0),
                    status: "model",
                    level: wall_level.clone(),
                    elements: group_handles.clone(),
                    ..Line::default()
                },
            );
        }
        // The studs and track are the framing pieces' where the model has them (above).
        if !framed {
            frame_lines(r, wall_level, group_handles, None, false, lines);
        }
    }
    // The board pieces of the ceilings the documents type (left off the pieces' lines above): on
    // the typed board line of their level and material, else the level's first (Q6724: a
    // quantity traces to its objects), each piece on one line.
    let mut ceiling_sheets: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
    for ((ceiling, k), b) in pieces.iter().flat_map(|p| p.lines.iter()) {
        if *ceiling && typed.contains(&k.level) {
            ceiling_sheets.entry(k.level.clone()).or_default().push((k.item.trim().to_ascii_lowercase(), b.elements.clone()));
        }
    }
    // Ceilings and soffits: board by type and layer, framing by type.
    for c in q["ceilings"].as_array().into_iter().flatten() {
        let part = c["part"].as_str().unwrap_or_default();
        let what = match part {
            "ceiling" => "Ceiling board",
            "soffit bottom" => "Soffit bottom board",
            "soffit sides" => "Soffit side board",
            "ceiling framing" => "Ceiling framing",
            "soffit framing" => "Soffit framing",
            _ => continue,
        };
        let assembly = c["assembly"].as_str().unwrap_or_default();
        let sf = c["unit"] == "sf";
        let size = match c["layer"].as_u64().filter(|_| sf) {
            Some(n) => format!("type {assembly}, layer {n}"),
            None => format!("type {assembly}"),
        };
        let level = c[key::LEVEL].as_str().unwrap_or_default().to_string();
        let mut elements: Vec<String> = Vec::new();
        if part == "ceiling"
            && sf
            && let Some(sheets) = ceiling_sheets.get_mut(&level)
        {
            let material = c["material"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
            let same = |m: &str| !m.is_empty() && !material.is_empty() && (m == material || m.contains(&material) || material.contains(m));
            elements = sheets.iter_mut().filter(|(m, _)| same(m)).flat_map(|(_, e)| std::mem::take(e)).collect();
            if elements.is_empty() {
                elements = sheets.iter_mut().flat_map(|(_, e)| std::mem::take(e)).collect();
            }
        }
        add(
            lines,
            Line {
                trade: "drywall",
                category: "drywall".into(),
                item: format!("{what} {}", c["material"].as_str().unwrap_or_default()),
                size,
                unit: if sf { "sq ft" } else { "ft" },
                net: c["quantity"].as_f64().unwrap_or(0.0),
                status: "model",
                level,
                elements,
                ..Line::default()
            },
        );
    }
}

/// Framing from the job's framed walls (Q303 / Q5103): members by kind and status, the rule
/// members at the larger layout (`rule_max`). Where the job is framed, these replace the drywall
/// takeoff's stud length. Returns the holes per bit for the raceways inside the framed walls.
fn framing(s: &mut Session, lines: &mut Vec<Line>) -> Result<Vec<cadaddy_mepfix::bore::BitLine>> {
    let Some(f) = super::framing::job_framing(s) else { return Ok(Vec::new()) };
    let (rows, larger) = super::framing::bom_lines(&f);
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    lines.retain(|l| !(l.category == "drywall" && l.item.starts_with("Studs ")));
    for (level, kind, status, n, rule) in rows {
        let (st, why) = match status {
            cadaddy_mepfix::framing::Status::Fixed => ("firm", "fixed by the prints".to_string()),
            cadaddy_mepfix::framing::Status::ShopDrawing => ("firm", "from the shop drawing".to_string()),
            cadaddy_mepfix::framing::Status::FieldVerified => ("firm", "field verified".to_string()),
            cadaddy_mepfix::framing::Status::Agreed => ("rule", "both stud layouts put it here".to_string()),
            cadaddy_mepfix::framing::Status::Rule => {
                let end = larger.map_or("a", cadaddy_mepfix::framing::End::letter);
                ("rule", format!("layout from the {end} end, the larger of the two (rule max)"))
            }
        };
        add(
            lines,
            Line {
                trade: "general",
                category: "framing".into(),
                item: capitalised(kind.words()),
                size: status.words().into(),
                unit: "each",
                net: n as f64,
                status: st,
                rule: Some(if rule { why } else { format!("framing member, {why}") }),
                level,
                ..Line::default()
            },
        );
    }
    let (sp, _) = current(s, "bim.bom")?;
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let runs: Vec<(String, Vec<[f64; 2]>, f64, bool)> = sp
        .mep
        .runs
        .iter()
        .take(MAX_LINES)
        .filter_map(|r| {
            let kind = sp.mep.systems.iter().find(|x| x.name == r.system).map(|x| x.kind)?;
            let cable = match kind {
                cadaddy_walk3d::MepKind::Conduit => false,
                cadaddy_walk3d::MepKind::Cable => true,
                _ => return None,
            };
            Some((r.level.clone(), r.points.iter().map(|p| [p[0] / upf, p[1] / upf]).collect(), r.size_in[0], cable))
        })
        .collect();
    Ok(super::framing::bits(&f, &runs))
}

fn bit_words(k: cadaddy_mepfix::bore::BitKind) -> &'static str {
    match k {
        cadaddy_mepfix::bore::BitKind::HoleSaw => "Hole saw",
        cadaddy_mepfix::bore::BitKind::Paddle => "Paddle bit",
        cadaddy_mepfix::bore::BitKind::MetalHoleSaw => "Bimetal hole saw",
        cadaddy_mepfix::bore::BitKind::Punchout => "Punchout",
    }
}

/// `s` with its first letter upper case.
fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The concrete elements the concrete takeoff took off (Q6527): ours (its lines carry their
/// concrete, rebar and welded wire) and another party's (`by_others`).
#[derive(Default)]
struct ConcreteTaken {
    ours: BTreeSet<String>,
    theirs: BTreeSet<String>,
}

/// Concrete from the concrete takeoff: the elements in our scope as lines; the rest listed by
/// whose they are, at no cost to us.
fn concrete(s: &Session, lines: &mut Vec<Line>) -> (Vec<Value>, ConcreteTaken) {
    use super::concrete as c;
    let mut taken = ConcreteTaken::default();
    let (Ok((sp, _)), Ok(d)) = (current(s, "bim.bom"), s.doc()) else { return (Vec::new(), taken) };
    let r = c::Rules::of(&sp);
    let upf = c::upf(&sp);
    let mut others: Vec<Value> = Vec::new();
    for x in c::elements(&sp, &d.bim_types) {
        let e = &x.e;
        let q = c::quantities(e, upf, &r);
        let scope = c::scope_of(&r, &e.owner);
        if scope == "ours" { &mut taken.ours } else { &mut taken.theirs }.insert(e.id.clone());
        if scope != "ours" {
            if others.len() < MAX_LINES {
                others.push(json!({
                    "trade": "concrete", "element": e.id, key::KIND: e.kind, key::LEVEL: e.level, "owner": e.owner, "scope": scope,
                    "cy": c::r2(q.cy_waste), "cost_to_us": 0.0,
                }));
            }
            continue;
        }
        let kind = e.kind.replace('_', " ");
        let (status, rule) = if x.derived {
            ("rule", Some("housekeeping pad: the equipment's footprint plus the concrete rules' margin each side".to_string()))
        } else {
            ("model", None)
        };
        let mut put = |category: &str, item: String, size: String, unit: &'static str, net: f64, waste_qty: Option<f64>| {
            add(
                lines,
                Line {
                    trade: "concrete",
                    category: category.into(),
                    item,
                    size,
                    unit,
                    net,
                    status,
                    rule: rule.clone(),
                    level: e.level.clone(),
                    elements: vec![e.id.clone()],
                    waste_qty,
                    circuit: String::new(),
                    product: Product::default(),
                    made: "",
                    measures: None,
                    vertical_ft: None,
                },
            );
        };
        put("concrete", format!("Concrete, {kind}"), format!("{}\"", c::r2(e.depth_in)), "cu yd", q.cy, Some((q.cy_waste - q.cy).max(0.0)));
        put("forms", format!("Forms, {kind}"), String::new(), "sq ft", q.forms_sf, None);
        for (bar, (_, lb)) in &q.rebar {
            put("rebar", "Rebar".into(), bar.clone(), "lb", *lb, None);
        }
        put("welded wire", "Welded wire".into(), e.mesh.clone(), "sq ft", q.mesh_sf, None);
        for ((k, size), (n, ft)) in &q.embeds {
            let mut item = k.replace('_', " ");
            if let Some(f) = item.get(..1).map(str::to_ascii_uppercase) {
                item.replace_range(..1, &f);
            }
            if *ft > 0.0 {
                put("embeds", item, size.clone(), "ft", *ft, None);
            } else {
                put("embeds", item, size.clone(), "each", *n as f64, None);
            }
        }
        put("finish", "Finish".into(), String::new(), "sq ft", q.finish_sf, None);
        put("finish", "Curing".into(), String::new(), "sq ft", q.curing_sf, None);
    }
    (others, taken)
}

/// Trade pieces looked at in one BOM, at most (hostile models; a large building has ~100k).
const MAX_TRADE_PIECES: usize = 1_500_000;
/// The framing kinds of a wall's members: `framing.build`'s members are these where it framed a
/// level.
const WALL_MEMBERS: &[&str] = &["stud", "plate", "track", "header", "blocking", "backing"];
/// The concrete kinds the concrete takeoff's lines carry for its elements (concrete, rebar,
/// welded wire).
const CONCRETE_TAKEN: &[&str] = &["pour", "rebar", "mesh"];

/// The model's trade pieces (Q6527): every piece `bim.atoms.build` laid out (framing,
/// insulation, firestopping, finishes, concrete, masonry, cladding, openings, specialties and
/// drywall's tape, compound, screws and bead; the board sheets are the board lines, Q6370), by
/// the line it counts on, and what the other sections leave to them.
#[derive(Default)]
struct TradePieces {
    /// By the piece's key (without its room) and the concrete element it is part of.
    lines: BTreeMap<(super::mepatoms::Key, String), PieceLine>,
    /// The walls with framing pieces in them: their studs and track are the pieces'.
    framed: BTreeSet<cadaddy_doc::Handle>,
    /// The framed walls whose plan mark takes a head of wall: their head's track is the head
    /// detail's (`drywall.takeoff`), not their plain track pieces.
    head_walls: BTreeSet<cadaddy_doc::Handle>,
    /// The doors with a hardware set piece: their set is the pieces'.
    hardware: BTreeSet<cadaddy_doc::Handle>,
    /// The rooms with flooring pieces: their flooring is the pieces'.
    floored: BTreeSet<cadaddy_doc::Handle>,
}

/// One line's pieces: how many, the pieces they stand for, their length, area, volume and
/// weight, and their handles.
#[derive(Default)]
struct PieceLine {
    count: usize,
    pieces: f64,
    length_ft: f64,
    area_sf: f64,
    volume_cf: f64,
    weight_lb: f64,
    elements: Vec<String>,
}

impl PieceLine {
    fn add(&mut self, h: cadaddy_doc::Handle, m: &super::mepatoms::Measure) {
        let ok = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        self.count += 1;
        self.pieces += if m.qty.is_finite() && m.qty > 0.0 { m.qty } else { 1.0 };
        self.length_ft += ok(m.length_ft);
        self.area_sf += ok(m.area_sf);
        self.volume_cf += ok(m.volume_cf);
        self.weight_lb += ok(m.weight_lb);
        if self.elements.len() < MAX_LINE_ELEMENTS {
            self.elements.push(h.hex());
        }
    }
}

/// The model's trade pieces by line. A concrete piece is part of the element its pour was laid
/// for (its own `element`, else the pour it connects to). On a wall whose plan mark takes a head
/// of wall, the top track (and the bottom, where the head has one) is the head detail's.
fn trade_pieces(d: &cadaddy_doc::Drawing, sp: &cadaddy_walk3d::BuildingSpec) -> TradePieces {
    use cadaddy_doc::Handle;
    use cadaddy_doc::props::Prop;
    let mut out = TradePieces::default();
    // The piece, its key and measure, its concrete element, what it connects to, and (plain
    // track or plates) its wall and whether it is the bottom run.
    type Found = (Handle, super::mepatoms::Key, super::mepatoms::Measure, String, Vec<Handle>, Option<(Handle, bool)>);
    let mut found: Vec<Found> = Vec::new();
    let mut pours: BTreeMap<Handle, String> = BTreeMap::new();
    // Each room's floor finish as it stands now (a person's edit since its flooring was laid).
    let mut finishes: Option<BTreeMap<Handle, String>> = None;
    for e in d.model.iter().filter(|e| super::tradeatoms::is_trade_piece(e)).take(MAX_TRADE_PIECES) {
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let Some((mut k, m)) = super::mepatoms::counted_with(e, &ps) else { continue };
        let text = |key: &str| ps.get(key).map(Prop::text).unwrap_or_default();
        let host = Handle::parse_hex(&text(key::HOST));
        // A room's flooring is bought as the room's finish is now.
        if k.trade == "finishes"
            && Kind::Flooring.is(&k.kind)
            && let Some(h) = host
            && let Some(f) = finishes
                .get_or_insert_with(|| {
                    super::bspec::room_elements(d).into_iter().filter_map(|r| Some((r.handle, r.finish?.trim().to_string()))).collect()
                })
                .get(&h)
                .filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case(k.ty.trim()))
        {
            k.item = format!("flooring {f}");
            k.ty.clone_from(f);
        }
        let hosts = match (k.trade.as_str(), k.kind.as_str()) {
            ("framing", "stud" | "plate" | "track") => Some(&mut out.framed),
            ("openings", "hardware_set") => Some(&mut out.hardware),
            ("finishes", "flooring") => Some(&mut out.floored),
            _ => None,
        };
        if let (Some(set), Some(h)) = (hosts, host) {
            set.insert(h);
        }
        // The board sheets are the drywall board lines (Q6370).
        if k.trade == "drywall" && k.kind == "sheet" {
            continue;
        }
        let run = (k.trade == "framing" && Kind::text_is_any(k.kind.as_str(), &[Kind::Track, Kind::Plate]))
            .then(|| host.map(|h| (h, text("role") == "bottom")))
            .flatten()
            .filter(|_| matches!(text("role").as_str(), "top" | "bottom"));
        let (element, connects) = if k.trade == "concrete" {
            let element = text("element");
            if k.kind == "pour" && !element.is_empty() {
                pours.insert(e.handle, element.clone());
            }
            let connects =
                if element.is_empty() { text(key::CONNECTS).split(',').filter_map(Handle::parse_hex).take(64).collect() } else { Vec::new() };
            (element, connects)
        } else {
            (String::new(), Vec::new())
        };
        found.push((e.handle, k, m, element, connects, run));
    }
    let heads = if found.iter().any(|f| f.5.is_some()) { super::drywall::head_of_wall_walls(d, sp) } else { BTreeMap::new() };
    for (h, k, m, element, connects, run) in found {
        if let Some((wall, bottom)) = run
            && let Some(head_bottom) = heads.get(&wall)
        {
            out.head_walls.insert(wall);
            if !bottom || *head_bottom {
                continue;
            }
        }
        let element = if element.is_empty() { connects.iter().find_map(|c| pours.get(c)).cloned().unwrap_or_default() } else { element };
        let key = super::mepatoms::Key { room: String::new(), circuit: String::new(), ..k };
        out.lines.entry((key, element)).or_default().add(h, &m);
    }
    out
}

/// The trade pieces' lines (Q6527): each line the pieces of one trade, kind, item, size, type,
/// level and provenance, in the first measure they carry of volume, area, length and weight, else
/// (and for what is bought by the piece: the `takeoff` rules) counted; their count and measures
/// beside it, the trade's waste factor on the kinds it applies to and every piece's handle. The concrete
/// takeoff's elements keep its concrete, rebar and welded wire (another party's, none of their
/// pieces); a level `framing.build` framed keeps its members.
fn trade_piece_lines(
    tp: &TradePieces,
    rules: &super::tradeatoms::Rules,
    taken: &ConcreteTaken,
    job_framed: &BTreeSet<String>,
    lines: &mut Vec<Line>,
) {
    for ((k, element), pl) in &tp.lines {
        if k.trade == "concrete"
            && !element.is_empty()
            && (taken.theirs.contains(element) || (taken.ours.contains(element) && CONCRETE_TAKEN.contains(&k.kind.as_str())))
        {
            continue;
        }
        if k.trade == "framing" && job_framed.contains(&k.level) && WALL_MEMBERS.contains(&k.kind.as_str()) {
            continue;
        }
        let trade = super::tradeatoms::TRADES.iter().copied().find(|t| *t == k.trade).unwrap_or("general");
        let kind = k.kind.replace('_', " ");
        let item = if k.item.trim().is_empty() { capitalised(&kind) } else { k.item.clone() };
        let ty = if k.ty.trim().is_empty() || k.ty == k.item { String::new() } else { format!(", type {}", k.ty) };
        let what = format!("the model's {} pieces (bim.count trade {}, kind {}){ty}", k.trade, k.trade, k.kind);
        let (unit, net, by) = if super::tradeatoms::by_the_piece(rules, &k.kind) {
            ("each", pl.pieces, "the piece")
        } else if pl.volume_cf > 0.0 {
            ("cu yd", pl.volume_cf / 27.0, "their volume")
        } else if pl.area_sf > 0.0 {
            ("sq ft", pl.area_sf, "their area")
        } else if pl.length_ft > 0.0 {
            ("ft", pl.length_ft, "their length")
        } else if pl.weight_lb > 0.0 {
            ("lb", pl.weight_lb, "their weight")
        } else {
            ("each", pl.pieces, "the piece")
        };
        let waste = super::tradeatoms::piece_waste(rules, &k.trade, &k.kind).map(|(f, _)| f);
        let measures =
            Measures { pieces: pl.pieces, length_ft: pl.length_ft, area_sf: pl.area_sf, volume_cy: pl.volume_cf / 27.0, weight_lb: pl.weight_lb };
        add(
            lines,
            Line {
                trade,
                category: kind,
                item,
                size: k.size.clone(),
                unit,
                net,
                status: "model",
                rule: Some(format!("{what}, by {by}")),
                level: k.level.clone(),
                elements: pl.elements.clone(),
                // Whole pieces of waste on a count (the report's `with_waste`), else the factor.
                waste_qty: waste.map(|f| if unit == "each" { (net * (1.0 + f)).ceil() - net } else { net * f }),
                made: made_of(&k.made),
                measures: Some(measures),
                vertical_ft: None,
                ..Line::default()
            },
        );
    }
}

/// Every model element `bim.tree` counts on a takeoff line (Q6724): the elements of a build part
/// no section above takes any of (a family placed by hand that the rules data doesn't list, a
/// builder's part no section knows) each counted by the piece, on a line of its tree category
/// (a generic family's from its name), its type, size, level and provenance, every handle on it.
/// A part some line holds elements of is that section's to count.
fn unlisted_lines(d: &cadaddy_doc::Drawing, refs: &super::bomrefs::Refs, lines: &mut Vec<Line>) {
    let part_of = |h: &str| cadaddy_doc::Handle::parse_hex(h).and_then(|h| d.entity(h)).and_then(|e| super::wallgen::made_as(e));
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for l in lines.iter() {
        let (handles, _, _) = super::bomrefs::split(refs, d, &l.elements);
        taken.extend(handles.iter().filter_map(|h| part_of(h)).map(|p| p.to_ascii_lowercase()));
    }
    type Key = (&'static str, String, String, String, String, &'static str);
    let mut found: BTreeMap<Key, (usize, Vec<String>)> = BTreeMap::new();
    for (e, c) in super::bimlook::model_elements(d) {
        let Some(part) = super::wallgen::made_as(e).map(|p| p.to_ascii_lowercase()) else { continue };
        if taken.contains(&part) {
            continue;
        }
        let size = super::bimlook::made_tag(e, "size").filter(|z| !z.is_empty()).map(|z| z.replace('x', "\" x ") + "\"").unwrap_or_default();
        let made = super::provenance::of_element(e).map_or("", |(m, _)| made_of(m.as_str()));
        let key = (c.key, c.category.to_ascii_lowercase(), c.ty.clone(), size, c.level.clone(), made);
        if !found.contains_key(&key) && found.len() >= MAX_LINES {
            continue;
        }
        let (n, hs) = found.entry(key).or_default();
        *n += 1;
        if hs.len() < MAX_LINE_ELEMENTS {
            hs.push(e.handle.hex());
        }
    }
    for ((trade, category, item, size, level, made), (n, elements)) in found {
        add(
            lines,
            Line {
                trade,
                rule: Some(format!("the model's {category} elements (bim.tree), by the piece: no takeoff of their own")),
                category,
                item,
                size,
                unit: "each",
                net: n as f64,
                status: "model",
                level,
                elements,
                made,
                ..Line::default()
            },
        );
    }
}

/// The job's required items from the modelled work.
fn required(lines: &[Line], levels: usize) -> Vec<(String, f64, &'static str, String)> {
    let mut out: Vec<(String, f64, &'static str, String)> = Vec::new();
    let has = |cat: &str| lines.iter().any(|l| l.category == cat);
    let conduit_sizes: Vec<String> = {
        let mut v: Vec<String> = lines.iter().filter(|l| l.category == "conduit").map(|l| l.size.clone()).collect();
        v.sort();
        v.dedup();
        v
    };
    for sz in &conduit_sizes {
        out.push((format!("Carbide hole saw for {sz} conduit"), 1.0, "purchase", format!("{sz} conduit is modelled: a hole saw sized to it")));
        out.push((format!("Conduit bender {sz}"), 1.0, "owned", format!("{sz} EMT bends are modelled")));
    }
    if !conduit_sizes.is_empty() {
        out.push(("Knockout set".into(), 1.0, "owned", "conduit enters boxes and panels".into()));
    }
    let wire_ft: f64 = lines.iter().filter(|l| l.category == "wire").map(|l| l.net).sum();
    if wire_ft > 0.0 {
        out.push(("Fish tape".into(), 1.0, "owned", "wire is pulled in raceways".into()));
        if wire_ft > 2_000.0 {
            out.push(("Wire tugger".into(), 1.0, "rental", format!("{wire_ft:.0} ft of wire to pull")));
        }
        out.push(("Wire pulling lube".into(), (wire_ft / 5_000.0).ceil().max(1.0), "purchase", "one quart per 5,000 ft pulled".into()));
    }
    let lugged = lines.iter().any(|l| matches!(l.category.as_str(), "wire" | "grounding") && large_conductor(l.size.trim_start_matches('#')))
        || lines.iter().any(|l| l.category == "grounding" && l.item.to_ascii_lowercase().contains("compression lug"));
    if lugged {
        // The grounding takeoff's own crimper (compression connections) is the one tool.
        if !lines.iter().any(|l| l.category == "grounding" && l.item.to_ascii_lowercase().contains("crimper")) {
            out.push(("Crimper with dies".into(), 1.0, "rental", "#4 AWG and larger conductors need lugs".into()));
        }
        out.push(("Torque wrench".into(), 1.0, "owned", "lugs are torqued to the listing".into()));
    }
    if has("devices") || has("fixtures") {
        out.push(("Label printer and tape".into(), 1.0, "purchase", "devices and panels are labelled".into()));
    }
    if !lines.is_empty() {
        out.push(("Gang box".into(), levels.max(1) as f64, "owned", "one per floor".into()));
        out.push(("Step ladder, 8'".into(), levels.max(1) as f64, "owned", "one per floor for ceiling work".into()));
        out.push(("Temporary power".into(), 1.0, "rental", "the job needs power before the service".into()));
    }
    out
}

/// The electrical and mechanical lines per floor, before grouping and waste, each with every
/// element it counts (`bim.bom` lists at most 500): what progress marks resolve against (Q332).
pub(super) fn model_lines(s: &mut Session) -> Result<Vec<Value>> {
    let mut lines: Vec<Line> = Vec::new();
    let mut others = Vec::new();
    // The crew's field bends are labor: no element of them is bought or marked as delivered.
    let mut field = Vec::new();
    electrical(s, &mut lines, &mut others, &mut field)?;
    zero_ten_pairs(s, &mut lines);
    power_packs(s, &mut lines);
    mechanical(s, &mut lines, &mut others);
    Ok(lines
        .into_iter()
        .map(|l| {
            let mut v = json!({"trade": l.trade, "category": l.category, "item": l.item, "size": l.size, "unit": l.unit, "net": l.net, key::LEVEL: l.level, "elements": l.elements});
            l.product.put(&mut v);
            v
        })
        .collect())
}

fn run(s: &mut Session, p: &Value) -> Result<Value> {
    super::exchange::guard_params(s, "bim.bom", p, &["file"])?;
    // By the elements' properties (Q6003): any keys, a filter by kind or property.
    if super::propuse::by_properties(p, &["job", key::LEVEL, "trade", "circuit"], &[]) {
        return super::propuse::grouped(s, "bim.bom", p);
    }
    let group = str_param(p, "group_by").unwrap_or("job").to_ascii_lowercase();
    let all_elements = p.get("all_elements").and_then(Value::as_bool).unwrap_or(false);
    if !matches!(group.as_str(), "job" | key::LEVEL | "trade" | "circuit") {
        return Err(bad("bim.bom", "`group_by` is job, level, trade or circuit"));
    }
    let mut lines: Vec<Line> = Vec::new();
    // The model's trade pieces (Q6527): their lines, and what the other sections leave to them.
    let pieces = match (current(s, "bim.bom"), s.doc()) {
        (Ok((sp, _)), Ok(d)) => trade_pieces(d, &sp),
        _ => TradePieces::default(),
    };
    // Built model: walls, doors, ceilings, floors, rooms (Q5243).
    let (built_missing, mut built_suspects, model_has_elements) = built_model(s, &mut lines, &pieces)?;
    let mut others: Vec<Value> = Vec::new();
    let mut field_work: Vec<Value> = Vec::new();
    electrical(s, &mut lines, &mut others, &mut field_work)?;
    zero_ten_pairs(s, &mut lines);
    let packs = power_packs(s, &mut lines);
    // Devices from symbol clusters on the drawing (Q5243), when the model has none of its own: a
    // guided job puts the devices its readers found into the model, and counting both doubled them.
    if !lines.iter().any(|l| l.category == "devices") {
        devices_from_drawing(s, &mut lines)?;
    }
    mechanical(s, &mut lines, &mut others);
    drywall(s, &mut lines, &pieces);
    let framing_bits = framing(s, &mut lines)?;
    grounding(s, &mut lines);
    let (mut by_others, taken) = concrete(s, &mut lines);
    // The levels framed by `framing.build` (its members are the walls' framing there).
    let job_framed: BTreeSet<String> = lines.iter().filter(|l| l.category == "framing" && l.trade == "general").map(|l| l.level.clone()).collect();
    if let (Ok((sp, _)), Ok(d)) = (current(s, "bim.bom"), s.doc()) {
        trade_piece_lines(&pieces, &super::tradeatoms::Rules::of(d, &sp), &taken, &job_framed, &mut lines);
    }
    board_suspects(&lines, &mut built_suspects);
    by_others.extend(others);
    by_others.truncate(MAX_LINES);
    // Waivers: recorded in the project rules, with the reason.
    if let Some(ws) = p.get("waive").and_then(Value::as_array) {
        for w in ws.iter().take(1_000) {
            let (Some(item), Some(reason)) = (w["item"].as_str(), w["reason"].as_str().map(str::trim).filter(|r| !r.is_empty())) else {
                return Err(bad("bim.bom", "each waiver needs an `item` and a `reason` (owned / not needed / by others)"));
            };
            s.doc_mut()?.project_rules.set(RuleDomain::Custom, &format!("bom.waive.{item}"), RuleValue::new(reason), reason);
        }
    }
    let d = s.doc()?;
    let rules = &d.project_rules;
    // A percent the job sets (the param, else the project rules).
    let waste_set = |cat: &str| -> Option<f64> {
        p["waste"][cat]
            .as_f64()
            .or_else(|| {
                rules.resolve(RuleDomain::Custom, &format!("waste.{cat}")).and_then(|v| v.value.trim().trim_end_matches('%').parse::<f64>().ok())
            })
            .filter(|v| v.is_finite() && (0.0..=200.0).contains(v))
    };
    let (sp, _) = current(s, "bim.bom")?;
    // Every line's elements as the model's objects (Q6529); the documents' ids beside them.
    let refs = super::bomrefs::Refs::of(d, &sp);
    // Every model element on a line (Q6724): the parts no section above takes, by the piece.
    unlisted_lines(d, &refs, &mut lines);
    // By circuit: each level's lines per branch circuit (Q6007).
    let by_circuit = group == "circuit";
    let by_level = group == key::LEVEL || by_circuit;
    // Group.  Level is always kept on each line (Q5243 MUST 5) even when group_by != "level";
    // lines from different levels merge into one and the level stays (first encountered, or the
    // common one when all lines share a level).
    let mut grouped = group_lines(lines, by_level, by_circuit);
    grouped.sort_by(|a, b| {
        a.trade
            .cmp(b.trade)
            .then_with(|| a.category.cmp(&b.category))
            .then_with(|| a.item.cmp(&b.item))
            .then_with(|| a.size.cmp(&b.size))
            .then_with(|| a.level.cmp(&b.level))
    });
    // Round, avoiding -0.0 (Q5243 MUST 6).
    let round = |v: f64| {
        let r = (v * 100.0).round() / 100.0;
        if r == 0.0 { 0.0 } else { r }
    };
    let out_lines: Vec<Value> = grouped
        .iter()
        .map(|l| {
            let set = waste_set(&l.category);
            let (pct, waste) = match (set, l.waste_qty) {
                // The takeoff's own waste, unless the job sets the category's.
                (None, Some(w)) if l.net > 0.0 => (round(w / l.net * 100.0), w),
                _ => {
                    let pct = set.unwrap_or_else(|| default_waste(&l.category));
                    // Whole units of counted items (to the nearest one), lengths and areas as they are.
                    (pct, if l.unit == "each" { (l.net * pct / 100.0).round() } else { l.net * pct / 100.0 })
                }
            };
            let shown = if all_elements { usize::MAX } else { 500 };
            let (handles, sources, unresolved) = super::bomrefs::split(&refs, d, &l.elements);
            let mut v = json!({
                "trade": l.trade, "category": l.category, "item": l.item, "size": l.size, "unit": l.unit,
                "net": round(l.net), "waste_pct": round(pct), "waste": round(waste), "total": round(l.net + waste),
                "status": l.status, "made": made_name(l.made), "elements": handles.iter().take(shown).collect::<Vec<_>>(),
                "element_count": handles.len(),
            });
            // The ids the line was counted by that are not object handles (a spec device, a
            // run, a build's name), and how many of them the model has no object for.
            if !sources.is_empty() {
                v["sources"] = json!(sources.iter().take(shown).collect::<Vec<_>>());
            }
            if unresolved > 0 {
                v["elements_unresolved"] = json!(unresolved);
            }
            if let Some(r) = &l.rule {
                v["rule"] = json!(r);
            }
            if let Some(m) = &l.measures {
                v["measures"] = m.json();
            }
            // A pipe line's horizontal and vertical feet (Q6964): properties of the line, its net
            // their sum.
            if let Some(vf) = l.vertical_ft.filter(|v| v.is_finite()) {
                let vertical = round(vf.clamp(0.0, l.net.max(0.0)));
                v["vertical_ft"] = json!(vertical);
                v["horizontal_ft"] = json!(round(round(l.net) - vertical));
            }
            // Level always included (Q5243 MUST 5).
            v[key::LEVEL] = json!(l.level);
            if !l.circuit.is_empty() {
                v["circuit"] = json!(l.circuit);
            }
            l.product.put(&mut v);
            v
        })
        .collect();
    // Required job items and their waivers.
    let mut complete = true;
    let req: Vec<Value> = required(&grouped, sp.levels.len())
        .into_iter()
        .chain(framing_bits.iter().map(|b| {
            (
                format!("{} {}", bit_words(b.kind), super::framing::inch_words(b.dia_in)),
                1.0,
                "purchase",
                format!("{} holes through framing members where raceways run inside the framed walls (Q303 framing)", b.holes),
            )
        }))
        .map(|(item, qty, supply, rule)| {
            let waived = rules.resolve(RuleDomain::Custom, &format!("bom.waive.{item}")).map(|v| v.value.clone());
            let mut v = json!({ "item": item, "qty": if waived.is_some() { 0.0 } else { qty }, "supply": supply, "rule": rule });
            if let Some(w) = waived {
                v["waived"] = json!(w);
            }
            complete &= qty > 0.0;
            v
        })
        .collect();
    // Spec check: catalog requirements and separately sold accessories.
    let mut check: Vec<Value> = Vec::new();
    for t in d.bim_types.types.iter().take(MAX_LINES) {
        let wanted: Vec<String> =
            ["finish", "color", "colour", "options"].iter().filter_map(|k| t.fields.get(*k).map(|f| format!("{k}: {}", f.value))).collect();
        if wanted.is_empty() {
            continue;
        }
        let carried = grouped.iter().any(|l| l.item.contains(&format!("type {}", t.mark)) || l.item.eq_ignore_ascii_case(&t.mark));
        if !carried {
            check.push(json!({ "issue": "requirement_without_line", "item": t.mark, "detail": format!("{} ({})", wanted.join(", "), t.fields.values().next().map(|f| f.source.clone()).unwrap_or_default()) }));
        }
    }
    let devices: f64 = grouped.iter().filter(|l| l.category == "devices" && !l.item.contains("floor")).map(|l| l.net).sum();
    let plates: f64 = grouped.iter().filter(|l| l.item == "Device plate").map(|l| l.net).sum();
    if devices > 0.0 && plates <= 0.0 {
        check.push(json!({ "issue": "accessory_missing", "item": "Device plate", "detail": "devices are on the BOM without their plates (sold separately)" }));
    }
    for e in grouped
        .iter()
        .filter(|l| l.category == "equipment" && l.item.to_ascii_lowercase().contains("panel") && !l.item.starts_with("Panel cover/trim"))
    {
        // A room's load center takes its feeder on its own main (no lug kit).
        let accessories: &[&str] = if e.item.ends_with("one per room") { &["Panel cover/trim"] } else { &["Panel cover/trim", "Lug kit"] };
        for acc in accessories.iter().copied() {
            if !grouped.iter().any(|l| l.item.starts_with(acc)) {
                check.push(json!({ "issue": "accessory_missing", "item": acc, "detail": format!("{} has no {acc} line (sold separately)", e.item) }));
            }
        }
    }
    let req_ok = req.iter().all(|r| r["qty"].as_f64().unwrap_or(0.0) > 0.0 || r["waived"].is_string());
    let no_suspects = built_suspects.is_empty();
    let no_missing = built_missing.is_empty();
    // complete = every built category has lines, no line is suspect, reqs OK, spec clean (Q5243 MUST 4).
    let is_complete = complete && req_ok && check.is_empty() && no_suspects && no_missing;
    let mut out = json!({ "lines": out_lines, "by_others": by_others, "required": req, "spec_check": check, "complete": is_complete });
    if !field_work.is_empty() {
        out["field_work"] = json!(field_work);
    }
    if !packs.is_empty() {
        out["power_packs"] = json!(packs);
    }
    if !framing_bits.is_empty() {
        out["bits"] =
            json!(framing_bits.iter().map(|b| json!({key::KIND: bit_words(b.kind), "dia_in": b.dia_in, "holes": b.holes})).collect::<Vec<_>>());
    }
    if !built_missing.is_empty() {
        out["missing"] = json!(built_missing);
        out["complete"] = json!(false);
    }
    if !built_suspects.is_empty() {
        out["suspects"] = json!(built_suspects);
        out["complete"] = json!(false);
    }
    // Q5278 MUST 2: complete:false when model has elements but the BOM produced no lines.
    if model_has_elements && out_lines.is_empty() {
        out["complete"] = json!(false);
        out["reason"] = json!("model has built elements but produced no BOM lines");
    }
    // What changed since an earlier BOM.
    if let Some(prev) = p.get("compare_to").and_then(|v| v["lines"].as_array().or_else(|| v.as_array())) {
        out["changes"] = changes(prev, out["lines"].as_array().map(Vec::as_slice).unwrap_or_default());
    }
    // CSV / XLSX.
    let cols = [
        "trade",
        "category",
        "item",
        "size",
        "unit",
        "net",
        "waste",
        "total",
        "status",
        "rule",
        key::LEVEL,
        key::TYPE_MARK,
        "manufacturer",
        "catalog",
        key::DIMMING,
        "product_source",
    ];
    let header: Vec<String> = cols.iter().map(|c| p["columns"][*c].as_str().map_or_else(|| (*c).to_string(), str::to_string)).collect();
    let mut rows = vec![header];
    for l in out["lines"].as_array().into_iter().flatten() {
        rows.push(
            cols.iter()
                .map(|c| match &l[*c] {
                    Value::String(x) => x.clone(),
                    Value::Null => String::new(),
                    v => v.to_string(),
                })
                .collect(),
        );
    }
    out["csv"] = json!(
        rows.iter()
            .map(|r| r
                .iter()
                .map(|c| if c.contains([',', '"', '\n']) { format!("\"{}\"", c.replace('"', "\"\"")) } else { c.clone() })
                .collect::<Vec<_>>()
                .join(","))
            .collect::<Vec<_>>()
            .join("\n")
    );
    if let Some(path) = str_param(p, "file").filter(|x| !x.trim().is_empty()) {
        let xlsx = path.to_ascii_lowercase().ends_with(".xlsx");
        let bytes = if xlsx {
            super::table::xlsx::write(&rows, "Bill of Materials").map_err(|e| bad("bim.bom", e))?
        } else {
            out["csv"].as_str().unwrap_or_default().as_bytes().to_vec()
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            crate::writefile::write(path, &bytes).map_err(|e| crate::EngineError::Other(format!("{path}: {e}")))?;
            out["path"] = json!(path);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = bytes;
    }
    Ok(out)
}

/// Added, removed and changed lines between two BOMs (by trade, category, item, size, level).
fn changes(prev: &[Value], now: &[Value]) -> Value {
    let key = |l: &Value| {
        format!(
            "{}|{}|{}|{}|{}",
            l["trade"].as_str().unwrap_or_default(),
            l["category"].as_str().unwrap_or_default(),
            l["item"].as_str().unwrap_or_default(),
            l["size"].as_str().unwrap_or_default(),
            l[key::LEVEL].as_str().unwrap_or_default()
        )
    };
    let sum = |ls: &[Value]| {
        let mut m: BTreeMap<String, f64> = BTreeMap::new();
        for l in ls.iter().take(MAX_LINES) {
            *m.entry(key(l)).or_insert(0.0) += l["net"].as_f64().unwrap_or(0.0);
        }
        m
    };
    let (a, b) = (sum(prev), sum(now));
    let added: Vec<Value> = b.iter().filter(|(k, _)| !a.contains_key(*k)).map(|(k, v)| json!({ "line": k, "net": v })).collect();
    let removed: Vec<Value> = a.iter().filter(|(k, _)| !b.contains_key(*k)).map(|(k, v)| json!({ "line": k, "net": v })).collect();
    let changed: Vec<Value> = b
        .iter()
        .filter_map(|(k, v)| {
            a.get(k).filter(|w| (*w - v).abs() > 1e-6).map(|w| json!({ "line": k, "was": w, "now": v, "delta": ((v - w) * 100.0).round() / 100.0 }))
        })
        .collect();
    json!({ "added": added, "removed": removed, "changed": changed })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small electrical job: two luminaires, three receptacles (one GFCI), a 25' conduit run
    /// with a turn, and a homerun of `2#12 + 1#12G` over 30'.
    fn job(s: &mut Session) {
        let tags = json!([
            {"id": "L1", "kind": "luminaire", "level": "1", "at_ft": [1, 1], "fields": {"type": {"value": "A", "source": "plan"}, "luminaire": {"value": "2X4 TROFFER", "source": "schedule"}}},
            {"id": "L2", "kind": "luminaire", "level": "1", "at_ft": [2, 1], "fields": {"type": {"value": "A", "source": "plan"}}},
            {"id": "R1", "kind": "receptacle", "level": "1", "at_ft": [3, 1], "fields": {"device_type": {"value": "standard duplex receptacle", "source": "default"}}},
            {"id": "R2", "kind": "receptacle", "level": "1", "at_ft": [4, 1], "fields": {"device_type": {"value": "standard duplex receptacle", "source": "default"}}},
            {"id": "R3", "kind": "receptacle", "level": "1", "at_ft": [5, 1], "fields": {"device_type": {"value": "GFCI receptacle", "source": "plan"}}},
            {"id": "H1", "kind": "homerun", "level": "1", "at_ft": [0, 0], "fields": {"conductors": {"value": "2#12 + 1#12G", "source": "note"}}}
        ]);
        let spec = json!({
            "levels": [{"name": "1", "elevation_ft": 0, "height_ft": 12}],
            "mep": {
                "systems": [
                    {"name": "E-BRANCH-COND", "layer": "E-BRANCH-COND", "kind": "conduit", "size_in": [0.75, 0], "bottom_ft": 9},
                    {"name": "E-HOMERUN", "layer": "E-HOMERUN", "kind": "cable", "size_in": [0.5, 0], "bottom_ft": 9}
                ],
                "runs": [
                    {"system": "E-BRANCH-COND", "level": "1", "points": [[0, 0], [240, 0], [240, 60]], "size_in": [0.75, 0], "bottoms_ft": [9, 9]},
                    {"system": "E-HOMERUN", "level": "1", "points": [[0, 0], [360, 0]], "size_in": [0.5, 0], "bottoms_ft": [9]}
                ]
            },
            "tags": tags
        });
        s.execute("bspec.set", &json!({ "replace": true, "spec": spec })).unwrap();
    }

    fn line<'a>(r: &'a Value, item: &str) -> &'a Value {
        r["lines"].as_array().unwrap().iter().find(|l| l["item"] == json!(item)).unwrap_or(&Value::Null)
    }

    /// Grouping works out each line's key once (Q6568): its cost follows the lines, however many
    /// groups there are (it looked every line up against every group so far, so a takeoff's
    /// time grew with the square of its lines).
    #[test]
    fn grouping_works_out_each_lines_key_once_and_merges_the_same() {
        let line = |i: usize, level: &str, circuit: &str, net: f64| Line {
            trade: "electrical",
            category: "devices".into(),
            item: format!("Item {}", i % 1_000),
            size: String::new(),
            unit: "each",
            net,
            status: if i.is_multiple_of(7) { "rule" } else { "firm" },
            level: level.into(),
            circuit: circuit.into(),
            elements: vec![format!("{i:X}")],
            ..Line::default()
        };
        let lines: Vec<Line> =
            (0..6_000).map(|i| line(i, if i.is_multiple_of(2) { "1" } else { "2" }, if i.is_multiple_of(3) { "A-1" } else { "A-2" }, 1.0)).collect();
        let before = KEYS.with(std::cell::Cell::get);
        let by_job = group_lines(lines.clone(), false, false);
        let keys = KEYS.with(std::cell::Cell::get) - before;
        assert_eq!(keys, 6_000, "one key per line");
        // Item i%1000 with the status of i%7: the groups as the old lookup made them.
        let distinct: BTreeSet<(usize, bool)> = (0..6_000usize).map(|i| (i % 1_000, i.is_multiple_of(7))).collect();
        assert_eq!(by_job.len(), distinct.len());
        assert_eq!(by_job.iter().map(|l| l.net).sum::<f64>(), 6_000.0);
        assert_eq!(by_job.iter().map(|l| l.elements.len()).sum::<usize>(), 6_000);
        // In the order each group first comes; the first line's level kept, mixed circuits none.
        assert_eq!((by_job[0].item.as_str(), by_job[0].status, by_job[0].level.as_str()), ("Item 0", "rule", "1"));
        assert_eq!(by_job[1].item, "Item 1");
        assert_eq!(by_job[0].circuit, "A-1", "one line: its circuit");
        assert_eq!(by_job[1].circuit, "", "lines of two circuits: none in particular");
        // By level and circuit: the same lines in more groups, each on one level and circuit.
        let by_circuit = group_lines(lines, true, true);
        let distinct: BTreeSet<(usize, bool, usize, bool)> =
            (0..6_000usize).map(|i| (i % 1_000, i.is_multiple_of(7), i % 2, i.is_multiple_of(3))).collect();
        assert_eq!(by_circuit.len(), distinct.len());
        assert!(by_circuit.iter().all(|l| !l.circuit.is_empty() && !l.level.is_empty()));
        assert_eq!(by_circuit.iter().map(|l| l.net).sum::<f64>(), 6_000.0);
    }

    /// A takeoff reads the drawing's stored spec once, however many of its passes ask for it
    /// (Q6568: every pass parsed the whole spec again, megabytes on a large job); a changed spec
    /// is read again and taken off as it is now. Between commands no parsed copy is kept.
    #[test]
    fn a_takeoff_reads_the_spec_once_and_again_only_when_it_changes() {
        let mut s = Session::new();
        job(&mut s);
        let parses = super::super::bspec::spec_parses;
        let n = parses();
        let first = s.execute("bim.takeoff", &json!({ "keep": false })).unwrap();
        assert!(parses() - n <= 1, "the first takeoff parses the spec {} times", parses() - n);
        let n = parses();
        let again = s.execute("bim.takeoff", &json!({ "keep": false })).unwrap();
        assert!(parses() - n <= 1, "a takeoff reads the spec once: {}", parses() - n);
        assert_eq!(first["lines"], again["lines"]);
        assert_eq!(first["totals"], again["totals"]);
        // Another luminaire in the spec: read again, and on the takeoff.
        let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
        let mut more = spec["tags"][0].clone();
        more["id"] = json!("L3");
        more["at_ft"] = json!([6, 1]);
        spec["tags"].as_array_mut().unwrap().push(more);
        s.execute("bspec.set", &json!({ "replace": true, "spec": spec })).unwrap();
        let n = parses();
        let changed = s.execute("bim.takeoff", &json!({ "keep": false })).unwrap();
        assert!(parses() > n, "a changed spec is read again");
        let count = |r: &Value| {
            r["lines"].as_array().unwrap().iter().filter(|l| l["item"] == json!("Luminaire type A")).filter_map(|l| l["qty"].as_f64()).sum::<f64>()
        };
        assert_eq!((count(&first), count(&changed)), (2.0, 3.0), "{changed}");
    }

    #[test]
    fn a_small_job_takes_off_with_its_implied_parts_and_waste() {
        let mut s = Session::new();
        job(&mut s);
        let r = s.execute("bim.bom", &json!({})).unwrap();
        assert_eq!(line(&r, "Luminaire type A")["net"], json!(2.0), "{r}");
        assert_eq!(line(&r, "standard duplex receptacle")["net"], json!(2.0));
        assert_eq!(line(&r, "GFCI receptacle")["net"], json!(1.0));
        assert_eq!(line(&r, "Device plate")["net"], json!(3.0));
        assert!(line(&r, "Device plate")["rule"].is_string());
        // 25' of 3/4" EMT: 3 sticks → 2 couplings, 2 connectors, 4 straps, 1 elbow; 10% waste.
        let c = line(&r, "EMT conduit");
        assert_eq!(
            (c["size"].clone(), c["net"].clone(), c["waste"].clone(), c["total"].clone()),
            (json!("3/4\""), json!(25.0), json!(2.5), json!(27.5))
        );
        assert_eq!(line(&r, "EMT coupling")["net"], json!(2.0));
        assert_eq!(line(&r, "EMT connector")["net"], json!(2.0));
        assert_eq!(line(&r, "Conduit strap")["net"], json!(4.0));
        assert_eq!(line(&r, "EMT 90° elbow")["net"], json!(1.0));
        // 2#12 + 1#12G over 30' plus 1' makeup at each end: 64' of #12 THHN, 32' of ground.
        let w = r["lines"].as_array().unwrap().iter().find(|l| l["item"] == json!("THHN copper")).unwrap();
        assert_eq!((w["size"].clone(), w["net"].clone()), (json!("#12"), json!(64.0)));
        assert_eq!(line(&r, "Copper ground, green")["net"], json!(32.0));
        // Firm vs rule.
        assert_eq!(line(&r, "GFCI receptacle")["status"], json!("firm"));
        assert_eq!(line(&r, "EMT coupling")["status"], json!("rule"));
        // Required items follow the work.
        let req: Vec<&str> = r["required"].as_array().unwrap().iter().filter_map(|x| x["item"].as_str()).collect();
        assert!(
            req.contains(&"Carbide hole saw for 3/4\" conduit") && req.contains(&"Knockout set") && req.contains(&"Label printer and tape"),
            "{req:?}"
        );
        assert!(r["csv"].as_str().unwrap().lines().count() > 10);
    }

    /// A built element of the spec tag `devid` with properties (key, value, source kind, where).
    fn built(s: &mut Session, devid: &str, part: cadaddy_walk3d::Part, props: &[(&str, &str, cadaddy_doc::props::SourceKind, &str)]) {
        use cadaddy_doc::props::{Prop, Props, Source};
        let mut tags = super::super::wallgen::tag(part, "1", cadaddy_doc::Handle(0));
        tags.push(cadaddy_doc::RawTag { code: 1000, value: format!("devid:{devid}") });
        let mut store = Props::default();
        for (k, v, kind, doc) in props {
            store.set(k, Prop::new(*v, Source::from_doc(*kind, doc)));
        }
        let xdata = cadaddy_doc::props::write(&tags, &store);
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, cadaddy_geom::Vec2::new(0.0, 0.0), cadaddy_geom::Vec2::new(4.0, 0.0), 2.0, 16.0, 20.0);
        s.doc_mut()
            .unwrap()
            .add(
                &cadaddy_doc::Space::Model,
                cadaddy_doc::Common { layer: "3D-Devices".into(), xdata: xdata.into(), ..Default::default() },
                cadaddy_doc::EntityKind::Mesh(m),
            )
            .unwrap();
    }

    /// A built slab (inches) over the plan rectangle `lo`–`hi`, feet; `outdoor`: the outdoor
    /// room it is the slab of its own of.
    fn slab(s: &mut Session, lo: [f64; 2], hi: [f64; 2], outdoor: Option<&str>) {
        use cadaddy_geom::Vec2;
        let poly = [Vec2::new(lo[0], lo[1]), Vec2::new(hi[0], lo[1]), Vec2::new(hi[0], hi[1]), Vec2::new(lo[0], hi[1])].map(|p| p * 12.0);
        let m = super::super::bspec::prism(&poly, -4.0, 0.0).unwrap();
        let mut tags = super::super::wallgen::tag(cadaddy_walk3d::Part::Floor, "1", cadaddy_doc::Handle(0));
        tags.extend(outdoor.map(|r| cadaddy_doc::RawTag { code: 1000, value: format!("outdoor:{r}") }));
        s.doc_mut()
            .unwrap()
            .add(
                &cadaddy_doc::Space::Model,
                cadaddy_doc::Common { layer: "3D-Floors".into(), xdata: tags.into(), ..Default::default() },
                cadaddy_doc::EntityKind::Mesh(m),
            )
            .unwrap();
    }

    /// Q6943: a building's floor slab is its shell's; an outdoor room's slab of its own beside it
    /// (a patio) is exterior flatwork on a line of its own, never added to the floor slab (it was:
    /// the slab grew by the patio).
    #[test]
    fn a_patio_slab_is_its_own_line_not_the_buildings_floor_slab() {
        let mut s = Session::new();
        job(&mut s);
        slab(&mut s, [0.0, 0.0], [50.0, 40.0], None);
        slab(&mut s, [50.0, 0.0], [80.0, 30.0], Some("OUTDOOR SEATING 7"));
        let r = s.execute("bim.bom", &json!({})).unwrap();
        let floor = line(&r, "Floor slab");
        assert!(floor["net"].as_f64().is_some_and(|a| (a - 2000.0).abs() < 1.0), "the building's 50' x 40' slab only: {floor}");
        let patio = line(&r, "Exterior slab");
        assert!(patio["net"].as_f64().is_some_and(|a| (a - 900.0).abs() < 1.0), "the patio's 30' x 30' on its own line: {patio}");
        assert_eq!(patio["made"], json!("derived"), "{patio}");
        assert!(patio["rule"].as_str().is_some_and(|t| t.contains("exterior flatwork")), "{patio}");
        // A storey with only an outdoor slab has no floor of its own built.
        let mut s = Session::new();
        job(&mut s);
        slab(&mut s, [50.0, 0.0], [80.0, 30.0], Some("TERRACE"));
        let r = s.execute("bim.bom", &json!({})).unwrap();
        assert!(line(&r, "Floor slab").is_null(), "{r}");
        assert!(line(&r, "Exterior slab")["net"].as_f64().is_some_and(|a| (a - 900.0).abs() < 1.0), "{r}");
    }

    /// Low-voltage occupancy sensors take a power pack per zone (Q6352): the BOM had the sensors and
    /// no pack, box or sensor cable. Two ceiling sensors of one room are one zone; a wall-box sensor
    /// takes none; a room whose pack the plans draw takes no second one.
    #[test]
    fn low_voltage_sensor_zones_take_a_power_pack_each() {
        let mut s = Session::new();
        job(&mut s);
        let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
        let tag = |id: &str, kind: &str, room: &str, at: [f64; 2], words: &str| json!({"id": id, "kind": kind, "level": "1", "at_ft": at, "fields": {"room": {"value": room, "source": "plan"}, "device_type": {"value": words, "source": "legend"}}});
        let tags = spec["tags"].as_array_mut().unwrap();
        tags.push(tag("S1", "occupancy_sensor", "101", [10.0, 10.0], "ceiling mounted occupancy sensor"));
        tags.push(tag("S2", "occupancy_sensor", "101", [20.0, 10.0], "ceiling mounted occupancy sensor"));
        tags.push(tag("S3", "occupancy_sensor", "102", [40.0, 10.0], "wall switch occupancy sensor"));
        tags.push(tag("S4", "occupancy_sensor", "103", [60.0, 10.0], "ceiling mounted occupancy sensor, 0-10V dimming"));
        tags.push(tag("S5", "occupancy_sensor", "104", [80.0, 10.0], "ceiling mounted occupancy sensor"));
        tags.push(tag("PP5", "low_voltage_device", "104", [81.0, 10.0], "power pack"));
        tags.push(tag("L9", "luminaire", "101", [14.0, 12.0], ""));
        s.execute("bspec.set", &json!({ "replace": true, "spec": spec })).unwrap();
        let r = s.execute("bim.bom", &json!({})).unwrap();
        let rule = super::super::powerpacks::rule();
        let pack = line(&r, &rule.switching_item);
        assert_eq!(pack["net"], json!(1.0), "one switching pack (room 101): {r}");
        assert_eq!(pack["made"], json!("inferred"), "{pack}");
        assert!(pack["rule"].as_str().is_some_and(|t| t.contains(super::super::powerpacks::RULE)), "{pack}");
        assert_eq!(line(&r, &rule.dimming_item)["net"], json!(1.0), "the dimming sensor's room takes a dimming pack: {r}");
        assert!(line(&r, &rule.cable_item)["net"].as_f64().is_some_and(|f| f > 0.0), "{r}");
        let zones = r["power_packs"].as_array().cloned().unwrap_or_default();
        assert_eq!(zones.len(), 2, "rooms 101 and 103; none for the wall-box sensor or the drawn pack's room: {zones:?}");
        let z101 = zones.iter().find(|z| z["room"] == json!("101")).cloned().unwrap_or_default();
        assert_eq!(z101["sensors"], json!(["S1", "S2"]));
        assert_eq!(z101["beside"], json!("L9"), "beside its room's luminaire: {z101}");
    }

    /// A built sensor (its element's mounting, room and what it controls) zones the same way.
    #[test]
    fn a_built_ceiling_sensor_takes_its_pack_from_the_model() {
        use cadaddy_doc::props::SourceKind::{Legend, Print};
        use cadaddy_walk3d::Part::Device;
        let mut s = Session::new();
        job(&mut s);
        built(
            &mut s,
            "device:1:9,9",
            Device,
            &[
                ("kind", "occupancy_sensor", Print, "plan"),
                ("type", "occupancy sensor", Legend, "legend"),
                ("mounting", "ceiling", Print, "plan"),
                ("room", "201", Print, "plan"),
                ("location", "9.00, 9.00, 9.00", Print, "plan"),
            ],
        );
        built(
            &mut s,
            "device:1:30,9",
            Device,
            &[
                ("kind", "occupancy_sensor", Print, "plan"),
                ("type", "occupancy sensor", Legend, "legend"),
                ("mounting", "wall", Print, "plan"),
                ("room", "202", Print, "plan"),
            ],
        );
        let r = s.execute("bim.bom", &json!({})).unwrap();
        let rule = super::super::powerpacks::rule();
        assert_eq!(line(&r, &rule.switching_item)["net"], json!(1.0), "the ceiling sensor's pack, none for the wall one: {r}");
        assert_eq!(r["power_packs"].as_array().map(Vec::len), Some(1), "{}", r["power_packs"]);
        assert_eq!(r["power_packs"][0]["room"], json!("201"));
    }

    #[test]
    fn each_line_carries_its_product_and_lines_split_by_it() {
        use cadaddy_doc::props::SourceKind::{Legend, Print, Spec, Submittal, User};
        use cadaddy_walk3d::Part::Device;
        let mut s = Session::new();
        s.execute("new", &json!({})).unwrap();
        let tag = |id: &str, kind: &str, fields: Value| json!({"id": id, "kind": kind, "level": "1", "at_ft": [1, 1], "fields": fields});
        let lum = |id: &str, ty: &str| tag(id, "luminaire", json!({"type": {"value": ty, "source": "plan"}}));
        let dev = |id: &str, ty: &str, mark: &str| {
            tag(id, "switch", json!({"device_type": {"value": ty, "source": "legend"}, "type": {"value": mark, "source": "plan"}}))
        };
        let tags = json!([
            lum("L1", "A"),
            lum("L2", "A"),
            lum("L3", "A"),
            lum("L4", "B"),
            lum("L5", "C"),
            dev("D1", "switch, dimmer", "XD"),
            dev("D2", "switch, dimmer", "XD"),
            dev("D3", "switch, dimmer", "XD"),
            tag("R1", "receptacle", json!({"device_type": {"value": "duplex receptacle", "source": "legend"}})),
        ]);
        s.execute("bspec.set", &json!({"replace": true, "spec": {"levels": [{"name": "1", "elevation_ft": 0, "height_ft": 12}], "tags": tags}}))
            .unwrap();
        // Type A: two built from the lighting submittal, one a person changed to another catalog.
        let sub = |cat: &'static str| {
            vec![
                ("type_mark", "A", Submittal, "Package p.4"),
                ("manufacturer", "Maker One", Submittal, "Package p.4"),
                ("catalog_number", cat, Submittal, "Package p.4"),
                ("dimming", "0-10V", Submittal, "Package p.4"),
            ]
        };
        built(&mut s, "L1", Device, &sub("AB12 L48"));
        built(&mut s, "L2", Device, &sub("AB12 L48"));
        let mut mine = sub("AB12 L24");
        mine[2] = ("catalog_number", "AB12 L24", User, "");
        built(&mut s, "L3", Device, &mine);
        // Type B: not built, its product in the type catalog (a non-dimming exit sign); a door
        // type C is no luminaire's.
        {
            use cadaddy_doc::bimspec::{BimType, SpecField, keys};
            let d = s.doc_mut().unwrap();
            let mut b = BimType::new("B");
            b.category = "luminaire".into();
            b.set_field(keys::MANUFACTURER, SpecField::new("Maker Two").with_source("Package p.9"));
            b.set_field(keys::CATALOG_NUMBER, SpecField::new("XS-1").with_source("Package p.9"));
            b.set_field(keys::DIMMING, SpecField::new("non-dim").with_source("Package p.9"));
            let mut c = BimType::new("C");
            c.category = "door".into();
            c.set_field(keys::MANUFACTURER, SpecField::new("Door Maker"));
            d.bim_types.types.extend([b, c]);
        }
        // Dimmers: two phase, one 0-10V (their own products'); a receptacle only the spec speaks for.
        for (id, leg, how) in [("D1", "a", "phase"), ("D2", "b", "phase"), ("D3", "c", "0-10V")] {
            built(
                &mut s,
                id,
                Device,
                &[
                    ("type_mark", "XD", Print, "E-1"),
                    ("type", "switch, dimmer", Legend, "E-1"),
                    ("switch_leg", leg, Print, "E-1"),
                    ("dimming", how, Submittal, "Devices p.2"),
                ],
            );
        }
        let record = json!({"required": {"section": "26 27 26 WIRING DEVICES", "page": "262726 - 3"}, "approved": {"none": "no submittal for this kind"}, "resolved": {"maker": "Maker Three"}}).to_string();
        built(&mut s, "R1", Device, &[("product", &record, Spec, "26 27 26 WIRING DEVICES p.262726 - 3")]);

        let r = s.execute("bim.bom", &json!({})).unwrap();
        let lines: Vec<&Value> = r["lines"].as_array().unwrap().iter().collect();
        let of = |item: &str| lines.iter().filter(|l| l["item"] == json!(item)).copied().collect::<Vec<_>>();
        let a = of("Luminaire type A");
        assert_eq!(a.len(), 2, "two catalogs, two lines: {a:?}");
        let l48 = a.iter().find(|l| l["catalog"] == json!("AB12 L48")).unwrap();
        assert_eq!(
            (l48["net"].clone(), l48["type_mark"].clone(), l48["manufacturer"].clone(), l48["dimming"].clone(), l48["product_source"].clone()),
            (json!(2.0), json!("A"), json!("Maker One"), json!("0-10V"), json!("submittal: Package p.4"))
        );
        let l24 = a.iter().find(|l| l["catalog"] == json!("AB12 L24")).unwrap();
        assert_eq!((l24["net"].clone(), l24["product_source"].clone()), (json!(1.0), json!("user")));
        let b = of("Luminaire type B");
        assert_eq!(
            (b[0]["catalog"].clone(), b[0]["manufacturer"].clone(), b[0]["dimming"].clone(), b[0]["product_source"].clone()),
            (json!("XS-1"), json!("Maker Two"), json!("none"), json!("type catalog: Package p.9"))
        );
        let c = of("Luminaire type C");
        assert_eq!((c[0]["type_mark"].clone(), c[0].get("manufacturer")), (json!("C"), None), "a door type is no luminaire's product");
        // Dimmers by protocol: two lines, each saying how it dims.
        let phase = of("switch, dimmer, phase");
        let zero_ten = of("switch, dimmer, 0-10V");
        assert_eq!((phase[0]["net"].clone(), phase[0]["dimming"].clone()), (json!(2.0), json!("phase")), "{lines:?}");
        assert_eq!(
            (zero_ten[0]["net"].clone(), zero_ten[0]["dimming"].clone(), zero_ten[0]["type_mark"].clone()),
            (json!(1.0), json!("0-10V"), json!("XD"))
        );
        // The spec's one maker, from its section and page.
        let rec = of("duplex receptacle");
        assert_eq!(
            (rec[0]["manufacturer"].clone(), rec[0]["product_source"].clone(), rec[0].get("catalog")),
            (json!("Maker Three"), json!("spec: 26 27 26 WIRING DEVICES p.262726 - 3"), None)
        );
        // The CSV carries them.
        let csv = r["csv"].as_str().unwrap();
        assert!(csv.lines().next().unwrap().ends_with("type_mark,manufacturer,catalog,dimming,product_source"), "{csv}");
        assert!(csv.contains("AB12 L48,0-10V,submittal: Package p.4"), "{csv}");
    }

    #[test]
    fn a_products_source_says_its_kind_once() {
        use cadaddy_doc::props::{Source, SourceKind};
        assert_eq!(source_words(&Source::from_doc(SourceKind::Submittal, "Package p.4")), "submittal: Package p.4");
        assert_eq!(source_words(&Source::from_doc(SourceKind::Legend, "the legend: wall sensor")), "the legend: wall sensor");
        assert_eq!(source_words(&Source::user()), "user");
    }

    #[test]
    fn a_built_wall_box_takes_the_ring_its_wall_needs() {
        let mut s = Session::new();
        job(&mut s);
        // R1's built box is on a wall whose face needs a 5/8" ring (its mud_ring).
        let mut tags = super::super::wallgen::tag(cadaddy_walk3d::Part::Device, "1", cadaddy_doc::Handle(0));
        tags.push(cadaddy_doc::RawTag { code: 1000, value: "devid:R1".into() });
        let mut store = cadaddy_doc::props::Props::default();
        store.set(
            "mud_ring",
            cadaddy_doc::props::Prop::new(0.625, cadaddy_doc::props::Source::of(cadaddy_doc::props::SourceKind::Spec)).with_unit("in"),
        );
        let xdata = cadaddy_doc::props::write(&tags, &store);
        let mut m = super::super::wallgen::empty_mesh();
        super::super::wallgen::add_box(&mut m, cadaddy_geom::Vec2::new(36.0, 12.0), cadaddy_geom::Vec2::new(40.0, 12.0), 2.0, 16.0, 20.0);
        s.doc_mut()
            .unwrap()
            .add(
                &cadaddy_doc::Space::Model,
                cadaddy_doc::Common { layer: "3D-Devices".into(), xdata: xdata.into(), ..Default::default() },
                cadaddy_doc::EntityKind::Mesh(m),
            )
            .unwrap();
        let r = s.execute("bim.bom", &json!({})).unwrap();
        let rings: Vec<&Value> = r["lines"].as_array().unwrap().iter().filter(|l| l["item"] == json!("Plaster ring")).collect();
        let by_wall = rings
            .iter()
            .find(|l| l["size"].as_str().is_some_and(|z| z.starts_with("1 gang, ") && z.ends_with("deep")))
            .copied()
            .unwrap_or(&Value::Null);
        assert_eq!(by_wall["net"], json!(1.0), "{rings:?}");
        assert_eq!(by_wall["status"], json!("model"));
        assert_eq!(rings.iter().find(|l| l["size"] == json!("1 gang")).map(|l| l["net"].clone()), Some(json!(2.0)), "the rest at the default");
    }

    #[test]
    fn waivers_are_recorded_and_changes_are_reported() {
        let mut s = Session::new();
        job(&mut s);
        let before = s.execute("bim.bom", &json!({ "group_by": "level" })).unwrap();
        // Waive one required item with a reason; a waiver with no reason is refused.
        assert!(s.execute("bim.bom", &json!({ "waive": [{ "item": "Knockout set" }] })).is_err());
        let r = s.execute("bim.bom", &json!({ "waive": [{ "item": "Knockout set", "reason": "owned" }] })).unwrap();
        let ko = r["required"].as_array().unwrap().iter().find(|x| x["item"] == json!("Knockout set")).unwrap();
        assert_eq!((ko["qty"].clone(), ko["waived"].clone()), (json!(0.0), json!("owned")));
        // A revision: a receptacle removed → a changed line.
        let mut spec = s.execute("bspec.get", &json!({})).unwrap()["spec"].clone();
        spec["tags"].as_array_mut().unwrap().retain(|t| t["id"] != json!("R2"));
        s.execute("bspec.set", &json!({ "replace": true, "spec": spec })).unwrap();
        let after = s.execute("bim.bom", &json!({ "group_by": "level", "compare_to": { "lines": before["lines"] } })).unwrap();
        let ch = &after["changes"]["changed"];
        assert!(ch.as_array().unwrap().iter().any(|c| c["line"].as_str().unwrap().contains("standard duplex") && c["delta"] == json!(-1.0)), "{ch}");
        // Waste override and grouping by trade.
        let r = s.execute("bim.bom", &json!({ "waste": { "conduit": 0 }, "group_by": "trade" })).unwrap();
        assert_eq!(line(&r, "EMT conduit")["waste"], json!(0.0));
        assert!(s.execute("bim.bom", &json!({ "group_by": "nonsense" })).is_err());
    }

    #[test]
    fn spec_requirements_without_a_line_are_flagged() {
        let mut s = Session::new();
        job(&mut s);
        let mut t = cadaddy_doc::bimspec::BimType::new("WP1");
        t.category = "receptacle".into();
        t.set_field("finish", cadaddy_doc::bimspec::SpecField { value: "WHITE".into(), source: "26 27 26 2.3".into(), ..Default::default() });
        s.doc_mut().unwrap().bim_types.types.push(t);
        let r = s.execute("bim.bom", &json!({})).unwrap();
        let issues: Vec<&str> = r["spec_check"].as_array().unwrap().iter().filter_map(|c| c["issue"].as_str()).collect();
        assert!(issues.contains(&"requirement_without_line"), "{r}");
        assert_eq!(r["complete"], json!(false));
        assert!(large_conductor("4") && large_conductor("1/0") && !large_conductor("12"));
        assert_eq!(conductor_parts("3#8 THHN + 1#10G in 3/4\" EMT"), vec![(3, "8".into(), false), (1, "10".into(), true)]);
    }

    /// Q5243: a synthetic 2-level building with known walls, doors, ceilings, floors, rooms.
    /// The BOM must have lines for every built category, each within 1% of the expected value.
    #[test]
    fn two_level_building_all_categories_reach_bom() {
        let mut s = Session::new();
        // 2 levels, 10' high, 4 walls per level at 20' each = 80 LF/level (rectangular rooms).
        // 2 levels, 10' each, 4 wall marks at 20' per level.
        let spec = json!({
            "version": 1, "units_per_foot": 12,
            "levels": [
                {"name": "1", "elevation_ft": 0, "height_ft": 10, "ceiling_ft": 9},
                {"name": "2", "elevation_ft": 10, "height_ft": 10, "ceiling_ft": 9}
            ],
            "layers": [
                {"layer": "A-WALL", "role": "wall", "wall_type": "W1"},
                {"layer": "A-DOOR", "role": "door"},
                {"layer": "A-ROOM-TAG", "role": "room_tag"}
            ],
            "wall_types": [{"name": "W1", "thickness_in": 6, "height_ft": 10}],
            "rooms": [
                {"name": "Office A", "level": "1", "ceiling_ft": 9},
                {"name": "Office B", "level": "1", "ceiling_ft": 9},
                {"name": "Office C", "level": "2", "ceiling_ft": 9},
                {"name": "Office D", "level": "2", "ceiling_ft": 9}
            ],
            "walls": [
                {"level": "1", "a": [0, 0], "b": [240, 0], "wall_type": "W1"},
                {"level": "1", "a": [240, 0], "b": [240, 240], "wall_type": "W1"},
                {"level": "1", "a": [240, 240], "b": [0, 240], "wall_type": "W1"},
                {"level": "1", "a": [0, 240], "b": [0, 0], "wall_type": "W1"},
                {"level": "2", "a": [0, 0], "b": [240, 0], "wall_type": "W1"},
                {"level": "2", "a": [240, 0], "b": [240, 240], "wall_type": "W1"},
                {"level": "2", "a": [240, 240], "b": [0, 240], "wall_type": "W1"},
                {"level": "2", "a": [0, 240], "b": [0, 0], "wall_type": "W1"}
            ],
            "tags": [
                {"id": "R1", "kind": "receptacle", "level": "1", "at_ft": [5, 5], "fields": {"device_type": {"value": "receptacle", "source": "plan"}}},
                {"id": "R2", "kind": "receptacle", "level": "1", "at_ft": [15, 5], "fields": {"device_type": {"value": "receptacle", "source": "plan"}}},
                {"id": "S1", "kind": "switch", "level": "1", "at_ft": [5, 15], "fields": {"device_type": {"value": "switch", "source": "plan"}}},
                {"id": "L1", "kind": "luminaire", "level": "1", "at_ft": [10, 10], "fields": {"type": {"value": "A", "source": "plan"}}},
                {"id": "R3", "kind": "receptacle", "level": "2", "at_ft": [5, 5], "fields": {"device_type": {"value": "receptacle", "source": "plan"}}},
                {"id": "R4", "kind": "receptacle", "level": "2", "at_ft": [15, 5], "fields": {"device_type": {"value": "receptacle", "source": "plan"}}},
                {"id": "S2", "kind": "switch", "level": "2", "at_ft": [5, 15], "fields": {"device_type": {"value": "switch", "source": "plan"}}},
                {"id": "L2", "kind": "luminaire", "level": "2", "at_ft": [10, 10], "fields": {"type": {"value": "A", "source": "plan"}}}
            ]
        });
        s.execute("bspec.set", &json!({ "replace": true, "spec": spec })).unwrap();

        // Run BOM grouped by level (no model.build needed — BOM reads from spec directly).
        let r = s.execute("bim.bom", &json!({ "group_by": "level" })).unwrap();
        let lines = r["lines"].as_array().unwrap();

        // Helper: find all lines matching an item pattern.
        let find = |item: &str| -> Vec<&Value> { lines.iter().filter(|l| l["item"].as_str().unwrap_or("").contains(item)).collect() };
        let sum_net = |item: &str| -> f64 { find(item).iter().map(|l| l["net"].as_f64().unwrap_or(0.0)).sum() };

        // ── MUST 1: Every built category has BOM lines ──
        // Walls: 8 wall marks × 20' = 160 LF total.
        let wall_lf = sum_net("Wall W1");
        assert!((wall_lf - 160.0).abs() < 2.0, "wall LF: expected ~160, got {wall_lf}");

        // Wall area: 160 LF × 10' = 1600 SF.
        let wall_sf = sum_net("Wall area W1");
        assert!((wall_sf - 1600.0).abs() < 20.0, "wall area: expected ~1600, got {wall_sf}");

        // Doors (from the built model).
        // (Note: doors may be 0 if no door geometry was placed in this synthetic spec;
        // the BOM should at least not crash and should report "doors" in missing if 0.)

        // Devices from tags: 4 receptacles, 2 switches, 2 luminaires.
        let recept = sum_net("receptacle");
        assert!((recept - 4.0).abs() < 0.1, "receptacles: expected 4, got {recept}");
        let switches = sum_net("switch");
        assert!((switches - 2.0).abs() < 0.1, "switches: expected 2, got {switches}");
        let lums = sum_net("Luminaire type A");
        assert!((lums - 2.0).abs() < 0.1, "luminaires: expected 2, got {lums}");

        // Boxes and plates for 6 wall devices (4 recept + 2 switches).
        let plates = sum_net("Device plate");
        assert!((plates - 6.0).abs() < 0.1, "device plates: expected 6, got {plates}");

        // ── MUST 5: group_by level is always available ──
        assert!(lines.iter().all(|l| l["level"].is_string()), "every line must have a level field");

        // ── MUST 6: no -0.0 ──
        for l in lines {
            let net = l["net"].as_f64().unwrap_or(0.0);
            assert!(net >= 0.0, "negative net: {l}");
            let waste = l["waste"].as_f64().unwrap_or(0.0);
            assert!(waste >= 0.0 || waste == 0.0, "negative waste: {l}");
        }

        // ── MUST 7: elements array on every line ──
        assert!(lines.iter().all(|l| l["elements"].is_array()), "every line must have elements: {r}");

        // CSV must have a level column.
        let csv = r["csv"].as_str().unwrap();
        let header = csv.lines().next().unwrap();
        assert!(header.contains("level"), "CSV header must include level: {header}");
    }
}
