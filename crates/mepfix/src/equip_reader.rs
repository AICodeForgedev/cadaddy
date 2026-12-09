//! Equipment from schedules: reads the equipment schedules on the sheets (tables of tag,
//! description, size, weight, CFM…), finds each scheduled tag on the plans and places the item as
//! a sized box there, joined to the duct and pipe runs that end at it.
//!
//! A schedule is a table drawn as cells (closed boxes, or grid lines, on any layer): a header row
//! holding the column names, one of which is the tag (`TAG`, `MARK`), a title just above it, and
//! rows of cells below. What
//! the rows are comes from the title (`AIR HANDLING UNIT SCHEDULE`), else from the tag's prefix
//! (`AHU-`, `RTU-`, `VAV-`, `EF-`, `P-`, `WH-`, `CU-`…). Tables of things that aren't equipment
//! (air devices, plumbing fixtures, the sheet index) are left out.
//!
//! On a plan the tag is a text equal to the schedule's tag, beside the item's outline (a box or,
//! for tanks, a circle) or joined to it by a leader. Outlines on an equipment layer (`EQUIP`,
//! `M-EQPM`) are taken first; a closed shape on another layer only when it is the printed size
//! (flagged). The outline gives the footprint;
//! the schedule gives the height (and the footprint when the plan has no outline); the rest comes
//! from rules (per kind), and every value says where it came from so guesses show:
//! `outline` / `schedule` / `tag` / `rule` / `run`.
//!
//! Heights: floor- and pad-mounted kinds stand on their level; boxes hung in a run (VAV boxes,
//! in-line pumps and fans) are centred on the run's height when the reader of that run knows it,
//! else on a rule height. Coordinates are building feet (see [`crate::truth`]); z is the elevation.

use crate::duct_reader;
use crate::key;
use crate::score::{self, FoundRun};
use crate::truth::{Level, Sheet, Truth};
use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

// ---- Limits (hostile drawings) ---------------------------------------------------------------

/// Most texts, boxes and lines looked at on one sheet.
const MAX_ITEMS: usize = 200_000;
/// Most tables on one sheet, and rows in one table.
const MAX_TABLES: usize = 200;
const MAX_ROWS: usize = 2_000;
/// Most columns a table has.
const MAX_COLS: usize = 64;
/// Longest cell text kept, characters.
const MAX_CELL: usize = 200;
/// Most texts joined into one cell's.
const MAX_CELL_TEXTS: usize = 16;

// ---- What the reader gives -------------------------------------------------------------------

/// One schedule table as read.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Table {
    pub sheet: String,
    pub title: String,
    pub columns: Vec<String>,
    /// Each row: column name → cell text (empty cells left out).
    pub rows: Vec<BTreeMap<String, String>>,
}

/// One scheduled piece of equipment.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Scheduled {
    pub tag: String,
    /// `ahu`, `rtu`, `vav`, `exhaust_fan`, `fan`, `pump`, `water_heater`, `condensing_unit`,
    /// `gas_meter`.
    pub kind: String,
    /// Where the kind came from: `title` or `tag` (its prefix).
    pub kind_from: String,
    pub sheet: String,
    pub title: String,
    /// The row as printed (column → text).
    pub properties: BTreeMap<String, String>,
    /// The printed size, feet: `[length, width, height]` (a missing part is 0); round items
    /// (`DIA`) have `[diameter, diameter, height]`.
    pub size_ft: Option<[f64; 3]>,
    pub round: bool,
    pub cfm: Option<f64>,
    /// How its tag was told when the schedule prints only a number (`1` in an air handling unit
    /// schedule, the plans' `AHU-1`); empty when the tag is as printed.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub tag_basis: String,
}

/// A run joined to a piece of equipment.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Connection {
    /// `duct` or `pipe`.
    pub kind: String,
    /// The system code the run reader gave it (`SA`, `HWR`…; empty when it didn't know).
    pub system: String,
    /// Where the run meets the item, building feet.
    pub at_ft: [f64; 2],
    /// `end`: the run ends at the item; `over`: it crosses the item's footprint (a drop into a
    /// tank or a unit below).
    pub via: String,
    /// The run's centreline above the floor, feet, when its reader worked out its height.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centre_ft: Option<f64>,
}

/// A piece of equipment placed in the model.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Placed {
    pub tag: String,
    pub kind: String,
    /// Level code (`1`, `2`, `R`).
    pub level: String,
    /// The plan it was found on.
    pub sheet: String,
    /// The box, building feet (z: elevation).
    pub min_ft: [f64; 3],
    pub max_ft: [f64; 3],
    pub round: bool,
    /// Plan position and footprint: `outline` (drawn on the plan), `tag` (a box of the
    /// schedule's size at the tag; which way it faces is a guess) or `rule` (no size printed).
    pub footprint_from: String,
    /// `schedule` or `rule`.
    pub height_from: String,
    /// Where it hangs or stands: `floor` (on its level), `run` (centred on the run it is in) or
    /// `rule` (a hung item whose run has no known height).
    pub elevation_from: String,
    /// 0–1: high when the outline matches the printed size and the height is printed.
    pub confidence: f64,
    /// What the reader guessed, in words.
    pub flags: Vec<String>,
    pub connections: Vec<Connection>,
    pub title: String,
    pub properties: BTreeMap<String, String>,
}

impl Placed {
    /// The systems joined to it, sorted.
    pub fn systems(&self) -> Vec<String> {
        self.connections.iter().map(|c| c.system.clone()).filter(|s| !s.is_empty()).collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// The building spec's form (`mep.equipment[]` of the walk3d building spec), for a model
    /// drawn in building inches (12 units per foot) with the levels named as their codes.
    pub fn spec_json(&self, level_elevation_ft: f64) -> serde_json::Value {
        serde_json::json!({
            "tag": self.tag,
            key::KIND: self.kind,
            key::LEVEL: self.level,
            "min": [self.min_ft[0] * 12.0, self.min_ft[1] * 12.0],
            "max": [self.max_ft[0] * 12.0, self.max_ft[1] * 12.0],
            "bottom_ft": self.min_ft[2] - level_elevation_ft,
            "height_ft": self.max_ft[2] - self.min_ft[2],
            "round": self.round,
            "systems": self.systems(),
            "title": self.title,
            "properties": self.properties,
            "sources": {"footprint": self.footprint_from, "height": self.height_from, "elevation": self.elevation_from},
            key::CONFIDENCE: self.confidence,
        })
    }
}

/// Everything the reader found.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct EquipmentRead {
    pub tables: Vec<Table>,
    pub scheduled: Vec<Scheduled>,
    pub placed: Vec<Placed>,
    /// Scheduled tags not found on any plan, with why.
    pub unplaced: Vec<(String, String)>,
    /// What the reader couldn't do, in words (no schedule found, and why).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// The run graphs the connections were traced on, per level.
    #[serde(skip)]
    pub runs: BTreeMap<String, RunGraph>,
}

/// Printed system codes and the words a building spec's system names use for them (layer-name
/// parts: `M-DUCT-SUPP`, `P-DOMW-HW`, `Supply Air`), and words that rule a name out.
const SYSTEM_WORDS: &[(&str, &str, &[&str], &[&str])] = &[
    ("SA", "duct", &["SA", "SUPP", "SUPPLY", "SAS"], &[]),
    ("RA", "duct", &["RA", "RETN", "RETURN", "RTN", "RET"], &[]),
    ("EA", "duct", &["EA", "EXHS", "EXHAUST", "EXH"], &[]),
    ("OA", "duct", &["OA", "OUTSIDE", "OAIR", "FRESH"], &[]),
    ("CW", "pipe", &["CW", "DCW", "COLD"], &["CHW", "CHWS", "CHWR"]),
    ("HW", "pipe", &["HW", "DHW", "HWS", "HOT"], &["HWR", "HWC", "DHWR", "RETURN", "RECIRC", "RET", "CIRC"]),
    ("HWR", "pipe", &["HWR", "HWC", "DHWR", "HWRC", "RECIRC", "CIRC"], &[]),
    ("SAN", "pipe", &["SAN", "SANR", "SANI", "SS", "WAST", "WASTE", "SW"], &[]),
    ("V", "pipe", &["V", "VENT", "VNT"], &[]),
    ("G", "pipe", &["G", "GAS", "NG", "NGAS"], &[]),
    ("FP", "pipe", &["FP", "FIRE", "SPRK", "SPRINKLER", "SP"], &[]),
    ("CHW", "pipe", &["CHW", "CHWS"], &["CHWR", "RETURN"]),
    ("CHWR", "pipe", &["CHWR"], &[]),
    ("ST", "pipe", &["ST", "STRM", "STORM"], &[]),
];

/// The building spec's name for a system code the reader gave a `duct` or `pipe` run: the
/// spec's system of that name, else the one whose name has the code's words (`SA` →
/// `M-DUCT-SUPP`, `HW` → `P-DOMW-HW`). `systems` are the spec's (name, kind) pairs; `None`
/// when none of them is that system.
pub fn spec_system_name(code: &str, kind: &str, systems: &[(&str, &str)]) -> Option<String> {
    if let Some((n, _)) = systems.iter().find(|(n, _)| n.trim().eq_ignore_ascii_case(code.trim())) {
        return Some(n.to_string());
    }
    let (_, want, words, not) = SYSTEM_WORDS.iter().find(|(c, k, _, _)| c.eq_ignore_ascii_case(code.trim()) && *k == kind)?;
    systems
        .iter()
        .filter(|(_, k)| k.eq_ignore_ascii_case(want))
        .find(|(n, _)| {
            let up = n.to_ascii_uppercase();
            let parts: Vec<&str> = up.split(['-', '_', ' ', '.', '/']).filter(|w| !w.is_empty()).collect();
            parts.iter().any(|w| words.contains(w)) && !parts.iter().any(|w| not.contains(w))
        })
        .map(|(n, _)| n.to_string())
}

/// The trade of a printed system code (`HW` → `pipe`, `EA` → `duct`); none for a code
/// [`SYSTEM_WORDS`] doesn't have.
pub fn system_code_trade(code: &str) -> Option<&'static str> {
    SYSTEM_WORDS.iter().find(|(c, ..)| c.eq_ignore_ascii_case(code.trim())).map(|(_, k, ..)| *k)
}

/// The printed system code a building spec's system name is (`SA`, `M-DUCT-SUPP`, `P-DOMW-HW`
/// → `SA`, `SA`, `HW`), its `kind` the system's trade: the code it is by name, else the one its
/// name has the words of ([`spec_system_name`]'s match the other way round).
pub fn system_code_of_name(name: &str, kind: &str) -> Option<&'static str> {
    let n = name.trim();
    if let Some((c, ..)) = SYSTEM_WORDS.iter().find(|(c, k, ..)| c.eq_ignore_ascii_case(n) && k.eq_ignore_ascii_case(kind)) {
        return Some(c);
    }
    let up = n.to_ascii_uppercase();
    let parts: Vec<&str> = up.split(['-', '_', ' ', '.', '/']).filter(|w| !w.is_empty()).collect();
    SYSTEM_WORDS
        .iter()
        .filter(|(_, k, ..)| k.eq_ignore_ascii_case(kind))
        .find(|(_, _, words, not)| parts.iter().any(|w| words.contains(w)) && !parts.iter().any(|w| not.contains(w)))
        .map(|(c, ..)| *c)
}

/// The one system code a schedule's words name (`DHW` → `HW`, `TOILET EXHAUST` → `EA`): the code
/// one of whose words is a word of the text, none of its ruled-out words being one; none when
/// no code or more than one is named (`HOT WATER SUPPLY` names both hot water and supply air:
/// the words alone don't tell).
pub fn system_code_named(text: &str) -> Option<&'static str> {
    let up = text.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).take(MAX_ITEMS).collect();
    let mut found = SYSTEM_WORDS
        .iter()
        .filter(|(_, _, has, not)| words.iter().any(|w| has.contains(w)) && !words.iter().any(|w| not.contains(w)))
        .map(|(c, ..)| *c);
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// The placed equipment in the building spec's form (`mep.equipment[]` for `bspec.set`, drawing
/// inches = building feet × 12), with level codes turned into the spec's level names
/// (`level_names`: code → name) and the systems it joins into the spec's system names
/// (`systems`: the spec's (name, kind) pairs, see [`spec_system_name`]). Items on a level the
/// spec doesn't name are left out, and a system the spec doesn't have keeps its code; both are
/// said in the notes it gives back.
pub fn spec_equipment(
    read: &EquipmentRead,
    levels: &[Level],
    level_names: &[(&str, &str)],
    systems: &[(&str, &str)],
) -> (Vec<serde_json::Value>, Vec<String>) {
    let mut out = Vec::new();
    let mut notes = Vec::new();
    for p in read.placed.iter().take(MAX_ITEMS) {
        let Some((_, name)) = level_names.iter().find(|(c, _)| c.eq_ignore_ascii_case(&p.level)) else {
            notes.push(format!("{} is on level {}, which the building spec doesn't name: left out", p.tag, p.level));
            continue;
        };
        let mut names: Vec<String> = Vec::new();
        for c in p.connections.iter().filter(|c| !c.system.is_empty()) {
            let n = spec_system_name(&c.system, &c.kind, systems).unwrap_or_else(|| {
                let note = format!("{} joins {} {}, which isn't a system of the building spec: kept as {}", p.tag, c.kind, c.system, c.system);
                if !notes.contains(&note) {
                    notes.push(note);
                }
                c.system.clone()
            });
            if !names.contains(&n) {
                names.push(n);
            }
        }
        names.sort();
        let mut v = p.spec_json(elevation(levels, &p.level));
        v[key::LEVEL] = serde_json::json!(name);
        v["systems"] = serde_json::json!(names);
        out.push(v);
    }
    (out, notes)
}

// ---- Text helpers ------------------------------------------------------------------------------

struct Txt {
    value: String,
    at: Vec2,
    h: f64,
    /// Radians.
    rot: f64,
    layer: String,
}

fn texts(d: &Drawing) -> Vec<Txt> {
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_ITEMS) {
        if let EntityKind::Text(t) = &e.kind {
            let at = t.align_pt.unwrap_or(t.insert).xy();
            let value: String = t.value.trim().chars().take(MAX_CELL).collect();
            if at.is_finite() && t.height.is_finite() && t.height > 0.0 && !value.is_empty() {
                out.push(Txt {
                    value,
                    at,
                    h: t.height,
                    rot: if t.rotation.is_finite() { t.rotation } else { 0.0 },
                    layer: e.common.layer.to_string(),
                });
            }
        }
    }
    out
}

/// Axis-aligned closed 4-point polylines: (min, max, layer).
fn boxes(d: &Drawing) -> Vec<(Vec2, Vec2, String)> {
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_ITEMS) {
        let EntityKind::LwPolyline(p) = &e.kind else { continue };
        if !p.closed || p.vertices.len() != 4 {
            continue;
        }
        let pts: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
        if !pts.iter().all(|q| q.is_finite()) {
            continue;
        }
        let (lo, hi) = bounds(&pts);
        // Every corner on the bounding box's corners: axis-aligned.
        let on = |q: &Vec2| ((q.x - lo.x).abs() < 1e-6 || (q.x - hi.x).abs() < 1e-6) && ((q.y - lo.y).abs() < 1e-6 || (q.y - hi.y).abs() < 1e-6);
        if pts.iter().all(on) && hi.x - lo.x > 1e-9 && hi.y - lo.y > 1e-9 {
            out.push((lo, hi, e.common.layer.to_string()));
        }
    }
    out
}

fn bounds(pts: &[Vec2]) -> (Vec2, Vec2) {
    let lo = Vec2::new(pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min), pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min));
    let hi = Vec2::new(pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max), pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max));
    (lo, hi)
}

fn inside(p: Vec2, lo: Vec2, hi: Vec2) -> bool {
    p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y
}

/// Distance from `p` to a box (0 inside).
fn box_dist(p: Vec2, lo: Vec2, hi: Vec2) -> f64 {
    let dx = (lo.x - p.x).max(0.0).max(p.x - hi.x);
    let dy = (lo.y - p.y).max(0.0).max(p.y - hi.y);
    (dx * dx + dy * dy).sqrt()
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

/// A layer whose name says it holds equipment: `EQUIP`, `M-EQPM`, `P-EQPT`, `M-HVAC-EQUIP`.
/// Names are only a hint: shapes on other layers are read too, more carefully.
fn equipment_layer(layer: &str) -> bool {
    let up = layer.to_ascii_uppercase();
    up.split(['-', '_', ' ', '|', '$']).any(|w| w.starts_with("EQUIP") || w == "EQPM" || w == "EQPT" || w == "EQP")
}

/// A layer whose lines may be leaders from tags: text and annotation layers.
fn annotation_layer(layer: &str) -> bool {
    let up = layer.to_ascii_uppercase();
    up.split(['-', '_', ' ', '|', '$']).any(|w| ["TEXT", "ANNO", "NOTE", "NOTES", "LEADER", "LDR", "TAG", "TAGS", "IDEN", "SYMB"].contains(&w))
}

// ---- Schedules -----------------------------------------------------------------------------------

/// Read every table with a tag column on a sheet.
pub fn read_tables(d: &Drawing, sheet: &str) -> Vec<Table> {
    read_tables_keyed(d, sheet, is_tag_column)
}

/// [`read_tables`] with where each table is drawn, `[x0, y0, x1, y1]` (its header and rows): a
/// plan that prints a schedule beside its drawing (Q6702) has the schedule's tag cells to tell
/// from the plan's tags.
pub fn read_tables_placed(d: &Drawing, sheet: &str) -> Vec<(Table, [f64; 4])> {
    read_tables_placed_keyed(d, sheet, is_tag_column)
}

/// A text over a table's header in a cell standing on its header cells and narrower than this
/// share of the table is a group heading over some of its columns (`ELECTRICAL` over `VOLTS`,
/// `MCA`), not its title (which spans the table, or stands in no cell).
const GROUP_HEADING_SHARE: f64 = 0.95;

/// Most work (line pairs looked at) spent finding the cells of line-drawn tables on one sheet.
const MAX_GRID_WORK: usize = 5_000_000;

/// Horizontal (`y, x0, x1`) and vertical (`x, y0, y1`) straight lines of a drawing, any layer:
/// lines and the straight edges of polylines, those along a side merged into one (a rule drawn
/// in pieces, cell by cell, is one line).
fn rules(d: &Drawing, eps: f64) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    let (mut h, mut v) = (Vec::new(), Vec::new());
    let mut add = |a: Vec2, b: Vec2| {
        if !(a.is_finite() && b.is_finite()) || h.len() + v.len() >= MAX_ITEMS {
            return;
        }
        let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
        let tol = 1e-6 * dx.max(dy);
        if dx > eps && dy <= tol {
            h.push([(a.y + b.y) / 2.0, a.x.min(b.x), a.x.max(b.x)]);
        } else if dy > eps && dx <= tol {
            v.push([(a.x + b.x) / 2.0, a.y.min(b.y), a.y.max(b.y)]);
        }
    };
    for e in d.model.iter().take(MAX_ITEMS) {
        match &e.kind {
            EntityKind::Line(l) => add(l.a.xy(), l.b.xy()),
            EntityKind::LwPolyline(p) => {
                let n = p.vertices.len();
                for k in 0..if p.closed { n } else { n.saturating_sub(1) } {
                    if let (Some(x), Some(y)) = (p.vertices.get(k), p.vertices.get((k + 1) % n.max(1)))
                        && x.bulge == 0.0
                    {
                        add(x.p, y.p);
                    }
                }
            }
            _ => {}
        }
    }
    let merge = |mut ls: Vec<[f64; 3]>| -> Vec<[f64; 3]> {
        ls.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        let mut out: Vec<[f64; 3]> = Vec::with_capacity(ls.len());
        for l in ls {
            match out.last_mut() {
                Some(o) if near(o[0], l[0], eps * 0.1) && l[1] <= o[2] + eps * 0.1 => o[2] = o[2].max(l[2]),
                _ => out.push(l),
            }
        }
        out
    };
    (merge(h), merge(v))
}

/// The cells of tables drawn as grid lines: between two neighbouring vertical rules that both
/// cross just below a horizontal one, down to the next horizontal rule that spans them and that
/// both reach. Cells already drawn as boxes come out once (`have` holds them).
fn grid_cells(d: &Drawing, eps: f64, have: &[(Vec2, Vec2, String)]) -> Vec<(Vec2, Vec2, String)> {
    let (h, v) = rules(d, eps);
    if h.len() < 2 || v.len() < 2 {
        return Vec::new();
    }
    // Horizontal rules from the top down.
    let mut down: Vec<&[f64; 3]> = h.iter().collect();
    down.sort_by(|a, b| b[0].total_cmp(&a[0]));
    // Vertical rules by x (already sorted by `rules`).
    let key = |lo: Vec2, hi: Vec2| [lo.x, lo.y, hi.x, hi.y].map(|c| (c / (eps * 0.1).max(1e-9)).round() as i64);
    let mut seen: BTreeSet<[i64; 4]> = have.iter().map(|(lo, hi, _)| key(*lo, *hi)).collect();
    let mut out = Vec::new();
    let mut work = 0usize;
    for (ti, top) in down.iter().enumerate() {
        let y = top[0];
        let from = v.partition_point(|l| l[0] < top[1] - eps);
        let mut xs: Vec<&[f64; 3]> = Vec::new();
        for l in v.iter().skip(from) {
            work += 1;
            if l[0] > top[2] + eps || work > MAX_GRID_WORK {
                break;
            }
            if l[1] < y - eps && l[2] >= y - eps && xs.last().is_none_or(|p| !near(p[0], l[0], eps * 0.1)) {
                xs.push(l);
            }
        }
        for pair in xs.windows(2) {
            let [a, b] = pair else { continue };
            // The first rule below spanning a..b that both sides reach.
            let bottom = down.iter().skip(ti + 1).find(|r| {
                work += 1;
                r[0] < y - eps && r[1] <= a[0] + eps && r[2] >= b[0] - eps
            });
            if work > MAX_GRID_WORK || out.len() >= MAX_ITEMS {
                return out;
            }
            let Some(bot) = bottom else { continue };
            if a[1] > bot[0] + eps || b[1] > bot[0] + eps {
                continue;
            }
            let (lo, hi) = (Vec2::new(a[0], bot[0]), Vec2::new(b[0], y));
            if seen.insert(key(lo, hi)) {
                out.push((lo, hi, String::new()));
            }
        }
    }
    out
}

/// Texts sorted by x, for finding the one in a cell without looking at them all.
struct TextIndex<'a> {
    by_x: Vec<(usize, &'a Txt)>,
}

impl<'a> TextIndex<'a> {
    fn new(txt: &'a [Txt]) -> Self {
        let mut by_x: Vec<(usize, &Txt)> = txt.iter().enumerate().collect();
        by_x.sort_by(|a, b| a.1.at.x.total_cmp(&b.1.at.x));
        TextIndex { by_x }
    }

    /// The text in a cell: those whose point is inside it, line by line from the top, joined by
    /// a space (a header printed on two lines, `UNIT` over `TAG`, is `UNIT TAG`); a line printed
    /// twice over itself (a PDF's bold) once.
    fn in_cell(&self, lo: Vec2, hi: Vec2) -> Option<String> {
        let from = self.by_x.partition_point(|(_, t)| t.at.x < lo.x);
        let mut inner: Vec<&(usize, &Txt)> =
            self.by_x.iter().skip(from).take_while(|(_, t)| t.at.x <= hi.x).filter(|(_, t)| inside(t.at, lo, hi)).take(MAX_CELL_TEXTS).collect();
        if inner.len() <= 1 {
            return inner.first().map(|(_, t)| t.value.clone());
        }
        // One line: texts within half a text height of each other's baseline, left to right.
        inner.sort_by(|a, b| {
            let h = a.1.h.max(b.1.h) * 0.5;
            if (a.1.at.y - b.1.at.y).abs() <= h { a.1.at.x.total_cmp(&b.1.at.x).then(a.0.cmp(&b.0)) } else { b.1.at.y.total_cmp(&a.1.at.y) }
        });
        let mut parts: Vec<&str> = Vec::new();
        for (_, t) in inner {
            if parts.last() != Some(&t.value.as_str()) {
                parts.push(t.value.as_str());
            }
        }
        let joined = parts.join(" ");
        Some(joined.chars().take(MAX_CELL).collect())
    }
}

/// The cells of the tables a drawing draws, `[x0, y0, x1, y1]`: closed boxes and the spaces
/// between grid lines (as [`read_tables`] finds them), on any layer, keyed or not. Empty for a
/// drawing of no lettering.
pub fn table_cells(d: &Drawing) -> Vec<[f64; 4]> {
    let txt = texts(d);
    let h = txt.iter().map(|t| t.h).fold(f64::INFINITY, f64::min);
    if !h.is_finite() {
        return Vec::new();
    }
    let mut all = boxes(d);
    let grid = grid_cells(d, h * 0.3, &all);
    all.extend(grid);
    all.into_iter().map(|(lo, hi, _)| [lo.x, lo.y, hi.x, hi.y]).collect()
}

/// As [`read_tables`], with tables keyed by the columns `is_key` accepts (a fixture schedule's
/// `TYPE`, say).
///
/// A table is a header row of cells, one holding a key column's name, with rows of cells under
/// it. Cells are closed boxes or the spaces between grid lines, on any layer (drafters put
/// schedules on `BORDER`, `M-ANNO-SCHD`, `G-ANNO-TABL`…); each table is found from its key
/// cell, so a sheet's other boxes and lines cost little.
pub fn read_tables_keyed(d: &Drawing, sheet: &str, is_key: fn(&str) -> bool) -> Vec<Table> {
    read_tables_placed_keyed(d, sheet, is_key).into_iter().map(|(t, _)| t).collect()
}

/// [`read_tables_keyed`] with where each table is drawn (see [`read_tables_placed`]).
///
/// A header of two tiers (a group heading, `ELECTRICAL` over `VOLTS`, `MCA`, `MOCP`, beside a
/// tag cell that spans both) is read by its lower tier: the header row's cells are those sharing
/// its bottom edge, however tall. The group heading is no title: the title spans the table.
pub fn read_tables_placed_keyed(d: &Drawing, sheet: &str, is_key: fn(&str) -> bool) -> Vec<(Table, [f64; 4])> {
    let txt = texts(d);
    let h = txt.iter().map(|t| t.h).fold(f64::INFINITY, f64::min);
    if !h.is_finite() {
        return Vec::new();
    }
    let eps = h * 0.3;
    let mut all = boxes(d);
    let grid = grid_cells(d, eps, &all);
    all.extend(grid);
    let index = TextIndex::new(&txt);
    // Cells sorted by their left and right sides.
    let mut by_lo: Vec<usize> = (0..all.len()).collect();
    by_lo.sort_by(|a, b| all.get(*a).map(|c| c.0.x).unwrap_or(0.0).total_cmp(&all.get(*b).map(|c| c.0.x).unwrap_or(0.0)));
    let mut by_hi: Vec<usize> = (0..all.len()).collect();
    by_hi.sort_by(|a, b| all.get(*a).map(|c| c.1.x).unwrap_or(0.0).total_cmp(&all.get(*b).map(|c| c.1.x).unwrap_or(0.0)));
    // The cells whose left (right) side is at x.
    let left_at = |x: f64| {
        let from = by_lo.partition_point(|i| all.get(*i).is_some_and(|c| c.0.x < x - eps));
        by_lo.iter().skip(from).filter_map(|i| all.get(*i)).take_while(move |c| c.0.x <= x + eps)
    };
    let right_at = |x: f64| {
        let from = by_hi.partition_point(|i| all.get(*i).is_some_and(|c| c.1.x < x - eps));
        by_hi.iter().skip(from).filter_map(|i| all.get(*i)).take_while(move |c| c.1.x <= x + eps)
    };
    // A header row's cells share its bottom edge (a two-tier header's lower cells beside a tag
    // cell spanning both tiers).
    let same_row = |a: &(Vec2, Vec2, String), lo: Vec2, _hi: Vec2| near(a.0.y, lo.y, eps) && a.1.y - a.0.y > eps;
    // A header cell: a cell in the row holding a text.
    let header = |c: &(Vec2, Vec2, String)| index.in_cell(c.0, c.1).map(|t| (c.0, c.1, t));
    // Key cells: the smallest cell around each key column's name, top to bottom.
    let mut keys: Vec<&(Vec2, Vec2, String)> = txt
        .iter()
        .filter(|t| is_key(&t.value))
        .filter_map(|t| {
            all.iter()
                .filter(|(lo, hi, _)| inside(t.at, *lo, *hi) && hi.y - lo.y > eps)
                .min_by(|a, b| ((a.1.x - a.0.x) * (a.1.y - a.0.y)).total_cmp(&((b.1.x - b.0.x) * (b.1.y - b.0.y))))
        })
        .collect();
    keys.sort_by(|a, b| b.0.y.total_cmp(&a.0.y).then(a.0.x.total_cmp(&b.0.x)));
    let mut starts: Vec<(f64, f64, f64)> = Vec::new();
    let mut out = Vec::new();
    for key in keys {
        if out.len() >= MAX_TABLES {
            break;
        }
        let Some(seed) = header(key) else { continue };
        // The row: cells joined edge to edge, walked left to its first, then right.
        let mut first = seed.clone();
        for _ in 0..MAX_COLS {
            let Some(c) = right_at(first.0.x).filter(|c| same_row(c, first.0, first.1)).find_map(header) else { break };
            first = c;
        }
        if starts.iter().any(|s| near(s.0, first.0.x, eps) && near(s.1, first.0.y, eps) && near(s.2, first.1.y, eps)) {
            continue;
        }
        starts.push((first.0.x, first.0.y, first.1.y));
        let mut cols: Vec<(Vec2, Vec2, String)> = vec![first.clone()];
        while cols.len() < MAX_COLS {
            let Some(last) = cols.last() else { break };
            let Some(c) = left_at(last.1.x).filter(|c| same_row(c, last.0, last.1)).find_map(header) else { break };
            cols.push(c);
        }
        let names: Vec<String> = cols.iter().map(|c| c.2.clone()).collect();
        if !names.iter().any(|n| is_key(n)) {
            continue;
        }
        // The title: the lowest text just above the header row (its tallest cell's top), not a
        // group heading over some of its columns (a text in a cell narrower than most of the
        // table).
        let top_of = cols.iter().map(|c| c.1.y).fold(first.1.y, f64::max);
        let row_h = cols.iter().map(|c| c.1.y - c.0.y).fold(f64::INFINITY, f64::min);
        let row_h = if row_h.is_finite() && row_h > 0.0 { row_h } else { first.1.y - first.0.y };
        let right = cols.last().map_or(first.1.x, |c| c.1.x);
        let width = right - first.0.x;
        let group_heading = |t: &&Txt| {
            all.iter().filter(|(lo, hi, _)| inside(t.at, *lo, *hi) && hi.y - lo.y > eps).any(|(lo, hi, _)| {
                hi.x - lo.x < width * GROUP_HEADING_SHARE
                    && lo.x >= first.0.x - eps
                    && hi.x <= right + eps
                    && cols.iter().any(|c| near(lo.y, c.1.y, eps))
            })
        };
        let title = txt
            .iter()
            .filter(|t| t.at.y > first.0.y + eps && t.at.y < top_of + row_h * 2.5 && t.at.x >= first.0.x - eps && t.at.x < right)
            .filter(|t| !cols.iter().any(|c| inside(t.at, c.0, c.1)))
            .filter(|t| !group_heading(t))
            .min_by(|a, b| a.at.y.total_cmp(&b.at.y))
            .map(|t| t.value.clone())
            .unwrap_or_default();
        // Rows: cells under each column, stacked edge to edge.
        let mut rows = Vec::new();
        let mut top = first.0.y;
        while rows.len() < MAX_ROWS {
            let below =
                |c: &(Vec2, Vec2, String)| left_at(c.0.x).find(|(lo, hi, _)| near(hi.x, c.1.x, eps) && near(hi.y, top, eps) && hi.y - lo.y > eps);
            let Some(first_cell) = cols.first().and_then(below) else { break };
            let mut row = BTreeMap::new();
            for c in &cols {
                if let Some((lo, hi, _)) = below(c)
                    && let Some(t) = index.in_cell(*lo, *hi)
                {
                    row.insert(c.2.clone(), t);
                }
            }
            top = first_cell.0.y;
            if !row.is_empty() {
                rows.push(row);
            }
        }
        out.push((Table { sheet: sheet.to_string(), title, columns: names, rows }, [first.0.x, top, right, top_of]));
    }
    out
}

/// A schedule column holding each row's tag (`TAG`, `MARK`, `SYMBOL`), however qualified
/// (`UNIT TAG`, `EQUIP. TAG`, `FAN MARK`, `TAG NO.`), or a unit's number or designation (`UNIT`,
/// `UNIT NO.`, `DESIGNATION`): document format, the same on every set.
pub fn is_tag_column(n: &str) -> bool {
    let up = n.trim().to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    // A number word at the end (`TAG NO.`, `UNIT #`) says the same.
    let core: &[&str] = match words.split_last() {
        Some((last, rest)) if !rest.is_empty() && matches!(*last, "NO" | "NUMBER" | "ID") => rest,
        _ => &words,
    };
    if core.is_empty() || core.len() > 3 {
        return false;
    }
    let last = core.last().copied().unwrap_or_default();
    matches!(last, "TAG" | "MARK" | "SYMBOL" | "DESIGNATION")
        || (core.len() == 1 && last == "UNIT" && words.len() <= 2)
        || (core.len() == 2 && core.first() == Some(&"UNIT") && last == "NAME")
        || (words.len() == 2 && matches!(core, ["EQUIPMENT" | "EQUIP"]))
}

/// What a schedule's rows are, from its title; `Some("")` for tables that aren't equipment.
pub fn kind_from_title(title: &str) -> Option<&'static str> {
    let t = title.to_ascii_uppercase();
    let has = |w: &str| t.contains(w);
    // A whole word (or its plural): `DOOR SCHEDULE`, never the `DOOR` of `OUTDOOR AIR UNIT`.
    let words: Vec<&str> = t.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let word = |w: &str| words.iter().any(|x| *x == w || x.strip_suffix('S') == Some(w));
    if has("AIR DEVICE") || has("DIFFUSER") || has("GRILLE") || has("FIXTURE") || has("SHEET INDEX") || has("LIGHT") || word("DOOR") || word("WINDOW")
    {
        return Some("");
    }
    // Electrical gear, its lugs and feeders: the gear reader's (`crate::gear_reader`).
    if has("ELECTRICAL") || has("LUG") || has("FEEDER") || has("PANEL") || has("SWITCHBOARD") {
        return Some("");
    }
    // The schedule titles the rules data names (`HEAT PUMP` before `PUMP`, `FAN COIL` before
    // `FAN`, `PACKAGED TERMINAL` before `PACKAGED`): the first pair whose words the title has.
    if let Some((_, kind)) = crate::wordrules::pairs("equipment.kind_by_title_words").iter().find(|(w, _)| has(w)) {
        return Some(*kind);
    }
    Some(if has("ROOFTOP") || has("RTU") || has("PACKAGED") {
        "rtu"
    } else if has("AIR HANDL") || has("AHU") {
        "ahu"
    } else if has("VAV") || has("TERMINAL UNIT") || has("VARIABLE AIR") || has("FAN POWERED") {
        "vav"
    } else if has("CONDENSING") || has("CONDENSER") {
        "condensing_unit"
    } else if has("EXHAUST FAN") {
        "exhaust_fan"
    } else if has("FAN") {
        "fan"
    } else if has("PUMP") {
        "pump"
    } else if has("WATER HEATER") {
        "water_heater"
    } else if has("GAS METER") {
        "gas_meter"
    } else {
        return None;
    })
}

/// What a tag names, from its prefix (`AHU-1` → `ahu`).
pub fn kind_from_tag(tag: &str) -> Option<&'static str> {
    let prefix: String = tag.trim().to_ascii_uppercase().chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    crate::wordrules::pair_value("equipment.kind_by_tag_prefix", prefix.as_str())
}

/// Feet from a printed length: `12'-0"`, `8'-7 1/2"`, `2'`, `30"`, or a bare number in `unit`
/// (inches when the column says `(IN)`, else feet).
pub fn parse_length_ft(s: &str, inches_default: bool) -> Option<f64> {
    let s = s.trim().replace(['\u{2019}', '\u{2032}'], "'").replace(['\u{201d}', '\u{2033}'], "\"");
    if s.starts_with('-') {
        return None;
    }
    let num = |t: &str| -> Option<f64> {
        let t = t.trim().trim_end_matches('"').trim();
        if t.is_empty() {
            return Some(0.0);
        }
        // `7 1/2`, `1/2`, `7-1/2`, `7.5`.
        let mut total = 0.0;
        for part in t.split([' ', '-']).filter(|p| !p.is_empty()) {
            total += match part.split_once('/') {
                Some((a, b)) => {
                    let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
                    if b == 0.0 {
                        return None;
                    }
                    a / b
                }
                None => part.parse::<f64>().ok()?,
            };
        }
        Some(total)
    };
    let v = if let Some((f, i)) = s.split_once('\'') {
        num(f)? + num(i.trim_start_matches('-'))? / 12.0
    } else if s.ends_with('"') {
        num(&s)? / 12.0
    } else {
        let v = num(&s)?;
        if inches_default { v / 12.0 } else { v }
    };
    (v.is_finite() && v > 0.0 && v < 1_000.0).then_some(v)
}

/// A printed size from its column name and cell: `SIZE (L x W x H)` = `12'-0" x 6'-0" x 5'-0"`,
/// `SIZE (DIA x H)` = `2'-0" x 5'-0"`, `DIMENSIONS (IN)` = `36 x 30 x 33`.
pub fn parse_size(column: &str, cell: &str) -> Option<([f64; 3], bool)> {
    let col = column.to_ascii_uppercase();
    let inches = col.contains("(IN)") || col.contains("INCH");
    let labels: Vec<String> =
        col.split_once('(').map(|(_, r)| r.trim_end_matches(')').split(['x', 'X', '×']).map(|p| p.trim().to_string()).collect()).unwrap_or_default();
    let parts: Vec<f64> = cell.split(['x', 'X', '×']).map(|p| parse_length_ft(p, inches)).collect::<Option<Vec<_>>>()?;
    let round = labels.first().is_some_and(|l| l.starts_with("DIA") || l == "D" || l == "Ø");
    match (round, parts.as_slice()) {
        (true, [d, h]) => Some(([*d, *d, *h], true)),
        (true, [d]) => Some(([*d, *d, 0.0], true)),
        (false, [l, w, h]) => Some(([*l, *w, *h], false)),
        (false, [l, w]) => Some(([*l, *w, 0.0], false)),
        _ => None,
    }
}

/// The kind of a unit a mechanical equipment schedule lists that nothing names more closely.
pub const MECHANICAL_EQUIPMENT: &str = "mechanical_equipment";

/// Most tags one schedule row may name (`WH-4,5,6`).
const MAX_ROW_TAGS: usize = 50;

/// The tags one row's tag cell names: itself, else each of a list (`WH-4,5,6`, `WH-4, WH-5 & WH-6`:
/// a number alone takes the first tag's letters) or a range (`WH-4 THRU 6`, `P-1 THROUGH P-4`).
pub fn row_tags(cell: &str) -> Vec<String> {
    // The tag without the quotes or brackets it may be printed in (Q6745).
    let t = cadaddy_walk3d::marks::bare_mark(cell).to_ascii_uppercase();
    // `WH-4` → (`WH-`, `4`): its letters and the number after them.
    let split = |tag: &str| -> Option<(String, String)> {
        let i = tag.char_indices().rev().take_while(|(_, c)| c.is_ascii_digit()).last().map(|(i, _)| i)?;
        let (head, num) = tag.split_at(i);
        (!head.is_empty() && head.chars().next().is_some_and(|c| c.is_ascii_alphabetic())).then(|| (head.to_string(), num.to_string()))
    };
    let words: Vec<&str> = t.split_whitespace().collect();
    if let Some(at) = words.iter().position(|w| *w == "THRU" || *w == "THROUGH" || *w == "TO") {
        let first = words.get(..at).map(|w| w.concat()).unwrap_or_default();
        let last = words.get(at + 1..).map(|w| w.concat()).unwrap_or_default();
        if let (Some((head, a)), Ok(b)) = (split(&first), last.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<usize>())
            && let Ok(a) = a.parse::<usize>()
            && a <= b
            && b - a < MAX_ROW_TAGS
            && (last.chars().all(|c| c.is_ascii_digit()) || split(&last).is_some_and(|(h, _)| h == head))
        {
            let width = if first.ends_with(&format!("0{a}")) { first.len() - head.len() } else { 0 };
            return (a..=b).map(|n| format!("{head}{n:0width$}")).collect();
        }
        return vec![t];
    }
    if !t.contains(',') && !t.contains('&') {
        return vec![t];
    }
    let parts: Vec<String> = t.split([',', '&']).map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).take(MAX_ROW_TAGS).collect();
    let Some(head) = parts.first().and_then(|p| split(p)).map(|(h, _)| h) else { return vec![t] };
    let mut out: Vec<String> = Vec::new();
    for p in parts {
        let tag = if p.chars().all(|c| c.is_ascii_digit()) { format!("{head}{p}") } else { p };
        if split(&tag).is_none() {
            // Not a list of tags (a note in the cell).
            return vec![t];
        }
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    out
}

/// What a row of a table whose title names no equipment is, by the words of its name (a
/// plumbing fixture schedule's `GAS WATER HEATER`; rules data `equipment.kind_by_row_words`):
/// the columns that name the item, else its description.
fn kind_from_row(columns: &[String], row: &BTreeMap<String, String>) -> Option<&'static str> {
    name_cells(columns, row).into_iter().find_map(|v| kind_by_row_words(v))
}

/// The equipment a row's name or model cell says it is (rules data
/// `equipment.kind_by_row_words`, the first pair whose words it has), by its words before those
/// naming its parts (`equipment.row_part_words`: a `HOSE BIBB WITH BACKFLOW PREVENTER` is a hose
/// bibb, Q6983).
fn kind_by_row_words(cell: &str) -> Option<&'static str> {
    let part = crate::wordrules::words("equipment.row_part_words");
    let words: Vec<String> = cell.split_whitespace().map(str::to_ascii_uppercase).collect();
    let end = words.iter().position(|w| part.iter().any(|p| w == p || (p.ends_with('/') && w.starts_with(p)))).unwrap_or(words.len());
    let v = words.get(..end).unwrap_or(&[]).join(" ");
    crate::wordrules::pairs("equipment.kind_by_row_words").iter().find(|(w, _)| v.contains(w)).map(|(_, k)| *k)
}

/// The equipment a plumbing fixture schedule's row names (rules data
/// `equipment.kind_by_row_words`): by its fixture name, else (none printed) its description, as
/// [`scheduled`] reads the row; none for a fixture's row.
pub fn row_named_equipment(fixture: &str, description: &str) -> Option<&'static str> {
    if fixture.trim().is_empty() { kind_by_row_words(description) } else { kind_by_row_words(fixture) }
}

/// Whether a kind is an in-line device (rules data `equipment.in_line_kinds`: a mixing valve, a
/// backflow preventer, a water meter): part of its pipe, hung in its run, joined to pipes only.
pub fn in_line_kind(kind: &str) -> bool {
    crate::wordrules::words("equipment.in_line_kinds").contains(&kind)
}

/// The cells of a row that name its item: the columns that name it, else its description.
fn name_cells<'a>(columns: &[String], row: &'a BTreeMap<String, String>) -> Vec<&'a String> {
    const NAME: [&str; 6] = ["FIXTURE", "EQUIPMENT", "ITEM", "NAME", "TYPE", "DESCRIPTION"];
    let name_cols: Vec<&String> = columns.iter().filter(|c| NAME.iter().take(5).any(|n| c.trim().eq_ignore_ascii_case(n))).collect();
    let cols: Vec<&String> =
        if name_cols.is_empty() { columns.iter().filter(|c| c.trim().eq_ignore_ascii_case("DESCRIPTION")).collect() } else { name_cols };
    cols.iter().filter_map(|c| row.get(*c)).collect()
}

/// What a row of a schedule whose title names no kind (`MECHANICAL EQUIPMENT SCHEDULE`) is, by
/// its name or description read as a title would be (`ROOFTOP UNIT`, `MAKE-UP AIR UNIT`).
fn kind_from_row_name(columns: &[String], row: &BTreeMap<String, String>) -> Option<&'static str> {
    name_cells(columns, row).into_iter().find_map(|v| kind_from_title(v).filter(|k| !k.is_empty()))
}

/// Whether a title names a schedule of mechanical equipment whose kinds it doesn't say
/// (`MECHANICAL EQUIPMENT SCHEDULE`, `HVAC EQUIPMENT SCHEDULE`): a tagged row there is a unit
/// even when neither its tag's letters nor its name say which kind.
fn mechanical_equipment_title(title: &str) -> bool {
    let t = title.to_ascii_uppercase();
    (t.contains("MECHANICAL") || t.contains("HVAC")) && t.contains("EQUIPMENT")
}

/// A tag as schedules print one: letters, then a number (`RTU-1`, `EF1`, `AC-2A`).
pub fn tag_shaped(s: &str) -> bool {
    let t = cadaddy_walk3d::marks::bare_mark(s).to_ascii_uppercase();
    let letters: String = t.chars().take_while(char::is_ascii_alphabetic).collect();
    let rest = t.get(letters.len()..).unwrap_or("").trim_start_matches(['-', ' ']);
    (1..=5).contains(&letters.len())
        && !rest.is_empty()
        && rest.len() <= 4
        && rest.chars().next().is_some_and(|c| c.is_ascii_digit())
        && rest.chars().all(|c| c.is_ascii_alphanumeric())
}

/// A schedule printed on its side (Q6702): its tag column's name over the units' tags across the
/// top (`UNIT TAG | RTU-1 | RTU-2`), each row below a property (`TONS | 5 | 7.5`). Turned so
/// each unit is a row of its properties; none for a table that isn't printed so (its header's
/// other cells aren't all tags, or its tag column holds tags).
pub fn transposed(t: &Table) -> Option<Table> {
    let tag_col = t.columns.iter().find(|c| is_tag_column(c))?;
    let units: Vec<&String> = t.columns.iter().filter(|c| *c != tag_col).collect();
    if units.is_empty() || !units.iter().all(|c| row_tags(c).iter().all(|x| tag_shaped(x))) {
        return None;
    }
    let names: Vec<&String> = t.rows.iter().filter_map(|r| r.get(tag_col)).collect();
    if names.is_empty() || names.iter().filter(|n| tag_shaped(n)).count() * 2 > names.len() {
        return None;
    }
    let mut columns = vec![tag_col.clone()];
    for n in &names {
        if !columns.contains(n) && columns.len() < MAX_ROWS {
            columns.push((*n).clone());
        }
    }
    let rows = units
        .iter()
        .map(|u| {
            let mut row = BTreeMap::new();
            row.insert(tag_col.clone(), (*u).clone());
            for r in &t.rows {
                if let (Some(n), Some(v)) = (r.get(tag_col), r.get(*u)) {
                    row.entry(n.clone()).or_insert_with(|| v.clone());
                }
            }
            row
        })
        .collect();
    Some(Table { sheet: t.sheet.clone(), title: t.title.clone(), columns, rows })
}

/// Whether a table lists plumbing fixtures: a fixture schedule that isn't a light's
/// (`PLUMBING FIXTURE SCHEDULE`), a table whose rows a `FIXTURE` column names (a sanitary
/// sizing table's `WATER CLOSET | P-1 | 4 DFU`), or a table under a title naming no equipment
/// whose columns are a fixture schedule's ([`fixture_columns`]: `PLUMBING SCHEDULE`, `MARK |
/// DESCRIPTION | CW | HW | W | V`), or a drainage specialty schedule (its drains: [`fixture_row`]).
fn lists_fixtures(t: &Table) -> bool {
    let title = t.title.to_ascii_uppercase();
    let schedule = title.contains("FIXTURE") && !title.contains("LIGHT") && !title.contains("LUMINAIRE");
    schedule
        || is_drain_specialty_title(&t.title)
        || t.columns.iter().any(|c| c.trim().eq_ignore_ascii_case("FIXTURE"))
        || (kind_from_title(&t.title).is_none() && fixture_columns(t))
}

/// Whether a title names a schedule of drainage specialties (`DRAINAGE PIPE SPECIALTY SCHEDULE`,
/// `FLOOR DRAIN SCHEDULE`: rules data `schedules.drain_specialty_titles`): a table beside the
/// fixture schedule listing the floor drains, floor sinks and roof drains under their own plan
/// marks.
pub fn is_drain_specialty_title(title: &str) -> bool {
    let t: String = title.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    crate::wordrules::words("schedules.drain_specialty_titles").iter().any(|w| t.contains(&w.to_ascii_uppercase()))
}

/// Whether a row of `t` may be a plumbing fixture: any row of a fixture table; of a drainage
/// specialty schedule ([`is_drain_specialty_title`]) only a drain's, its name or description
/// naming a waste receptor or a drain (rules data `fixtures.drain_receptor_words`: a floor drain,
/// a floor sink, a roof drain). Code makes those fixtures (IPC Table 709.1); a cleanout or a trap
/// primer listed beside them is not one.
fn fixture_row(t: &Table, row: &BTreeMap<String, String>) -> bool {
    if !is_drain_specialty_title(&t.title) {
        return true;
    }
    let words = crate::wordrules::words("fixtures.drain_receptor_words");
    let named = name_cells(&t.columns, row);
    let cells: Vec<&String> = if named.is_empty() { row.values().collect() } else { named };
    cells.iter().any(|v| {
        let v: String = v.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
        words.iter().any(|w| v.contains(&w.to_ascii_uppercase()))
    })
}

/// Whether a table's columns are a plumbing fixture schedule's (Q6928): two or more of a
/// fixture's rough-in connections (`CW`, `HW`, `WASTE`, `VENT`: rules data
/// `equipment.fixture_rough_in_columns`) and none of what a unit does (`HEAD`, `HP`, `FLUID
/// PUMPED`, `MBH`: `equipment.duty_columns`). A pump schedule prints a pump's duty, a fixture
/// schedule its rough-ins: a `P-1` there is a fixture, never a pump by its letters.
fn fixture_columns(t: &Table) -> bool {
    let words_of = |c: &str| -> Vec<String> {
        c.to_ascii_uppercase().split(|ch: char| !ch.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
    };
    // A rule's words in a column's, whole words in order; a rule of one letter (`W`, `V`) only as
    // the whole column's name.
    let names = |col: &[String], rule: &str| {
        let r = words_of(rule);
        match r.as_slice() {
            [] => false,
            [one] if one.len() == 1 => col == r.as_slice(),
            _ => col.windows(r.len()).any(|w| w == r.as_slice()),
        }
    };
    let columns: Vec<Vec<String>> = t.columns.iter().map(|c| words_of(c)).collect();
    let any_of = |col: &[String], rules: &[&str]| rules.iter().any(|r| names(col, r));
    let duty = crate::wordrules::words("equipment.duty_columns");
    if columns.iter().any(|c| any_of(c, duty)) {
        return false;
    }
    let rough_in = crate::wordrules::words("equipment.fixture_rough_in_columns");
    columns.iter().filter(|c| any_of(c, rough_in)).count() >= 2
}

/// The tags the tables list as plumbing fixtures (Q6894): each row of a table that lists them
/// ([`lists_fixtures`]) whose own words name no equipment (`BOOSTER PUMP`: rules data
/// `equipment.kind_by_row_words`), a drainage specialty schedule's drains only ([`fixture_row`]). Such a tag is a fixture wherever else it is printed: no other
/// table's tag prefix makes it equipment (`P-` is a plumbing schedule's prefix, `P-1` a water
/// closet, not a pump).
pub fn fixture_tags(tables: &[Table]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for t in tables.iter().filter(|t| lists_fixtures(t)) {
        let Some(tag_col) = t.columns.iter().find(|c| is_tag_column(c)) else { continue };
        for row in &t.rows {
            let Some(cell) = row.get(tag_col).map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty()) else { continue };
            if row_equipment_kind(&t.columns, row).is_none() && fixture_row(t, row) {
                out.extend(row_tags(&cell));
            }
        }
    }
    out
}

/// One plumbing fixture a table lists ([`fixture_names`]): its tag, its name, and the table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListedFixture {
    pub tag: String,
    /// `TWO BOWL SINK`, as the table names it.
    pub fixture: String,
    pub sheet: String,
    pub title: String,
    /// Its remarks column, when it has one.
    pub remarks: String,
}

/// A model column's words before its model number (`WATER CLOSET WC-100 ELONGATED` → `WATER
/// CLOSET`, `TWO BOWL SINK BY OWNER` whole): the words up to the first that holds letters and digits
/// both, or three digits or more.
fn name_before_model(v: &str) -> String {
    let words: Vec<&str> = v.split_whitespace().collect();
    let model = |w: &str| {
        let letters = w.chars().any(|c| c.is_ascii_alphabetic());
        let digits = w.chars().filter(char::is_ascii_digit).count();
        (letters && digits > 0) || digits >= 3
    };
    let end = words.iter().position(|w| model(w)).unwrap_or(words.len());
    words.get(..end).unwrap_or(&[]).join(" ")
}

/// A fixture's name split from the words saying who supplies it, from the word `BY` on
/// (`TWO BOWL SINK BY OWNER` → `TWO BOWL SINK`, `BY OWNER`).
fn split_supplier(name: &str) -> (String, String) {
    let words: Vec<&str> = name.split_whitespace().collect();
    match words.iter().position(|w| w.eq_ignore_ascii_case("BY")) {
        Some(i) => (words.get(..i).unwrap_or(&[]).join(" "), words.get(i..).unwrap_or(&[]).join(" ")),
        None => (words.join(" "), String::new()),
    }
}

/// The plumbing fixtures the tables list ([`fixture_tags`]), each named as its table names it: a
/// `FIXTURE` (or other name) column's cell, else its description's, else its model column's
/// words before the model number (a schedule printing `MODEL NUMBER | TWO BOWL SINK BY
/// OWNER`), the supplier's words left to its remarks. A fixture schedule's rows before another
/// table's (a sanitary sizing table's `2 BOWL SINK`), the first table naming a tag wins; rows
/// naming nothing are left out (Q6894).
pub fn fixture_names(tables: &[Table]) -> Vec<ListedFixture> {
    let listed = fixture_tags(tables);
    let mut order: Vec<&Table> = tables.iter().filter(|t| lists_fixtures(t)).collect();
    // A schedule (titled so) before a table that only names its rows' fixtures.
    order.sort_by_key(|t| !t.title.to_ascii_uppercase().contains("FIXTURE"));
    let mut out: Vec<ListedFixture> = Vec::new();
    for t in order {
        let Some(tag_col) = t.columns.iter().find(|c| is_tag_column(c)) else { continue };
        for row in &t.rows {
            let Some(cell) = row.get(tag_col).map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty()) else { continue };
            let name = name_cells(&t.columns, row).into_iter().map(|v| v.trim().to_string()).find(|v| !v.is_empty()).or_else(|| {
                row.iter()
                    .filter(|(c, _)| c.to_ascii_uppercase().contains("MODEL"))
                    .map(|(_, v)| name_before_model(v))
                    .find(|v| v.chars().any(|c| c.is_ascii_alphabetic()))
            });
            let Some(name) = name else { continue };
            // Who supplies it (`... BY OWNER`, `BY OTHERS`) is no part of its
            // name: kept with its remarks; a row naming only its supplier names nothing.
            let (name, supplier) = split_supplier(&name);
            if !name.chars().any(|c| c.is_ascii_alphabetic()) {
                continue;
            }
            let remarks = row.iter().find(|(c, _)| c.to_ascii_uppercase().contains("REMARK")).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
            let remarks = [supplier, remarks].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("; ");
            for tag in row_tags(&cell) {
                if listed.contains(&tag) && !out.iter().any(|x| x.tag == tag) {
                    out.push(ListedFixture { tag, fixture: name.clone(), sheet: t.sheet.clone(), title: t.title.clone(), remarks: remarks.clone() });
                }
            }
        }
    }
    out
}

/// The equipment a fixture table's row names by its words (rules data
/// `equipment.kind_by_row_words`): its name columns' ([`kind_from_row`]); with no name or
/// description column, its model's (a fixture schedule printing each item's name with its model
/// number: `MODEL NUMBER | WATER HEATER WH-50`).
fn row_equipment_kind(columns: &[String], row: &BTreeMap<String, String>) -> Option<&'static str> {
    if !name_cells(columns, row).is_empty() {
        return kind_from_row(columns, row);
    }
    row.iter().filter(|(c, _)| c.to_ascii_uppercase().contains("MODEL")).find_map(|(_, v)| kind_by_row_words(v))
}

/// The scheduled equipment in the tables (one per tag; the first table naming a tag wins). A
/// row naming several tags (`WH-4,5,6`) is one piece of equipment per tag. A tag a table lists
/// as a plumbing fixture ([`fixture_tags`]) is equipment only by its row's words, never by its
/// prefix or its table's lack of a title.
pub fn scheduled(tables: &[Table]) -> Vec<Scheduled> {
    let mut out: Vec<Scheduled> = Vec::new();
    let fixtures_listed = fixture_tags(tables);
    for t in tables {
        // A schedule printed on its side, a unit to a column: a unit to a row.
        let turned = transposed(t);
        let t = turned.as_ref().unwrap_or(t);
        let by_title = kind_from_title(&t.title);
        let title = t.title.to_ascii_uppercase();
        // A fixture schedule's equipment rows (a plumbing fixture schedule's water heaters);
        // never a light fixture's.
        let fixtures = title.contains("FIXTURE") && !title.contains("LIGHT") && !title.contains("LUMINAIRE");
        if by_title == Some("") && !fixtures {
            continue;
        }
        let Some(tag_col) = t.columns.iter().find(|c| is_tag_column(c)) else { continue };
        for row in &t.rows {
            let Some(cell) = row.get(tag_col).map(|s| s.trim().to_ascii_uppercase()).filter(|s| !s.is_empty()) else { continue };
            let by_row = || kind_from_row(&t.columns, row);
            // A plumbing fixture's tag (this table's rows are fixtures, or a fixture schedule
            // lists it): equipment only where its row's words say so.
            let fixture = (by_title.is_none() && lists_fixtures(t)) || row_tags(&cell).iter().any(|x| fixtures_listed.contains(x));
            let Some((kind, from)) = (match (by_title, kind_from_tag(&cell)) {
                (None, _) if fixture => row_equipment_kind(&t.columns, row).map(|k| (k, "row")),
                // A fixture schedule: only its rows that name equipment.
                (Some(""), _) => by_row().map(|k| (k, "row")),
                // A fan schedule's exhaust fans.
                (Some("fan"), Some("exhaust_fan")) => Some(("exhaust_fan", "title")),
                (Some(k), _) => Some((k, "title")),
                (None, by_tag) => by_row()
                    .map(|k| (k, "row"))
                    .or(by_tag.map(|k| (k, "tag")))
                    .or_else(|| kind_from_row_name(&t.columns, row).map(|k| (k, "row")))
                    .or_else(|| (mechanical_equipment_title(&t.title) && tag_shaped(&cell)).then_some((MECHANICAL_EQUIPMENT, "title"))),
            }) else {
                continue;
            };
            for tag in row_tags(&cell) {
                // A bare number (`1`) is a row of its own table's kind: an air handling unit
                // schedule's `1` and an exhaust fan schedule's `1` are two units.
                let bare = tag.chars().all(|c| c.is_ascii_digit());
                if out.iter().any(|s| s.tag == tag && (!bare || s.kind == kind)) {
                    continue;
                }
                let col = |c: &str| row.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case(c)).map(|(_, v)| v);
                let size = row
                    .iter()
                    .filter(|(c, _)| {
                        let c = c.to_ascii_uppercase();
                        c.contains("SIZE") || c.contains("DIMENSION")
                    })
                    .find_map(|(c, v)| parse_size(c, v));
                let cfm = ["CFM", "MAX CFM", "SUPPLY CFM", "AIRFLOW (CFM)", "CFM (MAX)"]
                    .iter()
                    .find_map(|c| col(c))
                    .and_then(|v| v.replace(',', "").trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite() && *v > 0.0);
                out.push(Scheduled {
                    tag,
                    kind: kind.to_string(),
                    kind_from: from.to_string(),
                    sheet: t.sheet.clone(),
                    title: t.title.clone(),
                    properties: row.clone(),
                    size_ft: size.map(|s| s.0),
                    round: size.is_some_and(|s| s.1),
                    cfm,
                    tag_basis: String::new(),
                });
            }
        }
    }
    out
}

// ---- Rules -----------------------------------------------------------------------------------------

/// A kind's usual footprint (feet) and height when the schedule prints no size.
pub fn rule_size(kind: &str) -> [f64; 3] {
    rule_size_of(kind).unwrap_or([2.0, 2.0, 2.0])
}

/// [`rule_size`] for the kinds it knows; none for any other (electrical gear, a proxy).
pub fn rule_size_of(kind: &str) -> Option<[f64; 3]> {
    Some(match kind {
        "ahu" => [8.0, 5.0, 5.0],
        "rtu" => [10.0, 6.0, 4.5],
        "outdoor_air_unit" | "energy_recovery_unit" => [8.0, 6.0, 4.5],
        "heat_pump" | "split_system" => [3.0, 3.0, 3.0],
        "fan_coil_unit" => [4.0, 2.0, 1.5],
        "unit_heater" => [2.0, 1.5, 1.5],
        "ptac" => [3.5, 1.25, 1.33],
        "vav" => [2.5, 1.5, 1.25],
        "exhaust_fan" | "fan" => [2.0, 2.0, 2.5],
        "relief_hood" => [2.5, 3.0, 1.5],
        "pump" => [1.0, 0.5, 0.5],
        "water_heater" => [2.0, 2.0, 5.0],
        "condensing_unit" => [3.0, 3.0, 3.0],
        "gas_meter" => [1.5, 1.0, 3.0],
        "make_up_air_unit" => [8.0, 5.0, 4.0],
        "kitchen_hood" => [10.0, 4.0, 2.0],
        "duct_heater" => [1.5, 1.5, 1.0],
        // In-line devices (Q6983): a valve's body, a thermostatic mixing valve's, a backflow
        // preventer assembly's and a water meter's, set along their pipe.
        "water_valve" => [0.5, 0.33, 0.33],
        "mixing_valve" => [1.0, 0.5, 0.75],
        "backflow_preventer" => [2.0, 0.75, 1.0],
        "water_meter" => [1.25, 0.67, 0.67],
        "electric_heater" => [2.0, 0.5, 1.5],
        "air_curtain" => [4.0, 1.0, 1.0],
        "air_conditioning_unit" => [3.0, 3.0, 3.0],
        // A wall control's cover plate (a thermostat, a space sensor), Q6897.
        "thermostat" | "space_sensor" | "humidistat" | "co2_sensor" | "control" => [0.375, 0.125, 0.375],
        MECHANICAL_EQUIPMENT => [3.0, 3.0, 3.0],
        _ => return None,
    })
}

/// Whether a kind hangs in its run (centred on it) rather than standing on the floor: a terminal
/// box, an in-line pump or fan, an in-line device ([`in_line_kind`]: a valve, a meter).
pub fn hangs(s: &Scheduled) -> bool {
    let ty = s.properties.iter().find(|(k, _)| k.trim().eq_ignore_ascii_case("TYPE")).map(|(_, t)| t.to_ascii_uppercase()).unwrap_or_default();
    match s.kind.as_str() {
        "vav" => true,
        "pump" | "fan" => ty.contains("IN-LINE") || ty.contains("INLINE") || ty.contains("CIRCULATOR"),
        k => in_line_kind(k),
    }
}

/// Centre height above the floor for a hung item whose run's height isn't known, feet.
const HUNG_CENTRE_FT: f64 = 10.0;

// ---- Placing -------------------------------------------------------------------------------------

/// The sheets of a set as the reader gets them: each with its (aligned) map and drawing.
pub struct SheetIn<'a> {
    pub sheet: &'a Sheet,
    pub drawing: &'a Drawing,
}

/// Read the schedules on every sheet, place the scheduled equipment on the plans and join it to
/// the runs. `levels` gives each level's elevation (the cover sheet's level list).
pub fn read_equipment(sheets: &[SheetIn], levels: &[Level]) -> EquipmentRead {
    let mut tables = Vec::new();
    for s in sheets {
        if s.sheet.level.is_none() {
            tables.extend(read_tables(s.drawing, &s.sheet.number));
        }
    }
    let sched = scheduled(&tables);
    let mut notes = Vec::new();
    let schedule_sheets = sheets.iter().filter(|s| s.sheet.level.is_none()).count();
    if tables.is_empty() {
        notes.push(if schedule_sheets == 0 {
            "no schedule sheets: every sheet given is a plan of a level".to_string()
        } else {
            format!(
                "no schedule found on {schedule_sheets} schedule sheet(s): no table has a header row with a TAG or MARK column (cells drawn as boxes or grid lines)"
            )
        });
    } else if sched.is_empty() {
        notes.push(format!("{} table(s) read, none of them an equipment schedule (by title or tag prefix)", tables.len()));
    }

    // The runs per level (full plans only; enlarged plans repeat them).
    let mut graphs: BTreeMap<String, RunGraph> = BTreeMap::new();
    // The duct lines as drawn, for runs the duct reader missed.
    let mut drawn: BTreeMap<String, RunGraph> = BTreeMap::new();
    for s in sheets.iter().filter(|s| s.sheet.window_ft.is_none()) {
        let Some(lv) = &s.sheet.level else { continue };
        let g = run_graph(s.drawing, s.sheet);
        if s.sheet.discipline == "M" {
            let raw = drawn.entry(lv.clone()).or_default();
            raw.pieces.extend(drawn_ducts(s.drawing, s.sheet));
            raw.marks.extend(g.marks.iter().filter(|m| m.kind == "duct").cloned());
            raw.heights.extend(g.heights.iter().cloned());
        }
        let all = graphs.entry(lv.clone()).or_default();
        all.pieces.extend(g.pieces);
        all.marks.extend(g.marks);
        all.heights.extend(g.heights);
    }
    for g in graphs.values_mut().chain(drawn.values_mut()) {
        g.own();
    }
    // Tags on the plans: full plans first, then enlarged ones.
    // Not the architectural roof plans (Q307/Q337): their tags label the curbs, under them, not
    // where the equipment is.
    let arch_roof = |s: &SheetIn| s.sheet.discipline == "A" && s.sheet.title.to_ascii_uppercase().contains("ROOF");
    let mut plans: Vec<&SheetIn> = sheets.iter().filter(|s| s.sheet.level.is_some() && !arch_roof(s)).collect();
    plans.sort_by_key(|s| s.sheet.window_ft.is_some());
    let mut placed: Vec<Placed> = Vec::new();
    for s in &plans {
        let todo: Vec<&Scheduled> = sched.iter().filter(|x| !placed.iter().any(|p| p.tag == x.tag)).collect();
        if todo.is_empty() {
            break;
        }
        placed.extend(place_on_sheet(s, &todo, levels));
    }
    for p in &mut placed {
        let hung = sched.iter().find(|x| x.tag == p.tag).is_some_and(hangs);
        if let Some(g) = graphs.get(&p.level) {
            join_runs(p, g, hung);
        }
        let ducts = !matches!(p.kind.as_str(), "pump" | "water_heater" | "gas_meter" | "condensing_unit") && !in_line_kind(&p.kind);
        if ducts
            && !p.connections.iter().any(|c| c.kind == "duct")
            && let Some(g) = drawn.get(&p.level)
        {
            let pipes = std::mem::take(&mut p.connections);
            join_runs(p, g, hung);
            if !p.connections.is_empty() {
                p.flags.push("its ducts were traced from the drawn lines (the duct reader didn't find them)".into());
                p.confidence = (p.confidence - 0.1).max(0.05);
            }
            p.connections.extend(pipes);
        }
        if hung {
            set_hung_height(p, levels);
        }
    }
    let unplaced = sched
        .iter()
        .filter(|x| !placed.iter().any(|p| p.tag == x.tag))
        .map(|x| (x.tag.clone(), "its tag isn't on any plan of the set (a roof plan or a detail?)".to_string()))
        .collect();
    EquipmentRead { tables, scheduled: sched, placed, unplaced, notes, runs: graphs }
}

fn elevation(levels: &[Level], code: &str) -> f64 {
    levels.iter().find(|l| l.code == code).map_or(0.0, |l| l.elevation_ft)
}

/// An outline on the plan: a box or a circle (model units).
#[derive(Clone, Copy)]
enum Outline {
    Box(Vec2, Vec2),
    Circle(Vec2, f64),
}

impl Outline {
    fn dist(&self, p: Vec2) -> f64 {
        match self {
            Outline::Box(lo, hi) => box_dist(p, *lo, *hi),
            Outline::Circle(c, r) => (p.dist(*c) - r).max(0.0),
        }
    }
    fn corners(&self) -> [[f64; 2]; 2] {
        match self {
            Outline::Box(lo, hi) => [[lo.x, lo.y], [hi.x, hi.y]],
            Outline::Circle(c, r) => [[c.x - r, c.y - r], [c.x + r, c.y + r]],
        }
    }
}

fn place_on_sheet(s: &SheetIn, todo: &[&Scheduled], levels: &[Level]) -> Vec<Placed> {
    let d = s.drawing;
    let sh = s.sheet;
    let level = sh.level.clone().unwrap_or_default();
    let txt = texts(d);
    // Outlines on an equipment layer (`EQUIP`, `M-EQPM`, `P-EQPT`…) first; closed shapes on other
    // layers are only taken when they are the printed size (see below).
    let (mut outlines, mut others): (Vec<Outline>, Vec<(Outline, String)>) = (Vec::new(), Vec::new());
    for (lo, hi, l) in boxes(d) {
        if equipment_layer(&l) {
            outlines.push(Outline::Box(lo, hi));
        } else {
            others.push((Outline::Box(lo, hi), l));
        }
    }
    let mut leaders: Vec<(Vec2, Vec2)> = Vec::new();
    for e in d.model.iter().take(MAX_ITEMS) {
        let layer = e.common.layer.as_str();
        match &e.kind {
            EntityKind::Circle(c) if c.center.xy().is_finite() && c.radius.is_finite() && c.radius > 0.0 => {
                if equipment_layer(layer) {
                    outlines.push(Outline::Circle(c.center.xy(), c.radius));
                } else {
                    others.push((Outline::Circle(c.center.xy(), c.radius), layer.to_string()));
                }
            }
            EntityKind::Line(l) if annotation_layer(layer) => leaders.push((l.a.xy(), l.b.xy())),
            _ => {}
        }
    }
    let primary = outlines.len();
    outlines.extend(others.iter().map(|(o, _)| *o));
    // Candidates: (distance, tag index, outline index or none, anchor).
    let mut cands: Vec<(f64, usize, Option<usize>, Vec2)> = Vec::new();
    let mut found_tag = vec![None; todo.len()];
    for (ti, x) in todo.iter().enumerate() {
        for t in txt.iter().filter(|t| t.value.eq_ignore_ascii_case(&x.tag)) {
            // The tag's point and the far ends of leaders starting at it.
            let mut anchors = vec![t.at];
            for (a, b) in &leaders {
                if a.dist(t.at) < t.h * 1.5 {
                    anchors.push(*b);
                } else if b.dist(t.at) < t.h * 1.5 {
                    anchors.push(*a);
                }
            }
            if found_tag.get(ti).is_some_and(Option::is_none)
                && let Some(f) = found_tag.get_mut(ti)
            {
                *f = Some((*anchors.last().unwrap_or(&t.at), t.h, t.layer.clone()));
            }
            let reach = t.h * 6.0 + 24.0;
            for (oi, o) in outlines.iter().enumerate() {
                let dist = anchors.iter().map(|a| o.dist(*a)).fold(f64::INFINITY, f64::min);
                if dist <= reach {
                    cands.push((dist, ti, Some(oi), t.at));
                }
            }
        }
    }
    // Outlines on equipment layers before the others, each the nearest first.
    cands.sort_by(|a, b| a.2.is_some_and(|o| o >= primary).cmp(&b.2.is_some_and(|o| o >= primary)).then(a.0.total_cmp(&b.0)));
    let mut took_outline = vec![false; outlines.len()];
    let mut done = vec![false; todo.len()];
    let mut out = Vec::new();
    let el = elevation(levels, &level);
    let feet = |o: &Outline| {
        let [lo, hi] = o.corners();
        let (a, b) = (score::building_from_model(sh, lo), score::building_from_model(sh, hi));
        ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])])
    };
    for (dist, ti, oi, _) in &cands {
        let (Some(x), Some(oi)) = (todo.get(*ti), oi) else { continue };
        if done.get(*ti).copied().unwrap_or(true) || took_outline.get(*oi).copied().unwrap_or(true) {
            continue;
        }
        let Some(o) = outlines.get(*oi) else { continue };
        let (min, max) = feet(o);
        let other = oi.checked_sub(primary).and_then(|k| others.get(k));
        // A shape on another layer: only the printed size (either way round), or, with no size
        // printed, the shape the tag (or its leader) is in.
        let mut why = "";
        if other.is_some() {
            let (dx, dy) = (max[0] - min[0], max[1] - min[1]);
            let fits = |a: f64, b: f64| (a - b).abs() <= 0.1 * b.max(1.0);
            let ok = match x.size_ft {
                Some(s) if s[0] > 0.0 && s[1] > 0.0 => {
                    why = "it is the printed size";
                    x.round == matches!(o, Outline::Circle(..)) && ((fits(dx, s[0]) && fits(dy, s[1])) || (fits(dy, s[0]) && fits(dx, s[1])))
                }
                _ => {
                    why = "its tag is inside it";
                    *dist <= 0.0
                }
            };
            if !ok {
                continue;
            }
        }
        if let Some(t) = took_outline.get_mut(*oi) {
            *t = true;
        }
        if let Some(t) = done.get_mut(*ti) {
            *t = true;
        }
        let mut p = make(x, &level, &sh.number, min, max, "outline", matches!(o, Outline::Circle(..)), el);
        if let Some((_, layer)) = other {
            p.flags.push(format!("its outline is on layer {layer}, not an equipment layer: taken because {why}"));
            p.confidence = (p.confidence - 0.1).max(0.05);
        }
        out.push(p);
    }
    // Tags with no outline near: a box of the printed (or usual) size at the tag.
    for (ti, x) in todo.iter().enumerate() {
        if done.get(ti).copied().unwrap_or(true) {
            continue;
        }
        let Some(Some((at, _, _))) = found_tag.get(ti) else { continue };
        let c = score::building_from_model(sh, [at.x, at.y]);
        let (sz, from) = match x.size_ft {
            Some(s) if s[0] > 0.0 && s[1] > 0.0 => (s, "tag"),
            _ => (rule_size(&x.kind), "rule"),
        };
        let min = [c[0] - sz[0] / 2.0, c[1] - sz[1] / 2.0];
        let max = [c[0] + sz[0] / 2.0, c[1] + sz[1] / 2.0];
        let mut p = make(x, &level, &sh.number, min, max, from, x.round, el);
        p.flags.push("no outline on the plan: placed at its tag, which way it faces is a guess".into());
        out.push(p);
    }
    out
}

/// A placed item from its schedule row and footprint (building feet), standing on its level.
#[allow(clippy::too_many_arguments)]
fn make(x: &Scheduled, level: &str, sheet: &str, min: [f64; 2], max: [f64; 2], footprint_from: &str, round: bool, el: f64) -> Placed {
    let mut flags = Vec::new();
    let mut confidence: f64 = 0.9;
    let inlet = x
        .properties
        .iter()
        .find(|(k, _)| k.to_ascii_uppercase().contains("INLET"))
        .and_then(|(_, v)| v.trim().trim_end_matches('"').parse::<f64>().ok())
        .filter(|v| *v > 0.0 && *v < 60.0);
    let (h, height_from) = match (x.size_ft, inlet) {
        (Some(s), _) if s[2] > 0.0 => (s[2], "schedule"),
        (_, Some(i)) if x.kind == "vav" => {
            // A terminal box's casing is about 4" deeper than its inlet, 12" at the least.
            let h = (i + 4.0).max(12.0) / 12.0;
            flags.push(format!("height not printed: {:.2} ft from its {i}\" inlet", h));
            confidence -= 0.15;
            (h, "rule")
        }
        _ => {
            flags.push(format!("height not printed: {} ft is the usual for a {}", rule_size(&x.kind)[2], x.kind.replace('_', " ")));
            confidence -= 0.3;
            (rule_size(&x.kind)[2], "rule")
        }
    };
    match footprint_from {
        "outline" => {
            // The drawn outline against the printed size (either way round).
            if let Some(s) = x.size_ft.filter(|s| s[0] > 0.0) {
                let (dx, dy) = (max[0] - min[0], max[1] - min[1]);
                let fits = |a: f64, b: f64| (a - b).abs() <= 0.1 * b.max(1.0);
                let ok = (fits(dx, s[0]) && (s[1] <= 0.0 || fits(dy, s[1]))) || (fits(dy, s[0]) && (s[1] <= 0.0 || fits(dx, s[1])));
                if !ok {
                    flags.push(format!("the plan's outline ({:.1} x {:.1} ft) differs from the printed size", dx, dy));
                    confidence -= 0.2;
                }
            }
        }
        "tag" => confidence -= 0.3,
        _ => {
            flags.push(format!("no size printed: the usual size for a {}", x.kind.replace('_', " ")));
            confidence -= 0.5;
        }
    }
    if x.kind_from == "tag" {
        flags.push("kind from the tag's prefix (the schedule's title doesn't say)".into());
        confidence -= 0.1;
    }
    Placed {
        tag: x.tag.clone(),
        kind: x.kind.clone(),
        level: level.to_string(),
        sheet: sheet.to_string(),
        min_ft: [min[0], min[1], el],
        max_ft: [max[0], max[1], el + h],
        round,
        footprint_from: footprint_from.to_string(),
        height_from: height_from.to_string(),
        elevation_from: "floor".into(),
        confidence: confidence.clamp(0.05, 1.0),
        flags,
        connections: Vec::new(),
        title: x.title.clone(),
        properties: x.properties.clone(),
    }
}

/// Distance from a point to a plan rectangle (0 inside), feet.
fn rect_dist(p: [f64; 2], min: [f64; 3], max: [f64; 3]) -> f64 {
    box_dist(Vec2::new(p[0], p[1]), Vec2::new(min[0], min[1]), Vec2::new(max[0], max[1]))
}

/// A run's centreline above the floor, feet: its bottom plus half its depth.
fn centre_of(r: &FoundRun) -> Option<f64> {
    let depth = if r.shape == "rect" && r.size_in[1] > 0.0 { r.size_in[1] } else { r.size_in[0] };
    r.bottom_ft.filter(|b| b.is_finite()).map(|b| b + depth.max(0.0) / 24.0)
}

/// Most pieces one level's run graph holds, and pieces one trace visits.
const MAX_PIECES: usize = 50_000;
const MAX_TRACE: usize = 5_000;

/// One level's runs as a graph of straight pieces (building feet) for tracing from equipment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunGraph {
    pub pieces: Vec<Piece>,
    pub marks: Vec<Mark>,
    /// Per piece: the marks that belong to it and how far off they are.
    pub owned: Vec<Vec<(f64, usize)>>,
    /// Height notes: where, the kind of run, the run's centreline above the floor (feet).
    pub heights: Vec<([f64; 2], String, f64)>,
    /// Per piece: the height note nearest it (within reach), if any, and how far.
    pub height_of: Vec<Option<(f64, f64)>>,
}

/// Something on a plan that says what system a run is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub at: [f64; 2],
    pub system: String,
    /// The kind of run it marks: `duct` / `pipe`.
    pub kind: String,
    /// How far from a piece it may be and still belong to it, feet.
    pub reach: f64,
    /// Letters in a break of the line: they belong to the pieces they are in line with.
    pub in_line: bool,
    /// A tag's reading direction on the building plan, radians: the run it names is under it.
    pub rot: Option<f64>,
}

impl RunGraph {
    /// Give each mark to the pieces it belongs to: letters to the pieces either side of their
    /// break; a tag to the parallel run just under it (else the nearest); a device to the nearest.
    fn own(&mut self) {
        self.height_of = vec![None; self.pieces.len()];
        for (at, kind, centre) in &self.heights {
            let near = self
                .pieces
                .iter()
                .enumerate()
                .filter(|(_, pc)| pc.kind == *kind)
                .map(|(i, pc)| (i, to_segment(*at, pc.a, pc.b)))
                .filter(|(_, d)| *d <= 3.0)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((i, d)) = near
                && let Some(h) = self.height_of.get_mut(i)
                && h.is_none_or(|(o, _)| d < o)
            {
                *h = Some((d, *centre));
            }
        }
        self.owned = vec![Vec::new(); self.pieces.len()];
        for (mi, m) in self.marks.iter().enumerate() {
            let of_kind = || self.pieces.iter().enumerate().filter(|(_, pc)| pc.kind == m.kind);
            let mut offs: Vec<(usize, f64)> = if m.in_line {
                of_kind().filter_map(|(i, pc)| in_line(m.at, pc.a, pc.b, m.reach, 1.5).map(|o| (i, o))).collect()
            } else {
                of_kind().filter_map(|(i, pc)| Some(to_segment(m.at, pc.a, pc.b)).filter(|d| *d <= m.reach).map(|o| (i, o))).collect()
            };
            if let Some(r) = m.rot {
                let (u, n) = ([r.cos(), r.sin()], [-r.sin(), r.cos()]);
                let under: Vec<(usize, f64)> = offs
                    .iter()
                    .copied()
                    .filter(|(i, _)| {
                        self.pieces.get(*i).is_some_and(|pc| {
                            let len = dist2(pc.a, pc.b).max(1e-9);
                            let d = [(pc.b[0] - pc.a[0]) / len, (pc.b[1] - pc.a[1]) / len];
                            let parallel = (d[0] * u[1] - d[1] * u[0]).abs() < 0.1;
                            let above = (m.at[0] - pc.a[0]) * n[0] + (m.at[1] - pc.a[1]) * n[1] > 0.0;
                            parallel && above
                        })
                    })
                    .collect();
                if !under.is_empty() {
                    offs = under;
                }
            }
            let best = offs.iter().map(|(_, o)| *o).fold(f64::INFINITY, f64::min);
            for (i, o) in offs {
                if o <= best + 0.05
                    && let Some(v) = self.owned.get_mut(i)
                {
                    v.push((o, mi));
                }
            }
        }
    }
}

/// A straight piece of a run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    /// `duct` or `pipe`.
    pub kind: String,
    pub a: [f64; 2],
    pub b: [f64; 2],
    /// Half its width, feet (how far apart two pieces' ends may be and still join).
    pub half_ft: f64,
    /// The system its reader gave it (empty when unknown).
    pub system: String,
    pub centre_ft: Option<f64>,
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Distance from `p` to segment a–b, and how far along it (0–len) the nearest point is.
fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let t = if l2 > 1e-18 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    dist2(p, [a[0] + d[0] * t, a[1] + d[1] * t])
}

/// Whether `p` lies in line with a–b (off its line by under `across`) and within `past` of it
/// along the line.
fn in_line(p: [f64; 2], a: [f64; 2], b: [f64; 2], across: f64, past: f64) -> Option<f64> {
    let len = dist2(a, b);
    if len < 1e-9 {
        return None;
    }
    let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let v = [p[0] - a[0], p[1] - a[1]];
    let along = v[0] * u[0] + v[1] * u[1];
    let off = (v[0] * u[1] - v[1] * u[0]).abs();
    if off > across || along < -past || along > len + past {
        return None;
    }
    Some(if along < 0.0 {
        -along
    } else if along > len {
        along - len
    } else {
        0.0
    })
}

/// The runs of one plan sheet as pieces and system marks: ducts from the duct reader (marked by
/// the terminals at their ends: diffusers supply, return grilles return, exhaust grilles exhaust,
/// louvers outside air — by symbol or by their type tag), pipes straight from the drawing (marked
/// by the letters printed in their lines and in their size tags).
pub fn run_graph(d: &Drawing, sh: &Sheet) -> RunGraph {
    let mut g = RunGraph::default();
    let bf = |p: Vec2| score::building_from_model(sh, [p.x, p.y]);
    let txt = texts(d);
    match sh.discipline.as_str() {
        "M" => {
            let net = duct_reader::read_ducts(d, sh);
            for r in net.to_found_runs(sh).into_iter().take(MAX_PIECES) {
                let half = r.size_in[0].max(0.0) / 24.0;
                g.pieces.push(Piece {
                    kind: "duct".into(),
                    a: r.from_ft,
                    b: r.to_ft,
                    half_ft: half,
                    system: r.system.clone(),
                    centre_ft: centre_of(&r),
                });
            }
            for (at, code) in air_devices(d) {
                g.marks.push(Mark { at: bf(at), system: code.to_string(), kind: "duct".into(), reach: 2.0, in_line: false, rot: None });
            }
            for t in &txt {
                let prefix: String = t.value.to_ascii_uppercase().chars().take_while(|c| c.is_ascii_alphabetic()).collect();
                let has_num = t.value.chars().any(|c| c.is_ascii_digit());
                let Some(code) = crate::wordrules::pair_value("equipment.air_device_system", prefix.as_str()) else { continue };
                if has_num && t.value.len() <= 6 && t.value.contains('-') {
                    g.marks.push(Mark { at: bf(t.at), system: code.to_string(), kind: "duct".into(), reach: 2.5, in_line: false, rot: None });
                }
            }
        }
        "P" | "FP" => {
            for e in d.model.iter().take(MAX_ITEMS) {
                let layer = e.common.layer.as_str();
                if !["PIPE", "HEAVY", "DASHED"].iter().any(|l| layer.eq_ignore_ascii_case(l)) {
                    continue;
                }
                let mut add = |a: Vec2, b: Vec2| {
                    if g.pieces.len() < MAX_PIECES && a.is_finite() && b.is_finite() && a.dist(b) > 1e-9 {
                        g.pieces.push(Piece { kind: "pipe".into(), a: bf(a), b: bf(b), half_ft: 0.1, system: String::new(), centre_ft: None });
                    }
                };
                match &e.kind {
                    EntityKind::Line(l) => add(l.a.xy(), l.b.xy()),
                    EntityKind::LwPolyline(p) => {
                        for w in p.vertices.windows(2) {
                            if let [x, y] = w {
                                add(x.p, y.p);
                            }
                        }
                    }
                    _ => {}
                }
            }
            for t in &txt {
                let up = t.value.to_ascii_uppercase();
                let h = t.h / 12.0;
                if let Some((_, code)) = crate::wordrules::pairs("pipes.system_letters").iter().find(|(a, _)| a.eq_ignore_ascii_case(up.trim())) {
                    // Letters in a break of the line.
                    g.marks.push(Mark { at: bf(t.at), system: code.to_string(), kind: "pipe".into(), reach: h * 0.75, in_line: true, rot: None });
                } else if up.contains('"')
                    && let Some(code) = up.split_whitespace().nth(1).and_then(|w| {
                        crate::wordrules::pairs("pipes.system_letters").iter().find(|(a, _)| a.eq_ignore_ascii_case(w)).map(|(_, c)| *c)
                    })
                {
                    // A size tag beside the run (`1" CW`).
                    let rot = t.rot - sh.model_from_building.rotation_deg.to_radians();
                    g.marks.push(Mark {
                        at: bf(t.at),
                        system: code.to_string(),
                        kind: "pipe".into(),
                        reach: h * 3.0,
                        in_line: false,
                        rot: Some(rot),
                    });
                }
            }
        }
        _ => {}
    }
    // Height notes, with the size printed with them (a run's centre is half its depth above its
    // bottom, half below its top).
    let kind = if sh.discipline == "M" { "duct" } else { "pipe" };
    for t in &txt {
        let Some((which, ft)) = parse_height_note(&t.value) else { continue };
        let depth_in = txt
            .iter()
            .filter(|o| o.at.dist(t.at) < t.h * 3.0 && o.at.dist(t.at) > 1e-9)
            .min_by(|a, b| a.at.dist(t.at).total_cmp(&b.at.dist(t.at)))
            .and_then(|o| size_depth_in(&o.value));
        let half = depth_in.unwrap_or(0.0) / 24.0;
        let centre = match which {
            'B' => ft + half,
            'T' => ft - half,
            _ => ft,
        };
        g.heights.push((bf(t.at), kind.to_string(), centre));
    }
    g
}

/// A height note: `BOD @ 10'-6"`, `B.O.D. 10'-6" AFF`, `BOT EL 9'-0"`, `TOD @ 11'-8"`,
/// `CL @ 11'-0"`, `BOP @ 9'-6"`, `B.O.P. 9'-6" AFF` → (`B`ottom / `T`op / `C`entre, feet).
pub fn parse_height_note(s: &str) -> Option<(char, f64)> {
    let up = s.to_ascii_uppercase().replace('.', "");
    let words: Vec<&str> = up.split_whitespace().collect();
    let which = match words.first().copied()? {
        "BOD" | "BOT" | "BOP" | "BOTTOM" => 'B',
        "TOD" | "TOP" => 'T',
        "CL" | "C/L" => 'C',
        _ => return None,
    };
    // The first word with a foot mark, with an inch fraction after it (`8'-7 1/2"`).
    let at = words.iter().position(|w| w.contains('\''))?;
    let mut v = words.get(at).map(|w| w.to_string()).unwrap_or_default();
    if let Some(next) = words.get(at + 1).filter(|w| w.contains('/') && w.ends_with('"')) {
        v.push(' ');
        v.push_str(next);
    }
    parse_length_ft(&v, false).map(|ft| (which, ft))
}

/// The depth a size tag gives, inches: `24x14` → 14, `24"x14"`, `24/14`, `12"Ø` → 12, `3/4" HWR`
/// → 0.75.
pub fn size_depth_in(s: &str) -> Option<f64> {
    let up = s.trim().to_ascii_uppercase();
    let first = up.split_whitespace().next()?;
    // `24x14`, `24"x14"`; `24/14` when there is no inch mark (`3/4"` is a pipe size).
    let seps: &[char] = if first.contains('X') {
        &['X']
    } else if first.contains('"') {
        &[]
    } else {
        &['/']
    };
    for sep in seps {
        if let Some((a, b)) = first.split_once(*sep) {
            let (a, b) = (a.trim_end_matches('"'), b.trim_end_matches('"'));
            if let (Ok(_), Ok(d)) = (a.parse::<f64>(), b.parse::<f64>()) {
                return Some(d).filter(|d| *d > 0.0 && *d < 200.0);
            }
        }
    }
    if first.ends_with('"') || first.ends_with("\"Ø") || first.ends_with('Ø') {
        let num = first.trim_end_matches('Ø').trim_end_matches('"');
        return parse_length_ft(&format!("{num}\""), true).map(|f| f * 12.0).filter(|d| *d < 200.0);
    }
    None
}

/// The duct lines of a mechanical plan as pieces: the sides (`DUCT`) and centrelines (`CENTRE`).
fn drawn_ducts(d: &Drawing, sh: &Sheet) -> Vec<Piece> {
    let mut out = Vec::new();
    for e in d.model.iter().take(MAX_ITEMS) {
        let layer = e.common.layer.as_str();
        if !(layer.eq_ignore_ascii_case("DUCT") || layer.eq_ignore_ascii_case("CENTRE")) {
            continue;
        }
        if let EntityKind::Line(l) = &e.kind
            && out.len() < MAX_PIECES
            && l.a.xy().is_finite()
            && l.b.xy().is_finite()
        {
            let (a, b) = (score::building_from_model(sh, [l.a.x, l.a.y]), score::building_from_model(sh, [l.b.x, l.b.y]));
            if dist2(a, b) > 1e-6 {
                out.push(Piece { kind: "duct".into(), a, b, half_ft: 0.4, system: String::new(), centre_ft: None });
            }
        }
    }
    out
}

/// The air devices on a mechanical plan by their symbols (on `DEVICE`): a box with an X and a
/// box inside supplies (`SA`), a box of bars across returns (`RA`), a box with one diagonal and
/// two half ones exhausts (`EA`), a thin box of slanted bars is a louver (`OA`).
fn air_devices(d: &Drawing) -> Vec<(Vec2, &'static str)> {
    let rects: Vec<(Vec2, Vec2)> = boxes(d).into_iter().filter(|(_, _, l)| l.eq_ignore_ascii_case("DEVICE")).map(|(lo, hi, _)| (lo, hi)).collect();
    let lines: Vec<(Vec2, Vec2)> = d
        .model
        .iter()
        .take(MAX_ITEMS)
        .filter(|e| e.common.layer.eq_ignore_ascii_case("DEVICE"))
        .filter_map(|e| if let EntityKind::Line(l) = &e.kind { Some((l.a.xy(), l.b.xy())) } else { None })
        .collect();
    let mut out = Vec::new();
    for (lo, hi) in &rects {
        let (w, h) = (hi.x - lo.x, hi.y - lo.y);
        // Inner boxes (a diffuser's face) are read with their outer box.
        if rects.iter().any(|(a, b)| a.x < lo.x - 1e-6 && a.y < lo.y - 1e-6 && b.x > hi.x + 1e-6 && b.y > hi.y + 1e-6) {
            continue;
        }
        let pad = Vec2::new(0.05 * w.max(h), 0.05 * w.max(h));
        let inner: Vec<&(Vec2, Vec2)> = lines.iter().filter(|(a, b)| inside(*a, *lo - pad, *hi + pad) && inside(*b, *lo - pad, *hi + pad)).collect();
        let square = |a: &Vec2, b: &Vec2| (a.x - b.x).abs() < 1e-6 || (a.y - b.y).abs() < 1e-6;
        let bars = inner.iter().filter(|(a, b)| square(a, b)).count();
        let diag = inner.len() - bars;
        let has_face = rects.iter().any(|(a, b)| a.x > lo.x + 1e-6 && a.y > lo.y + 1e-6 && b.x < hi.x - 1e-6 && b.y < hi.y - 1e-6);
        let thin = w.min(h) < 0.4 * w.max(h);
        let code = if thin && diag >= 2 {
            "OA"
        } else if has_face && diag >= 2 {
            "SA"
        } else if bars >= 3 {
            "RA"
        } else if diag >= 1 {
            "EA"
        } else {
            continue;
        };
        out.push(((*lo + *hi) * 0.5, code));
    }
    out
}

/// Join the runs that end at (or drop into) the item: each piece of the graph with an end on or
/// near its outline starts a trace along the run (through joined ends, and across the breaks the
/// system letters sit in) to the nearest system mark; a run whose pieces only pass by isn't
/// joined. Hung items don't take pipes that merely end inside their outline from above.
fn join_runs(p: &mut Placed, g: &RunGraph, hung: bool) {
    let (min, max) = (p.min_ft, p.max_ft);
    // What a kind takes: air handlers ducts and their gas or water, terminal boxes and fans
    // ducts only, the rest pipes only.
    let takes = |kind: &str| match p.kind.as_str() {
        "ahu" | "rtu" => true,
        "vav" | "exhaust_fan" | "fan" => kind == "duct",
        _ => kind == "pipe",
    };
    let mut conns: Vec<Connection> = Vec::new();
    let mut taken = vec![false; g.pieces.len()];
    for (i, pc) in g.pieces.iter().enumerate() {
        if taken.get(i).copied().unwrap_or(true) || !takes(&pc.kind) {
            continue;
        }
        let tol = if pc.kind == "duct" { 1.0 + pc.half_ft } else { 0.6 };
        let end = [pc.a, pc.b].into_iter().find(|e| rect_dist(*e, min, max) <= tol);
        let Some(at) = end else { continue };
        // A pipe passing over a hung box isn't in it; one ending in it is.
        if hung && pc.kind == "pipe" && rect_dist(at, min, max) > 0.0 && rect_dist(at, min, max) > 0.3 {
            continue;
        }
        let (members, system, noted) = trace(g, i, min, max);
        for m in &members {
            if let Some(t) = taken.get_mut(*m) {
                *t = true;
            }
        }
        let centre = noted.or_else(|| members.iter().filter_map(|m| g.pieces.get(*m)).find_map(|q| q.centre_ft));
        if !conns.iter().any(|c| c.system == system && c.kind == pc.kind && dist2(c.at_ft, at) < 1.0) {
            conns.push(Connection { kind: pc.kind.clone(), system, at_ft: at, via: "end".into(), centre_ft: centre });
        }
    }
    p.connections = conns;
}

/// The pieces reachable from piece `start` without going back into the outline, and the system
/// of the nearest mark among them (else the most common system the run reader gave them).
fn trace(g: &RunGraph, start: usize, min: [f64; 3], max: [f64; 3]) -> (Vec<usize>, String, Option<f64>) {
    let mut seen = vec![false; g.pieces.len()];
    let mut queue = std::collections::VecDeque::new();
    let mut out = Vec::new();
    if let Some(s) = seen.get_mut(start) {
        *s = true;
    }
    queue.push_back(start);
    while let Some(i) = queue.pop_front() {
        if out.len() >= MAX_TRACE {
            break;
        }
        out.push(i);
        let Some(pc) = g.pieces.get(i) else { continue };
        // Pieces joining this one at an end outside the outline (or across a lettered break).
        for (j, q) in g.pieces.iter().enumerate() {
            if seen.get(j).copied().unwrap_or(true) || q.kind != pc.kind {
                continue;
            }
            let join = (pc.half_ft.max(q.half_ft) * 1.5).max(0.05);
            let outside = |e: &[f64; 2]| rect_dist(*e, min, max) > 1e-6;
            let touches = [pc.a, pc.b]
                .iter()
                .filter(|e| outside(e))
                .any(|e| [q.a, q.b].iter().any(|f| dist2(*e, *f) <= join || (pc.kind == "duct" && to_segment(*e, q.a, q.b) <= join * 0.5)));
            // A pipe broken for its letters (or a crossing): the next piece on the same line, a
            // short gap on, the gap clear of the outline.
            let across_break = pc.kind == "pipe"
                && in_line(q.a, pc.a, pc.b, 0.05, 4.0).is_some()
                && in_line(q.b, pc.a, pc.b, 0.05, 4.0 + dist2(q.a, q.b)).is_some()
                && [pc.a, pc.b].iter().filter(|e| outside(e)).any(|e| {
                    [q.a, q.b].iter().filter(|f| outside(f)).any(|f| {
                        let mid = [(e[0] + f[0]) / 2.0, (e[1] + f[1]) / 2.0];
                        dist2(*e, *f) < 4.0 && outside(&mid)
                    })
                });
            if touches || across_break {
                if let Some(s) = seen.get_mut(j) {
                    *s = true;
                }
                queue.push_back(j);
            }
        }
    }
    // Letters in the line before tags beside it, the nearest along the run first (the trace is
    // breadth first), then the closest.
    let mut system = String::new();
    for want_line in [true, false] {
        let best = out
            .iter()
            .enumerate()
            .flat_map(|(k, i)| g.owned.get(*i).into_iter().flatten().map(move |(o, mi)| (k, *o, *mi)))
            .filter_map(|(k, o, mi)| g.marks.get(mi).filter(|m| m.in_line == want_line).map(|m| (k, o, m.system.as_str())))
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        if let Some((_, _, c)) = best {
            system = c.to_string();
            break;
        }
    }
    if system.is_empty() {
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for q in out.iter().filter_map(|i| g.pieces.get(*i)).filter(|q| !q.system.is_empty()) {
            *count.entry(q.system.as_str()).or_default() += 1;
        }
        if let Some((s, _)) = count.into_iter().max_by_key(|(_, n)| *n) {
            system = s.to_string();
        }
    }
    // The nearest height note along the run.
    let centre = out.iter().find_map(|i| g.height_of.get(*i).copied().flatten()).map(|(_, c)| c);
    (out, system, centre)
}

/// Hung items: centred on their run's height when it is known.
fn set_hung_height(p: &mut Placed, levels: &[Level]) {
    let el = elevation(levels, &p.level);
    let h = p.max_ft[2] - p.min_ft[2];
    p.elevation_from = "rule".into();
    let mut centre = el + HUNG_CENTRE_FT;
    // The runs it is in (ending at it): the mean of their centrelines.
    let known: Vec<f64> = p.connections.iter().filter(|c| c.via == "end").filter_map(|c| c.centre_ft).collect();
    if !known.is_empty() {
        centre = el + known.iter().sum::<f64>() / known.len() as f64;
        p.elevation_from = "run".into();
    }
    p.min_ft[2] = centre - h / 2.0;
    p.max_ft[2] = centre + h / 2.0;
    if p.elevation_from == "rule" {
        p.flags.push(format!("hung in its run, whose height isn't known: centred {HUNG_CENTRE_FT} ft above the floor"));
        p.confidence = (p.confidence - 0.2).max(0.05);
    }
}

/// Read a generated fixture set (its DXF sheets, aligned by the truth's sheet maps; the levels
/// from the truth, as the cover sheet lists them).
pub fn read_fixture_set(set: &crate::FixtureSet) -> EquipmentRead {
    let t = &set.truth;
    let drawings: Vec<(&Sheet, Drawing)> =
        t.sheets.iter().filter_map(|sh| set.file(&sh.dxf).and_then(|b| cadaddy_io::read_dxf(b).ok()).map(|d| (sh, d))).collect();
    let ins: Vec<SheetIn> = drawings.iter().map(|(sheet, drawing)| SheetIn { sheet, drawing }).collect();
    read_equipment(&ins, &t.building.levels)
}

// ---- Scoring -----------------------------------------------------------------------------------

/// How well a read matches the truth.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct EquipScore {
    /// Distinct tags in the truth's equipment, and how many the schedules gave.
    pub truth_tags: usize,
    pub scheduled_found: usize,
    /// Scheduled items the reader gave a kind the truth doesn't have.
    pub kind_wrong: Vec<String>,
    /// Of the truth's schedule cells, the share read exactly.
    pub cell_accuracy: f64,
    /// Items on a level with plans (the truth's), and how many were placed.
    pub expected_placed: usize,
    pub placed: usize,
    /// Placed tags the truth doesn't have (or not on that level).
    pub placed_wrong: Vec<String>,
    /// Plan centre error, feet: mean and worst.
    pub centre_err_mean_ft: f64,
    pub centre_err_max_ft: f64,
    /// Plan footprint overlap (intersection over union), mean.
    pub footprint_iou_mean: f64,
    /// Bottom and top elevation error, feet, mean and worst (over both).
    pub z_err_mean_ft: f64,
    pub z_err_max_ft: f64,
    /// Systems joined: share of the truth's connected systems found, and of those found that
    /// are right (over placed items).
    pub system_recall: f64,
    pub system_precision: f64,
    /// Per item: tag → (centre error, IoU, z error, truth systems, found systems).
    pub items: BTreeMap<String, (f64, f64, f64, Vec<String>, Vec<String>)>,
}

/// Score a read against the truth. Expected placements: equipment on a level that has a
/// mechanical, plumbing or fire protection plan in the set; joined systems: the systems of the truth's nodes at the item that a plan
/// shows (horizontal runs, not below the floor).
pub fn score(read: &EquipmentRead, t: &Truth) -> EquipScore {
    let mut sc = EquipScore::default();
    let mut tags: BTreeMap<&str, &crate::truth::Equipment> = BTreeMap::new();
    for e in &t.equipment {
        tags.entry(e.tag.as_str()).or_insert(e);
    }
    sc.truth_tags = tags.len();
    let (mut cells, mut cells_ok) = (0usize, 0usize);
    for (tag, e) in &tags {
        let Some(s) = read.scheduled.iter().find(|s| s.tag.eq_ignore_ascii_case(tag)) else {
            cells += e.schedule.len();
            continue;
        };
        sc.scheduled_found += 1;
        if s.kind != e.kind {
            sc.kind_wrong.push(format!("{tag}: {} (truth {})", s.kind, e.kind));
        }
        for (k, v) in &e.schedule {
            cells += 1;
            if s.properties.get(k).is_some_and(|x| x.trim() == v.trim()) {
                cells_ok += 1;
            }
        }
    }
    sc.cell_accuracy = if cells == 0 { 1.0 } else { cells_ok as f64 / cells as f64 };

    let plan_levels: BTreeSet<&str> =
        t.sheets.iter().filter(|s| ["M", "P", "FP"].contains(&s.discipline.as_str())).filter_map(|s| s.level.as_deref()).collect();
    let expected: Vec<&crate::truth::Equipment> = t.equipment.iter().filter(|e| plan_levels.contains(e.level.as_str())).collect();
    sc.expected_placed = expected.len();
    let (mut ce, mut iou, mut ze) = (Vec::new(), Vec::new(), Vec::new());
    let (mut sys_truth, mut sys_found, mut sys_ok) = (0usize, 0usize, 0usize);
    for p in &read.placed {
        let Some(e) = expected.iter().find(|e| e.tag.eq_ignore_ascii_case(&p.tag) && e.level == p.level) else {
            sc.placed_wrong.push(p.tag.clone());
            continue;
        };
        sc.placed += 1;
        let c = |lo: [f64; 3], hi: [f64; 3]| [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
        let (a, b) = (c(p.min_ft, p.max_ft), c(e.min_ft, e.max_ft));
        let err = (a[0] - b[0]).hypot(a[1] - b[1]);
        let ix = (p.max_ft[0].min(e.max_ft[0]) - p.min_ft[0].max(e.min_ft[0])).max(0.0);
        let iy = (p.max_ft[1].min(e.max_ft[1]) - p.min_ft[1].max(e.min_ft[1])).max(0.0);
        let area = |lo: [f64; 3], hi: [f64; 3]| (hi[0] - lo[0]) * (hi[1] - lo[1]);
        let union = area(p.min_ft, p.max_ft) + area(e.min_ft, e.max_ft) - ix * iy;
        let o = if union > 1e-9 { ix * iy / union } else { 0.0 };
        let z = (p.min_ft[2] - e.min_ft[2]).abs().max((p.max_ft[2] - e.max_ft[2]).abs());
        ce.push(err);
        iou.push(o);
        ze.push(z);
        // The truth's systems at the item that a plan shows.
        let shown: BTreeSet<String> = e
            .nodes
            .iter()
            .filter_map(|n| t.node(n))
            .filter(|n| n.segments.iter().filter_map(|s| t.segment(s)).any(|s| !s.below_floor && (!s.vertical || reaches_plan_run(t, s))))
            .map(|n| n.system.clone())
            .collect();
        let found: BTreeSet<String> = p.systems().into_iter().collect();
        sys_truth += shown.len();
        sys_found += found.len();
        sys_ok += shown.intersection(&found).count();
        sc.items.insert(p.tag.clone(), (err, o, z, shown.into_iter().collect(), found.into_iter().collect()));
    }
    let mean = |v: &[f64]| if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 };
    sc.centre_err_mean_ft = mean(&ce);
    sc.centre_err_max_ft = ce.iter().copied().fold(0.0, f64::max);
    sc.footprint_iou_mean = mean(&iou);
    sc.z_err_mean_ft = mean(&ze);
    sc.z_err_max_ft = ze.iter().copied().fold(0.0, f64::max);
    sc.system_recall = if sys_truth == 0 { 1.0 } else { sys_ok as f64 / sys_truth as f64 };
    sc.system_precision = if sys_found == 0 { 1.0 } else { sys_ok as f64 / sys_found as f64 };
    sc
}

/// A vertical segment (a drop into a unit) whose other end meets a horizontal run a plan shows.
fn reaches_plan_run(t: &Truth, s: &crate::truth::Segment) -> bool {
    [&s.from, &s.to]
        .iter()
        .filter_map(|n| t.node(n))
        .any(|n| n.segments.iter().filter(|id| **id != s.id).filter_map(|id| t.segment(id)).any(|o| !o.vertical && !o.below_floor))
}

#[cfg(test)]
mod system_code_tests {
    use super::*;

    #[test]
    fn a_system_code_is_named_by_one_systems_words_only() {
        assert_eq!(system_code_named("DHW"), Some("HW"));
        assert_eq!(system_code_named("Toilet exhaust"), Some("EA"));
        assert_eq!(system_code_named("DHW RECIRC"), Some("HWR"));
        // Hot water and supply air both: the words alone don't tell.
        assert_eq!(system_code_named("HOT WATER SUPPLY"), None);
        assert_eq!(system_code_named("KITCHEN"), None);
        assert_eq!(system_code_trade("HW"), Some("pipe"));
        assert_eq!(system_code_trade("EA"), Some("duct"));
        assert_eq!(system_code_of_name("P-DOMW-HW", "pipe"), Some("HW"));
        assert_eq!(system_code_of_name("M-DUCT-SUPP", "duct"), Some("SA"));
        assert_eq!(system_code_of_name("M-DUCT", "duct"), None);
        assert_eq!(system_code_of_name("SAN", "pipe"), Some("SAN"));
    }
}
