//! Fire alarm shop drawings (Q6495): the approved shop drawings in the submittals, not the design
//! symbols, say where each notification appliance goes and what it is.
//!
//! A fire alarm contractor's shop drawings label every notification appliance with its address
//! (`P2.N3.07`: power supply or panel, notification circuit, device) and its candela (`15cd`),
//! and list the system's devices in a device legend (symbol, quantity, description, model,
//! mounting). This reads them:
//! - the device legend's rows, each with its drawn symbol and whether its symbol cell marks it
//!   weatherproof;
//! - each plan view (its title names its floor: `2nd Fl. FA Plan`), its appliances
//!   (each address with its candela beside it, at its symbol: the legend row whose drawn sample
//!   has its shape, else the most common row of its kind, said so) and its room numbers;
//! - the addresses any other page lists (the riser diagram).
//!
//! In a job ([`apply`]) each plan is laid onto its level by its room numbers (the rooms the
//! architecture's plans traced, numbered alike), and the appliances supersede the design
//! plans' notification devices on that level: a design device with a shop appliance near it
//! takes the appliance's place, kind, mounting, candela, circuit and address (its design place
//! and kind kept beside, with why); an appliance with none is added from the shop drawing; a
//! design device with none is left out as a review item. The legend's quantities are checked
//! against what was placed. Nothing here names a job: the words are rule data
//! (`wordrules.json` `fire_alarm.*`, `devices.legend_kind`).

use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;
use std::collections::{BTreeMap, BTreeSet};

use cadaddy_doc::{Drawing, EntityKind};
use cadaddy_geom::Vec2;
use cadaddy_mepfix::sheet_facts::{self, TextItem};
use serde_json::{Value, json};

use super::guided::{Shape, shape_of};
use super::readers::{FireAlarmFacts, ReadDevice};
use super::*;
use crate::{Result, Session};

const CMD: &str = "bim.fa_shop";
/// Files and pages read, at most.
const MAX_FILES: usize = 64;
const MAX_PAGES: u32 = 80;
/// The first pages that must name a fire alarm document (its cover, its title sheet).
const FIRST_PAGES: u32 = 3;
/// Appliances, legend rows, rooms per plan, texts looked at per page, at most.
const MAX_APPLIANCES: usize = 5_000;
const MAX_ROWS: usize = 200;
const MAX_ROOMS: usize = 2_000;
const MAX_TEXTS: usize = 50_000;
/// How far (label heights) a candela may sit from its address to be its.
const CANDELA_REACH_H: f64 = 3.0;
/// How far (label heights) an appliance's symbol may be from its label.
const SYMBOL_REACH_H: f64 = 6.0;
/// How far (label heights) a weatherproof mark may be from an appliance's label or symbol.
const WP_REACH_H: f64 = 4.0;
/// A legend symbol is at most this many label heights across.
const SYMBOL_MAX_H: f64 = 5.0;
/// How far apart (feet) a shop appliance and a design device may be and still be one device.
pub(crate) const PAIR_FT: f64 = 12.0;
/// The same for an initiating device (a detector is one to a room or a few feet of corridor).
const INIT_PAIR_FT: f64 = 6.0;
/// A room number's pair dropped from the plan's fit when farther than this (feet) off it.
const FIT_TOL_FT: f64 = 8.0;
/// Pairs the fit needs, and the most it may be off on average (feet).
const FIT_LEAST: usize = 3;
const FIT_RMS_FT: f64 = 5.0;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new(CMD, "Fire Alarm Shop Drawings", run).params(
        "{paths: [path] (submittal PDFs, or folders of them)} → {docs: [{file, legend: [{qty, description, model, mounting, kind, mount, weatherproof}], plans: [{page, title, level, appliances: [{address, circuit, candela, at, weatherproof, row, row_basis}], rooms}], listed}], unread: [{file, error}]}: reads the fire alarm shop drawings among them (each notification appliance's address, candela and symbol on each floor's plan, and the device legend); a guided job lays them onto the model, superseding the design plans' notification devices",
    )]
}

/// A row of a shop drawing's device legend.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LegendRow {
    pub qty: Option<u32>,
    pub description: String,
    pub model: String,
    pub mounting: String,
    /// Its symbol cell marks it weatherproof (or its words say outdoor).
    pub weatherproof: bool,
    /// The letters its symbol cell prints (`DM`, `PS1`; Q6691): a plan's symbol printing them
    /// is this row's device.
    pub letters: String,
}

impl LegendRow {
    fn words(&self) -> String {
        format!("{} {}", self.description, self.mounting).to_ascii_uppercase()
    }
    /// The notification appliance it is (`STROBE`, `HORN/STROBE`), none for another device.
    pub fn appliance(&self) -> Option<&'static str> {
        let u = self.description.to_ascii_uppercase();
        cadaddy_mepfix::wordrules::first_rule("fire_alarm.notification_tags", |w| u.contains(w)).map(|r| r.value)
    }
    /// How it is mounted: `ceiling` or `wall`, when its row says.
    pub fn mount(&self) -> Option<&'static str> {
        let u = self.words();
        cadaddy_mepfix::wordrules::first_rule("fire_alarm.mount_words", |w| u.contains(w)).map(|r| r.value)
    }
    fn outdoor(&self) -> bool {
        let u = self.description.to_ascii_uppercase();
        self.weatherproof || cadaddy_mepfix::wordrules::words("fire_alarm.outdoor_words").iter().any(|w| u.contains(w))
    }
    /// The device it is (`fire_alarm.shop_kinds`, else `devices.legend_kind`) and its IFC class:
    /// every row of a fire alarm legend is a device kind (Q6691).
    pub fn kind(&self) -> Option<(&'static str, &'static str)> {
        shop_kind(&self.description).or_else(|| super::guided::legend_kind(&self.description))
    }
    /// Its mounting height when its row prints one (`48" AFF`), inches.
    pub fn aff_in(&self) -> Option<f64> {
        super::propfill::mount_height_in(&self.mounting).or_else(|| super::propfill::mount_height_in(&self.description))
    }
    /// The mark a device of this row is built with: its symbol's letters, else the appliance it
    /// is, else its kind.
    fn mark(&self) -> String {
        if !self.letters.is_empty() {
            return self.letters.clone();
        }
        if let Some(a) = self.appliance() {
            return a.to_string();
        }
        self.kind().map_or_else(|| ADDRESSABLE.to_string(), |k| k.0.replace('_', " ").to_ascii_uppercase())
    }
}

/// The mark of a device whose symbol matched no legend row.
const ADDRESSABLE: &str = "ADDRESSABLE DEVICE";

/// The fire alarm device some words name (`fire_alarm.shop_kinds`): its kind and IFC class.
pub(crate) fn shop_kind(words: &str) -> Option<(&'static str, &'static str)> {
    let u = words.to_ascii_uppercase();
    cadaddy_mepfix::wordrules::first_rule("fire_alarm.shop_kinds", |w| u.contains(w)).map(|r| (r.value, r.also))
}

/// A notification appliance on a shop drawing's plan.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Appliance {
    /// `P2.N3.07`, and its circuit `P2.N3`.
    pub address: String,
    pub circuit: String,
    pub candela: Option<u32>,
    /// Where its symbol is (page units).
    pub at: Vec2,
    pub weatherproof: bool,
    /// Its legend row (index), and how it was told.
    pub row: Option<usize>,
    pub row_basis: String,
}

/// One plan view of a shop drawing.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ShopPlan {
    pub page: u32,
    pub title: String,
    /// The level its title names (`1`, `2`), as the classify stage names levels.
    pub level: String,
    pub appliances: Vec<Appliance>,
    /// The room numbers printed on it and where.
    pub rooms: Vec<(String, Vec2)>,
    /// Its other devices (Q6691): those its loop addresses label (`L7.42`, a dual module's
    /// `L1.04.1/.2`: a detector, a pull station, a module) and those printing a legend row's
    /// letters with no address (a power supply, an end-of-line resistor), each at its symbol.
    pub devices: Vec<ShopDevice>,
    /// Loop addresses printed with no symbol by them.
    pub unplaced: Vec<String>,
}

/// A device (not a notification appliance) on a shop drawing's plan (Q6691).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ShopDevice {
    /// Its loop address as printed (`L1.04.1/.2`), empty for one with none, and its loop (`L1`).
    pub address: String,
    pub circuit: String,
    /// Where its symbol's middle is (page units).
    pub at: Vec2,
    /// Its legend row (index), and how it was told.
    pub row: Option<usize>,
    pub row_basis: String,
    /// The letters its symbol prints.
    pub letters: String,
}

/// A fire alarm shop drawing submittal as read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FaShop {
    /// The file's name.
    pub doc: String,
    pub legend: Vec<LegendRow>,
    pub legend_page: Option<u32>,
    pub plans: Vec<ShopPlan>,
    /// Every appliance address any page lists (the plans and the riser diagram).
    pub listed: BTreeSet<String>,
    /// The loop addresses (`L1.04`: loop and device) the pages that are no plan list (the riser
    /// diagram), and the plans' (Q6691).
    pub riser_loop: BTreeSet<String>,
    /// The addressed inputs its pages list for sprinkler tamper and waterflow switches (Q6811).
    pub sprinkler_inputs: Vec<super::fpsupervise::FaInput>,
}

impl FaShop {
    pub fn appliances(&self) -> usize {
        self.plans.iter().map(|p| p.appliances.len()).sum()
    }
    /// Its plans' other devices (modules, detectors, power supplies…).
    pub fn devices(&self) -> usize {
        self.plans.iter().map(|p| p.devices.len()).sum()
    }
    fn source(&self, page: u32) -> String {
        format!("{} p{page}", self.doc)
    }
}

/// `P2.N3.07` → (`P2.N3.07`, `P2.N3`): a panel or power supply, a circuit, a device number.
pub(crate) fn address_of(token: &str) -> Option<(String, String)> {
    let t = token.trim().trim_end_matches([',', ';']);
    let parts: Vec<&str> = t.split('.').collect();
    let [panel, circuit, device] = parts.as_slice() else { return None };
    let alnum = |s: &str, slash: bool| !s.is_empty() && s.len() <= 8 && s.chars().all(|c| c.is_ascii_alphanumeric() || (slash && c == '/'));
    let starts_letter = |s: &str| s.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
    let ok = alnum(panel, false)
        && starts_letter(panel)
        && alnum(circuit, true)
        && starts_letter(circuit)
        && (1..=3).contains(&device.len())
        && device.chars().all(|c| c.is_ascii_digit());
    ok.then(|| (t.to_ascii_uppercase(), format!("{panel}.{circuit}").to_ascii_uppercase()))
}

/// `15cd`, `177 cd`, `75CD` → the candela.
pub(crate) fn candela_of(token: &str) -> Option<u32> {
    let u = token.trim().to_ascii_uppercase();
    let n = u.strip_suffix("CD")?.trim();
    let v: u32 = n.parse().ok()?;
    (1..=1_000).contains(&v).then_some(v)
}

/// The level a plan title names (`2nd Fl. FA Plan` → `1`): `Fl.` and `Flr` read as
/// floor.
pub(crate) fn level_of_title(title: &str) -> Option<String> {
    let words: Vec<String> = title
        .split_whitespace()
        .map(|w| {
            let bare = w.trim_end_matches('.').to_ascii_uppercase();
            if matches!(bare.as_str(), "FL" | "FLR") { "FLOOR".to_string() } else { w.to_string() }
        })
        .collect();
    cadaddy_mepfix::sheet_reader::detect_levels(&words.join(" ")).into_iter().next()
}

/// A level name's number (`Level 2`, `2`, `L2`): the digits in it.
fn level_digits(name: &str) -> String {
    name.chars().filter(char::is_ascii_digit).collect()
}

/// Whether a model level is the one a plan's title names.
pub(crate) fn same_level(model: &str, shop: &str) -> bool {
    model.trim().eq_ignore_ascii_case(shop.trim()) || (!level_digits(shop).is_empty() && level_digits(model) == level_digits(shop))
}

fn text_centre(t: &TextItem) -> Vec2 {
    // A line of text starts at its insertion point; its middle half its width along it.
    let w = 0.6 * t.height * t.value.chars().count() as f64;
    let (s, c) = t.rotation.sin_cos();
    Vec2::new(t.at.x + 0.5 * w * c - 0.5 * t.height * s, t.at.y + 0.5 * w * s + 0.5 * t.height * c)
}

/// A page's device legend as read: its rows, the rows each drawn shape is, and where the table
/// is (page units: left, bottom, right, top).
pub(crate) struct LegendTable {
    pub rows: Vec<LegendRow>,
    pub shapes: BTreeMap<Shape, Vec<usize>>,
    pub bounds: [f64; 4],
}

/// The device legend on a page: its QTY | DESCRIPTION table (with MODEL, MOUNTING when it has
/// them), each row with its symbol cell's drawn shape and letters. None when the page has no
/// such table.
pub(crate) fn legend_of(d: &Drawing, texts: &[TextItem]) -> Option<LegendTable> {
    let header = |words: &[&str]| -> Option<&TextItem> {
        texts.iter().find(|t| {
            let u = t.value.trim().to_ascii_uppercase();
            words.iter().any(|w| u == *w || u.starts_with(&format!("{w} ")))
        })
    };
    let qty = header(&["QTY", "QTY.", "QUANTITY"])?;
    let desc = texts.iter().find(|t| t.value.trim().eq_ignore_ascii_case("DESCRIPTION") && (t.at.y - qty.at.y).abs() <= qty.height.max(1e-9))?;
    let h = qty.height.max(1e-9);
    let on_row = |t: &&TextItem| (t.at.y - qty.at.y).abs() <= h;
    let symbol = texts.iter().filter(on_row).find(|t| t.value.trim().eq_ignore_ascii_case("SYMBOL"));
    let model = texts.iter().filter(on_row).find(|t| t.value.trim().to_ascii_uppercase().starts_with("MODEL"));
    let mounting = texts.iter().filter(on_row).find(|t| t.value.trim().to_ascii_uppercase().starts_with("MOUNTING"));
    let backbox = texts.iter().filter(on_row).find(|t| t.value.trim().to_ascii_uppercase().starts_with("BACKBOX"));
    // The columns by their headers' middles: each cell's text goes to the nearest.
    let mut cols: Vec<(&str, f64)> = vec![("qty", text_centre(qty).x), ("desc", text_centre(desc).x)];
    for (name, t) in [("symbol", symbol), ("model", model), (key::MOUNTING, mounting), ("backbox", backbox)] {
        if let Some(t) = t {
            cols.push((name, text_centre(t).x));
        }
    }
    cols.sort_by(|a, b| a.1.total_cmp(&b.1));
    let left = cols.first().map_or(qty.at.x, |c| c.1) - 6.0 * h;
    let right = cols.last().map_or(desc.at.x, |c| c.1) + 12.0 * h;
    let col_of = |x: f64| cols.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs())).map(|c| c.0);
    let below: Vec<&TextItem> = texts
        .iter()
        .filter(|t| t.at.y < qty.at.y - 0.5 * h && t.at.x >= left && t.at.x <= right)
        .filter(|t| t.rotation.sin().abs() < 0.2)
        .take(MAX_TEXTS)
        .collect();
    // The symbol cell: left of the quantities.
    let symbol_right = cols.iter().find(|c| c.0 == "qty").map_or(qty.at.x, |c| c.1) - 0.8 * h;
    // The rows: each entry of the QTY column, top down; a gap of more than six rows' heights ends
    // the table. (The letters a symbol prints are in its cell, not the column.)
    let mut anchors: Vec<&TextItem> =
        below.iter().copied().filter(|t| col_of(text_centre(t).x) == Some("qty") && text_centre(t).x > symbol_right).collect();
    anchors.sort_by(|a, b| b.at.y.total_cmp(&a.at.y));
    let mut rows_y: Vec<f64> = Vec::new();
    for a in anchors {
        let last = rows_y.last().copied().unwrap_or(qty.at.y);
        if last - a.at.y > 12.0 * h {
            break;
        }
        if rows_y.last().is_none_or(|y| (y - a.at.y).abs() > 0.8 * h) {
            rows_y.push(a.at.y);
        }
        if rows_y.len() >= MAX_ROWS {
            break;
        }
    }
    if rows_y.is_empty() {
        return None;
    }
    // Each row's band: halfway to its neighbours (the first from the header, the last as far
    // below as the one above it reaches).
    let bands: Vec<(f64, f64)> = rows_y
        .iter()
        .enumerate()
        .map(|(i, y)| {
            let above = if i == 0 { qty.at.y - 0.5 * h } else { (rows_y.get(i - 1).copied().unwrap_or(*y) + y) / 2.0 };
            let below = match rows_y.get(i + 1) {
                Some(n) => (y + n) / 2.0,
                None => y - (above - y).max(2.0 * h),
            };
            (below, above)
        })
        .collect();
    let mut rows: Vec<LegendRow> = Vec::new();
    let mut shapes: BTreeMap<Shape, Vec<usize>> = BTreeMap::new();
    let wp_marks = cadaddy_mepfix::wordrules::words("fire_alarm.weatherproof_marks");
    for (i, (lo, hi)) in bands.iter().enumerate() {
        let in_symbol_cell = |t: &TextItem| text_centre(t).x <= symbol_right || col_of(text_centre(t).x) == Some("symbol");
        let cell = |name: &str| {
            let mut ts: Vec<&TextItem> = below
                .iter()
                .copied()
                .filter(|t| t.at.y > *lo && t.at.y <= *hi && col_of(text_centre(t).x) == Some(name))
                .filter(|t| name == "symbol" || !in_symbol_cell(t))
                .collect();
            ts.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
            ts.iter().map(|t| t.value.trim()).collect::<Vec<_>>().join(" ")
        };
        let q = cell("qty");
        let symbol_words: Vec<String> = below
            .iter()
            .filter(|t| t.at.y > *lo && t.at.y <= *hi && in_symbol_cell(t))
            .flat_map(|t| t.value.split_whitespace().map(str::to_ascii_uppercase).collect::<Vec<_>>())
            .collect();
        let weatherproof = symbol_words.iter().any(|w| wp_marks.iter().any(|m| m.eq_ignore_ascii_case(w)));
        let letters = symbol_words
            .iter()
            .filter(|w| !wp_marks.iter().any(|m| m.eq_ignore_ascii_case(w)) && w.chars().any(|c| c.is_ascii_alphabetic()) && w.len() <= 8)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        rows.push(LegendRow {
            qty: q.split_whitespace().rev().find_map(|w| w.parse().ok()),
            description: cell("desc"),
            model: cell("model"),
            mounting: cell(key::MOUNTING),
            weatherproof,
            letters,
        });
        // Its symbol: the linework left of its quantity, in its band.
        let drawn: Vec<&EntityKind> = d
            .model
            .iter()
            .filter(|e| matches!(e.kind, EntityKind::Line(_) | EntityKind::Circle(_) | EntityKind::Arc(_) | EntityKind::LwPolyline(_)))
            .filter_map(|e| {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                (!b.is_empty() && b.min.x >= left && b.max.x <= symbol_right && b.min.y > *lo && b.max.y < *hi).then_some(&e.kind)
            })
            .take(64)
            .collect();
        if drawn.len() >= 2
            && let Some(shape) = shape_of(drawn.into_iter())
        {
            shapes.entry(shape).or_default().push(i);
        }
    }
    let bottom = bands.last().map_or(qty.at.y, |b| b.0);
    Some(LegendTable { rows, shapes, bounds: [left, bottom, right, qty.at.y + 2.0 * h] })
}

/// Each address on a page with the candela printed by it (the same line or next to it): the
/// address, its circuit, the candela, where the label is and its height.
fn labels(texts: &[TextItem]) -> Vec<(String, String, Option<u32>, Vec2, f64)> {
    let mut out: Vec<(String, String, Option<u32>, Vec2, f64)> = Vec::new();
    let candelas: Vec<(u32, Vec2)> =
        texts.iter().flat_map(|t| t.value.split_whitespace().filter_map(candela_of).map(|c| (c, text_centre(t))).collect::<Vec<_>>()).collect();
    for t in texts.iter().take(MAX_TEXTS) {
        let placed = word_centres(t);
        let words: Vec<&str> = placed.iter().map(|(w, _)| w.as_str()).collect();
        for (k, w) in words.iter().enumerate() {
            let Some((address, circuit)) = address_of(w) else { continue };
            let h = t.height.max(1e-9);
            // Where its own word is (a label may print more than its address).
            let at = placed.get(k).map_or_else(|| text_centre(t), |p| p.1);
            let own = words.get(k + 1).and_then(|n| candela_of(n));
            let near = || {
                candelas
                    .iter()
                    .filter(|(_, p)| p.dist(at) <= CANDELA_REACH_H * h)
                    .min_by(|a, b| a.1.dist(at).total_cmp(&b.1.dist(at)))
                    .map(|(c, _)| *c)
            };
            if out.iter().any(|o| o.0 == address) || out.len() >= MAX_APPLIANCES {
                continue;
            }
            out.push((address, circuit, own.or_else(near), at, h));
        }
    }
    out
}

/// Read the shop drawing's imported pages (page number, the page as a drawing in sheet units).
/// None when they hold no device: no notification appliance with its candela, no device with
/// its loop address or its legend row's letters.
pub(crate) fn read_pages(doc: &str, pages: &[(u32, Drawing)]) -> Option<FaShop> {
    let mut shop = FaShop { doc: doc.to_string(), ..Default::default() };
    let mut legend_shapes: BTreeMap<Shape, Vec<usize>> = BTreeMap::new();
    let mut legend_box: Option<[f64; 4]> = None;
    let page_texts: Vec<Vec<TextItem>> = pages.iter().map(|(_, d)| sheet_facts::texts(d)).collect();
    // The sprinkler switches' inputs its points lists and riser give (Q6811).
    let named: Vec<(String, Vec<TextItem>)> = pages.iter().zip(&page_texts).map(|((p, _), t)| (format!("{doc} p{p}"), t.clone())).collect();
    shop.sprinkler_inputs = super::fpsupervise::fa_inputs(&named);
    drop(named);
    // The device legend: a QTY | DESCRIPTION table naming fire alarm devices, the one whose rows
    // draw the most symbols (a bill of materials lists the same words, drawing none).
    let mut best = 0usize;
    for ((page, d), texts) in pages.iter().zip(&page_texts) {
        let Some(table) = legend_of(d, texts) else { continue };
        if !table.rows.iter().any(|r| r.kind().is_some()) {
            continue;
        }
        let drawn: BTreeSet<usize> = table
            .shapes
            .values()
            .flatten()
            .copied()
            .chain(table.rows.iter().enumerate().filter(|(_, r)| !r.letters.is_empty()).map(|(i, _)| i))
            .collect();
        if drawn.len() + 1 > best {
            best = drawn.len() + 1;
            shop.legend = table.rows;
            legend_shapes = table.shapes;
            legend_box = Some(table.bounds);
            shop.legend_page = Some(*page);
        }
    }
    let is_appliance = |r: usize| shop.legend.get(r).is_some_and(|l| l.appliance().is_some());
    // The legend's symbols by their rows (for the shape finder): rows drawing one symbol (an
    // indoor strobe and its weatherproof one, told apart by the WP mark) share it.
    let shape_rows: BTreeMap<Shape, (String, String)> =
        legend_shapes.iter().map(|(s, rows)| (s.clone(), (rows.iter().map(usize::to_string).collect::<Vec<_>>().join(","), String::new()))).collect();
    // The rows by the letters their symbols print.
    let mut letters_rows: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, r) in shop.legend.iter().enumerate() {
        if !r.letters.is_empty() && !r.letters.contains(' ') {
            letters_rows.entry(r.letters.to_ascii_uppercase()).or_default().push(i);
        }
    }
    let wp_marks = cadaddy_mepfix::wordrules::words("fire_alarm.weatherproof_marks");
    // The loop addresses each page prints (the riser's, once the plans are known).
    let mut page_loops: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    for ((page, d), texts) in pages.iter().zip(&page_texts) {
        let found = labels(texts);
        shop.listed.extend(found.iter().filter(|l| l.2.is_some()).map(|l| l.0.clone()));
        let found: Vec<_> = found.into_iter().filter(|l| l.2.is_some()).collect();
        // The loop addresses, each where its word is: address, where, its text, its height.
        let loop_labels: Vec<(String, Vec2, usize, f64)> = texts
            .iter()
            .enumerate()
            .take(MAX_TEXTS)
            .flat_map(|(ti, t)| {
                word_centres(t)
                    .into_iter()
                    .filter(|(w, _)| loop_address(w))
                    .map(move |(w, p)| (w.trim_end_matches([',', ';', ':']).to_ascii_uppercase(), p, ti, t.height))
            })
            .take(MAX_APPLIANCES)
            .collect();
        page_loops.entry(*page).or_default().extend(loop_labels.iter().filter_map(|l| loop_parts(&l.0).map(|p| p.1)));
        if found.is_empty() && loop_labels.is_empty() {
            continue;
        }
        // The page's plan views and the level each names; a page whose titles are drawn as
        // shapes (no text to read) by its blocks of linework, each block's level told later by
        // its room numbers.
        let mut views: Vec<(sheet_facts::ViewTitle, String)> =
            sheet_facts::view_titles(d, texts).into_iter().filter_map(|v| level_of_title(&v.title).map(|l| (v, l))).collect();
        if views.is_empty() {
            let regions = sheet_facts::view_regions(d);
            let inside = |p: Vec2, r: &[f64; 4]| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
            let labelled: Vec<[f64; 4]> = regions
                .iter()
                .filter(|(r, _)| found.iter().any(|l| inside(l.3, r)) || loop_labels.iter().any(|l| inside(l.1, r)))
                .map(|(r, _)| *r)
                .collect();
            views = labelled
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let title = format!("plan {} (untitled)", i + 1);
                    (sheet_facts::ViewTitle { title, region: Some(*r), at: [r[0], r[3]], ..Default::default() }, String::new())
                })
                .collect();
        }
        if views.is_empty() {
            continue;
        }
        let view_of = |p: Vec2| -> Option<usize> {
            let inside = |r: &[f64; 4]| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
            // The smallest region holding it (a view inside a larger block of linework).
            let held = views
                .iter()
                .enumerate()
                .filter(|(_, (v, _))| v.region.as_ref().is_some_and(inside))
                .min_by(|a, b| {
                    let area = |v: &sheet_facts::ViewTitle| v.region.map_or(f64::INFINITY, |r| (r[2] - r[0]) * (r[3] - r[1]));
                    area(&a.1.0).total_cmp(&area(&b.1.0))
                })
                .map(|(i, _)| i);
            held.or_else(|| {
                views
                    .iter()
                    .enumerate()
                    .filter(|(_, (v, _))| v.at[1] >= p.y)
                    .min_by(|a, b| (a.1.0.at[1] - p.y).total_cmp(&(b.1.0.at[1] - p.y)))
                    .map(|(i, _)| i)
            })
        };
        let h = found.iter().map(|l| l.4).chain(loop_labels.iter().map(|l| l.3)).fold(f64::INFINITY, f64::min);
        let h = if h.is_finite() && h > 0.0 { h } else { 1.0 };
        let shapes = super::loosesym::find(d, 0, u64::MAX, &shape_rows, &|_, _| true, SYMBOL_MAX_H * h, &[]);
        // The device symbols (rings and boxes), the legend's own left out.
        let in_legend =
            |p: Vec2| Some(*page) == shop.legend_page && legend_box.is_some_and(|b| p.x >= b[0] && p.x <= b[2] && p.y >= b[1] && p.y <= b[3]);
        let syms: Vec<Sym> = symbols(d, SYMBOL_MAX_H * h).into_iter().filter(|s| !in_legend(s.at)).collect();
        // The letters each symbol prints (a legend row's: `DM`, `EOL`).
        let mut sym_letters: Vec<Option<String>> = vec![None; syms.len()];
        for t in texts.iter().take(MAX_TEXTS) {
            for (w, p) in word_centres(t) {
                let up = w.to_ascii_uppercase();
                if !letters_rows.contains_key(&up) {
                    continue;
                }
                let holder = syms
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| s.holds(p))
                    .min_by(|a, b| (a.1.half.x * a.1.half.y).total_cmp(&(b.1.half.x * b.1.half.y)))
                    .map(|(j, _)| j);
                if let Some(slot) = holder.and_then(|j| sym_letters.get_mut(j)) {
                    *slot = Some(up);
                }
            }
        }
        // Whether a symbol's letters make it an appliance's (else another device's).
        let sym_appliance: Vec<Option<bool>> =
            sym_letters.iter().map(|l| l.as_ref().and_then(|l| letters_rows.get(l)).map(|rows| rows.iter().any(|r| is_appliance(*r)))).collect();
        // Each device label (appliance addresses, then loop addresses) takes the nearest symbol,
        // one each: an appliance's label doesn't take the detector beside it, whose loop address
        // is nearer it, nor a lettered module.
        let n_app = found.len();
        let label_at: Vec<Vec2> = found.iter().map(|l| l.3).chain(loop_labels.iter().map(|l| l.1)).collect();
        let sym_at: Vec<Vec2> = syms.iter().map(|s| s.at).collect();
        let taken: BTreeMap<usize, usize> = super::archauthority::pair(&label_at, &sym_at, SYMBOL_REACH_H * h, |i, j| {
            sym_appliance.get(j).copied().flatten().is_none_or(|app| app == (i < n_app))
        })
        .into_iter()
        .collect();
        let wps: Vec<Vec2> = texts.iter().filter(|t| wp_marks.iter().any(|m| t.value.trim().eq_ignore_ascii_case(m))).map(text_centre).collect();
        // A symbol's legend rows: by its letters, else by its drawn shape (rows of the kind wanted).
        let rows_of = |j: Option<usize>, near: Vec2, reach: f64, appliance: bool| -> (Vec<usize>, &'static str) {
            let by_letters: Vec<usize> = j
                .and_then(|j| sym_letters.get(j))
                .and_then(|l| l.as_ref())
                .and_then(|l| letters_rows.get(l))
                .map(|rows| rows.iter().copied().filter(|r| is_appliance(*r) == appliance).collect())
                .unwrap_or_default();
            if !by_letters.is_empty() {
                return (by_letters, "letters");
            }
            let sym = shapes.iter().filter(|f| f.at.dist(near) <= reach).min_by(|a, b| a.at.dist(near).total_cmp(&b.at.dist(near)));
            let rows: Vec<usize> = sym
                .map(|f| f.row.split(',').filter_map(|r| r.parse::<usize>().ok()).filter(|r| is_appliance(*r) == appliance).collect())
                .unwrap_or_default();
            (rows, "shape")
        };
        let mut plans: Vec<ShopPlan> =
            views.iter().map(|(v, l)| ShopPlan { page: *page, title: v.title.trim().to_string(), level: l.clone(), ..Default::default() }).collect();
        for (k, (address, circuit, candela, at, lh)) in found.into_iter().enumerate() {
            let Some(vi) = view_of(at) else { continue };
            // Its symbol: the one its label took, else the legend shape nearest its label; its
            // legend rows by that symbol's letters or shape.
            let reach = SYMBOL_REACH_H * lh;
            let j = taken.get(&k).copied();
            let spot = j.and_then(|j| syms.get(j)).map(|s| s.at);
            let near = spot.unwrap_or(at);
            let (rows, by) = rows_of(j, near, reach, true);
            let spot = spot
                .or_else(|| {
                    shapes.iter().filter(|f| f.at.dist(near) <= reach).min_by(|a, b| a.at.dist(near).total_cmp(&b.at.dist(near))).map(|f| f.at)
                })
                .unwrap_or(at);
            let marked = wps.iter().any(|w| w.dist(spot) <= WP_REACH_H * lh);
            // Of the rows its symbol is, the one weatherproof as it is marked (else the most numerous).
            let row = {
                let of = |want: Option<bool>| {
                    rows.iter()
                        .copied()
                        .filter(|r| want.is_none_or(|w| shop.legend.get(*r).is_some_and(|l| l.outdoor() == w)))
                        .max_by_key(|r| shop.legend.get(*r).and_then(|l| l.qty).unwrap_or(0))
                };
                of(Some(marked)).or_else(|| of(None))
            };
            let weatherproof = marked || row.and_then(|r| shop.legend.get(r)).is_some_and(LegendRow::outdoor);
            let (row, row_basis) = match row {
                Some(r) if by == "letters" => (Some(r), "its symbol prints the legend row's letters".to_string()),
                Some(r) => (Some(r), "its symbol is the legend row's".to_string()),
                None => match usual_row(&shop.legend, weatherproof) {
                    Some(r) => (
                        Some(r),
                        format!(
                            "its symbol matched no legend sample: the legend's most numerous {} notification appliance taken (inferred)",
                            if weatherproof { "weatherproof" } else { "indoor" }
                        ),
                    ),
                    None => (None, "no notification row in the legend".to_string()),
                },
            };
            if let Some(p) = plans.get_mut(vi) {
                p.appliances.push(Appliance { address, circuit, candela, at: spot, weatherproof, row, row_basis });
            }
        }
        // The room numbers on each plan (numbers and room tags a few characters long; not a
        // symbol's letters).
        for t in texts.iter().filter(|t| t.rotation.sin().abs() < 0.2) {
            let v = t.value.trim();
            if v.is_empty()
                || v.len() > 8
                || !v.chars().any(|c| c.is_ascii_digit())
                || v.contains(' ')
                || address_of(v).is_some()
                || candela_of(v).is_some()
                || loop_address(v)
                || letters_rows.contains_key(&v.to_ascii_uppercase())
            {
                continue;
            }
            if let Some(p) = view_of(text_centre(t)).and_then(|vi| plans.get_mut(vi))
                && p.rooms.len() < MAX_ROOMS
            {
                p.rooms.push((v.to_string(), text_centre(t)));
            }
        }
        // The other devices: each loop address at the symbol its label took, its row by the
        // symbol's letters, else the letters its own label prints (`P L1.10`), else its shape.
        let device_row = |rows: &[usize]| rows.iter().copied().max_by_key(|r| shop.legend.get(*r).and_then(|l| l.qty).unwrap_or(0));
        let mut placed: BTreeSet<String> = BTreeSet::new();
        let mut later: Vec<usize> = Vec::new();
        for (k, (address, at, ti, lh)) in loop_labels.iter().enumerate() {
            let Some((lp, base)) = loop_parts(address) else { continue };
            let Some(j) = taken.get(&(n_app + k)).copied() else {
                later.push(k);
                continue;
            };
            let Some(sym) = syms.get(j) else { continue };
            let (mut rows, mut by) = rows_of(Some(j), sym.at, SYMBOL_REACH_H * lh, false);
            if by != "letters" {
                let own: Vec<usize> = texts
                    .get(*ti)
                    .map(|t| {
                        t.value
                            .split_whitespace()
                            .filter_map(|w| letters_rows.get(&w.to_ascii_uppercase()))
                            .flatten()
                            .copied()
                            .filter(|r| !is_appliance(*r))
                            .collect()
                    })
                    .unwrap_or_default();
                if !own.is_empty() {
                    (rows, by) = (own, "label");
                }
            }
            let row = device_row(&rows);
            let row_basis = match (row, by) {
                (None, _) => "its symbol matched no legend row".to_string(),
                (Some(_), "letters") => "its symbol prints the legend row's letters".to_string(),
                (Some(_), "label") => "its label prints the legend row's letters".to_string(),
                (Some(_), _) => "its symbol is the legend row's drawn sample".to_string(),
            };
            let letters = sym_letters.get(j).cloned().flatten().unwrap_or_default();
            if let Some(p) = view_of(sym.at).or_else(|| view_of(*at)).and_then(|vi| plans.get_mut(vi))
                && !p.devices.iter().any(|d| d.address == *address)
            {
                p.devices.push(ShopDevice { address: address.clone(), circuit: lp, at: sym.at, row, row_basis, letters });
                placed.insert(base);
            }
        }
        // A label no symbol was left for: another point of a module already placed (`L1.04.2`
        // printed apart from `L1.04.1`), else an address with no symbol by it.
        for k in later {
            let Some((address, at, _, _)) = loop_labels.get(k) else { continue };
            if loop_parts(address).is_some_and(|(_, base)| placed.contains(&base)) {
                continue;
            }
            if let Some(p) = view_of(*at).and_then(|vi| plans.get_mut(vi))
                && p.unplaced.len() < MAX_ROOMS
                && !p.unplaced.contains(address)
            {
                p.unplaced.push(address.clone());
            }
        }
        // The symbols printing a legend row's letters that no label took: devices with no address
        // (a power supply, an end-of-line resistor, a door holder).
        for (j, sym) in syms.iter().enumerate() {
            if taken.values().any(|t| *t == j) {
                continue;
            }
            let Some(letters) = sym_letters.get(j).cloned().flatten() else { continue };
            let rows: Vec<usize> = letters_rows.get(&letters).map(|r| r.iter().copied().filter(|r| !is_appliance(*r)).collect()).unwrap_or_default();
            let Some(row) = device_row(&rows) else { continue };
            if let Some(p) = view_of(sym.at).and_then(|vi| plans.get_mut(vi))
                && p.devices.len() < MAX_APPLIANCES
            {
                p.devices.push(ShopDevice {
                    address: String::new(),
                    circuit: String::new(),
                    at: sym.at,
                    row: Some(row),
                    row_basis: "its symbol prints the legend row's letters (no address: not on a loop)".to_string(),
                    letters,
                });
            }
        }
        shop.plans.extend(plans.into_iter().filter(|p| !p.appliances.is_empty() || !p.devices.is_empty()));
    }
    // A page listing every appliance the other pages' plans show is the system's riser diagram,
    // no floor plan.
    let pages_of: BTreeMap<u32, BTreeSet<String>> = shop.plans.iter().fold(BTreeMap::new(), |mut m, p| {
        m.entry(p.page).or_default().extend(p.appliances.iter().map(|a| a.address.clone()));
        m
    });
    let mut riser: BTreeSet<u32> = pages_of
        .iter()
        .filter(|(page, mine)| {
            let others: BTreeSet<&String> = pages_of.iter().filter(|(p, _)| p != page).flat_map(|(_, a)| a.iter()).collect();
            !others.is_empty() && others.iter().all(|a| mine.contains(*a))
        })
        .map(|(p, _)| *p)
        .collect();
    // Every page lists them all (one floor plan and its riser): the plan is the page with the
    // most room numbers.
    if riser.len() == pages_of.len() {
        let rooms = |page: u32| shop.plans.iter().filter(|p| p.page == page).map(|p| p.rooms.len()).sum::<usize>();
        if let Some(plan) = riser.iter().copied().max_by_key(|p| (rooms(*p), std::cmp::Reverse(*p))) {
            riser.remove(&plan);
        }
    }
    shop.plans.retain(|p| !riser.contains(&p.page));
    // The loop addresses the pages that are no plan list: the riser's.
    let plan_pages: BTreeSet<u32> = shop.plans.iter().map(|p| p.page).collect();
    shop.riser_loop = page_loops.into_iter().filter(|(p, _)| !plan_pages.contains(p)).flat_map(|(_, a)| a).take(MAX_APPLIANCES).collect();
    (shop.appliances() + shop.devices() > 0).then_some(shop)
}

/// A loop (signalling line circuit) device's address: `L7.42`, a module's points `L1.04.1`,
/// `L1.04.1/.2`.
fn loop_address(token: &str) -> bool {
    loop_parts(token).is_some()
}

/// A loop address's loop and its device (`L1.04.1/.2` → `L1`, `L1.04`): the signalling line
/// circuit a device is on is the one its address names (Q6691).
pub(crate) fn loop_parts(token: &str) -> Option<(String, String)> {
    let t = token.trim().trim_end_matches([',', ';', ':']);
    let (a, rest) = t.split_once('.')?;
    let letters = a.chars().take_while(char::is_ascii_alphabetic).count();
    let digits = |s: &str, most: usize| !s.is_empty() && s.len() <= most && s.chars().all(|c| c.is_ascii_digit());
    if !(1..=3).contains(&letters) || a.len() <= letters || !digits(a.get(letters..)?, 3) {
        return None;
    }
    let (device, points) = match rest.split_once('.') {
        Some((dv, pts)) => (dv, Some(pts)),
        None => (rest, None),
    };
    if !digits(device, 3) {
        return None;
    }
    // A module's points: `1`, `1/.2`, `1/2`.
    if let Some(pts) = points
        && !pts.split('/').all(|p| digits(p.trim_start_matches('.'), 2))
    {
        return None;
    }
    let up = a.to_ascii_uppercase();
    Some((up.clone(), format!("{up}.{device}")))
}

/// Each word of a text and where its middle is (a line of text starts at its insertion point;
/// each character about 0.6 of its height wide).
fn word_centres(t: &TextItem) -> Vec<(String, Vec2)> {
    let w = 0.6 * t.height;
    let (s, c) = t.rotation.sin_cos();
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let chars: Vec<char> = t.value.chars().take(256).collect();
    for i in 0..=chars.len() {
        let space = chars.get(i).is_none_or(|ch| ch.is_whitespace());
        match (space, start) {
            (false, None) => start = Some(i),
            (true, Some(b)) => {
                let along = w * (b as f64 + (i - b) as f64 / 2.0);
                let word: String = chars.get(b..i).map(|cs| cs.iter().collect()).unwrap_or_default();
                out.push((word, Vec2::new(t.at.x + along * c - 0.5 * t.height * s, t.at.y + along * s + 0.5 * t.height * c)));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// A device symbol drawn on a page: its middle and half its size across and up.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sym {
    at: Vec2,
    half: Vec2,
}

impl Sym {
    /// Whether a point is in it (a little margin round it).
    fn holds(&self, p: Vec2) -> bool {
        (p.x - self.at.x).abs() <= 1.1 * self.half.x && (p.y - self.at.y).abs() <= 1.1 * self.half.y
    }
}

/// The device symbols on a page no wider than `max_size`: rings (circles, closed outlines whose
/// corners all lie about one distance from their middle) and boxes (closed rectangles, as a
/// polyline or as four lines meeting at their corners: a module, a power supply, a resistor);
/// symbols about one middle are one (the larger kept).
fn symbols(d: &Drawing, max_size: f64) -> Vec<Sym> {
    let mut out: Vec<Sym> = Vec::new();
    if !(max_size.is_finite() && max_size > 0.0) {
        return out;
    }
    let mut found: Vec<Sym> = Vec::new();
    // Short straight lines across or up, for the boxes drawn as lines.
    let tol = 0.03 * max_size;
    let mut straight: Vec<(Vec2, Vec2)> = Vec::new();
    for e in d.model.iter() {
        if found.len() >= MAX_TEXTS {
            break;
        }
        match &e.kind {
            EntityKind::Circle(c) if c.radius > 0.0 && 2.0 * c.radius <= max_size => {
                found.push(Sym { at: c.center.xy(), half: Vec2::new(c.radius, c.radius) });
            }
            EntityKind::LwPolyline(p) if p.vertices.len() >= 4 && p.vertices.len() <= 256 => {
                let first_last = p.vertices.first().zip(p.vertices.last()).map(|(a, b)| a.p.dist(b.p));
                let (lo_x, lo_y, hi_x, hi_y) =
                    p.vertices.iter().fold((f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY), |b, v| {
                        (b.0.min(v.p.x), b.1.min(v.p.y), b.2.max(v.p.x), b.3.max(v.p.y))
                    });
                let (w, h) = (hi_x - lo_x, hi_y - lo_y);
                if !(w > 0.0 && h > 0.0 && w <= max_size && h <= max_size) {
                    continue;
                }
                let closed = p.closed || first_last.is_some_and(|g| g <= 0.05 * w.max(h));
                if !closed {
                    continue;
                }
                let corners: Vec<Vec2> = {
                    let mut v: Vec<Vec2> = p.vertices.iter().map(|v| v.p).collect();
                    if !p.closed && v.len() > 1 {
                        v.pop();
                    }
                    v
                };
                // A box: four corners, each on the outline's box, its sides square to the page.
                let on_box =
                    |q: &Vec2| ((q.x - lo_x).abs() <= tol || (q.x - hi_x).abs() <= tol) && ((q.y - lo_y).abs() <= tol || (q.y - hi_y).abs() <= tol);
                let straight_sides = p.vertices.iter().all(|v| v.bulge.abs() < 1e-6);
                if corners.len() == 4 && straight_sides && corners.iter().all(on_box) {
                    found.push(Sym { at: Vec2::new((lo_x + hi_x) / 2.0, (lo_y + hi_y) / 2.0), half: Vec2::new(w / 2.0, h / 2.0) });
                    continue;
                }
                if corners.len() < 8 {
                    continue;
                }
                let n = corners.len() as f64;
                let sum = corners.iter().fold(Vec2::new(0.0, 0.0), |a, v| a + *v);
                let c = Vec2::new(sum.x / n, sum.y / n);
                let (lo, hi) = corners.iter().fold((f64::INFINITY, 0.0f64), |(lo, hi), v| (lo.min(v.dist(c)), hi.max(v.dist(c))));
                if lo > 0.0 && hi <= 1.2 * lo {
                    found.push(Sym { at: c, half: Vec2::new(hi, hi) });
                }
            }
            EntityKind::Line(l) => {
                let (a, b) = (l.a.xy(), l.b.xy());
                let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
                if a.dist(b) <= max_size && a.dist(b) > tol && (dx <= tol || dy <= tol) && straight.len() < MAX_TEXTS {
                    straight.push((a, b));
                }
            }
            _ => {}
        }
    }
    // The boxes drawn as four lines: a line across, the line across above it as long, and the
    // two lines up joining their ends.
    // The lines by their ends (cells two tolerances wide), to find the one joining two points.
    let end_cell = |p: Vec2| ((p.x / (2.0 * tol)).floor() as i64, (p.y / (2.0 * tol)).floor() as i64);
    let mut by_end: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, (a, b)) in straight.iter().enumerate() {
        by_end.entry(end_cell(*a)).or_default().push(i);
        by_end.entry(end_cell(*b)).or_default().push(i);
    }
    let has_line = |p: Vec2, q: Vec2| {
        let (cx, cy) = end_cell(p);
        (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y))).any(|k| {
            by_end
                .get(&k)
                .into_iter()
                .flatten()
                .filter_map(|i| straight.get(*i))
                .any(|(a, b)| (a.dist(p) <= 1.5 * tol && b.dist(q) <= 1.5 * tol) || (a.dist(q) <= 1.5 * tol && b.dist(p) <= 1.5 * tol))
        })
    };
    let mut grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    let cell_of = |p: Vec2| ((p.x / max_size).floor() as i64, (p.y / max_size).floor() as i64);
    // Each line by its left (lower) end.
    let left_end = |a: Vec2, b: Vec2| if (a.x, a.y) <= (b.x, b.y) { a } else { b };
    for (i, (a, b)) in straight.iter().enumerate() {
        grid.entry(cell_of(left_end(*a, *b))).or_default().push(i);
    }
    for (a, b) in straight.iter().filter(|(a, b)| (b.y - a.y).abs() <= tol) {
        if found.len() >= MAX_TEXTS {
            break;
        }
        let (l, r) = if a.x <= b.x { (*a, *b) } else { (*b, *a) };
        let (cx, cy) = cell_of(l);
        for k in (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y))) {
            for j in grid.get(&k).into_iter().flatten() {
                let Some((p, q)) = straight.get(*j) else { continue };
                if (q.y - p.y).abs() > tol {
                    continue;
                }
                let (l2, r2) = if p.x <= q.x { (*p, *q) } else { (*q, *p) };
                let up = l2.y - l.y;
                if up > tol && (l2.x - l.x).abs() <= tol && (r2.x - r.x).abs() <= tol && has_line(l, l2) && has_line(r, r2) {
                    found.push(Sym { at: Vec2::new((l.x + r.x) / 2.0, l.y + up / 2.0), half: Vec2::new((r.x - l.x) / 2.0, up / 2.0) });
                }
            }
        }
    }
    // One to a middle: the larger kept (a ring drawn in a box is one symbol).
    found.sort_by(|a, b| (b.half.x * b.half.y).total_cmp(&(a.half.x * a.half.y)));
    let mut kept: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for f in found {
        let (cx, cy) = cell_of(f.at);
        let dup = (cx - 1..=cx + 1).flat_map(|x| (cy - 1..=cy + 1).map(move |y| (x, y))).any(|k| {
            kept.get(&k).is_some_and(|ix| ix.iter().any(|i| out.get(*i).is_some_and(|o: &Sym| o.at.dist(f.at) <= 0.3 * o.half.x.max(o.half.y))))
        });
        if !dup {
            kept.entry((cx, cy)).or_default().push(out.len());
            out.push(f);
        }
    }
    out
}

/// The legend row an appliance whose symbol matched none is taken as: the most numerous
/// notification row of its kind (weatherproof or not), else of any.
fn usual_row(legend: &[LegendRow], weatherproof: bool) -> Option<usize> {
    let best = |want: Option<bool>| {
        legend
            .iter()
            .enumerate()
            .filter(|(_, r)| r.appliance().is_some() && want.is_none_or(|w| r.outdoor() == w))
            .max_by_key(|(_, r)| r.qty.unwrap_or(0))
            .map(|(i, _)| i)
    };
    best(Some(weatherproof)).or_else(|| best(None))
}

/// Read one submittal PDF as a fire alarm shop drawing: None when it is none (its first pages
/// name no fire alarm document, or no page labels an appliance with its candela).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn read_file(path: &str) -> std::result::Result<Option<FaShop>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let n = cadaddy_io::pdf_read::page_count(&bytes).map_err(|e| e.to_string())?.min(MAX_PAGES);
    let doc_words = cadaddy_mepfix::wordrules::words("fire_alarm.shop_document_words");
    let import = |page: u32| {
        let opts = cadaddy_io::pdf_read::PdfOptions {
            page,
            scale: Some(1.0),
            layout: false,
            markups: false,
            images: false,
            recover_text: false,
            ..Default::default()
        };
        cadaddy_io::pdf_read::read(&bytes, &opts).map(|imp| imp.drawing).map_err(|e| format!("page {page}: {e}"))
    };
    let mut pages: Vec<(u32, Drawing)> = Vec::new();
    let mut fire_alarm = false;
    for page in 1..=n {
        let d = import(page)?;
        if !fire_alarm {
            let up: String = sheet_facts::texts(&d).iter().map(|t| t.value.to_ascii_uppercase()).collect::<Vec<_>>().join(" ");
            fire_alarm = doc_words.iter().any(|w| up.contains(w));
            // A document whose first pages name no fire alarm system is none of these.
            if !fire_alarm && page >= FIRST_PAGES {
                return Ok(None);
            }
        }
        pages.push((page, d));
    }
    if !fire_alarm {
        return Ok(None);
    }
    let name = std::path::Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().to_string());
    Ok(read_pages(&name, &pages))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn read_file(_path: &str) -> std::result::Result<Option<FaShop>, String> {
    Err("reading submittal files is not available on the web".to_string())
}

/// The fire alarm shop drawings among some submittal files (PDFs or folders): those read, and
/// the files that couldn't be read with why.
pub(crate) fn read_files(paths: &[String]) -> (Vec<FaShop>, Vec<(String, String)>) {
    let mut out = Vec::new();
    let mut unread = Vec::new();
    for f in super::submittals::pdf_files(paths).into_iter().take(MAX_FILES) {
        if !f.to_ascii_lowercase().ends_with(".pdf") {
            continue;
        }
        match read_file(&f) {
            Ok(Some(shop)) => out.push(shop),
            Ok(None) => {}
            Err(e) => unread.push((f, e)),
        }
    }
    (out, unread)
}

fn shop_json(shop: &FaShop) -> Value {
    json!({
        "file": shop.doc,
        "legend_page": shop.legend_page,
        "legend": shop.legend.iter().map(|r| json!({
            "qty": r.qty, "description": r.description, "model": r.model, key::MOUNTING: r.mounting,
            key::KIND: r.appliance(), "mount": r.mount(), "weatherproof": r.outdoor(),
        })).collect::<Vec<_>>(),
        "plans": shop.plans.iter().map(|p| json!({
            "page": p.page, "title": p.title, key::LEVEL: p.level, "rooms": p.rooms.len(),
            "appliances": p.appliances.iter().map(|a| json!({
                "address": a.address, key::CIRCUIT: a.circuit, "candela": a.candela, "at": [a.at.x, a.at.y],
                "weatherproof": a.weatherproof, "row": a.row.and_then(|r| shop.legend.get(r)).map(|r| r.description.clone()), "row_basis": a.row_basis,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "appliances": shop.appliances(),
        "listed": shop.listed.len(),
    })
}

fn run(_s: &mut Session, p: &Value) -> Result<Value> {
    let paths: Vec<String> = match p.get("paths") {
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).take(MAX_FILES).collect(),
        Some(Value::String(one)) => vec![one.clone()],
        None | Some(Value::Null) => Vec::new(),
        Some(v) => return Err(bad(CMD, format!("`paths` is a list of paths, not {v}"))),
    };
    if paths.is_empty() {
        return Err(bad(CMD, "give the submittal PDFs, or a folder of them (`paths`)"));
    }
    let (shops, unread) = read_files(&paths);
    Ok(json!({
        "docs": shops.iter().map(shop_json).collect::<Vec<_>>(),
        "unread": unread.iter().map(|(f, e)| json!({"file": f, "error": e})).collect::<Vec<_>>(),
    }))
}

// ─── Onto the model ──────────────────────────────────────────────────────────

/// A similarity (scale, turn, shift) from a shop plan's page onto the model's plan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    a: f64,
    b: f64,
    tx: f64,
    ty: f64,
}

impl Fit {
    pub fn apply(&self, p: Vec2) -> Vec2 {
        Vec2::new(self.a * p.x - self.b * p.y + self.tx, self.b * p.x + self.a * p.y + self.ty)
    }
    pub fn scale(&self) -> f64 {
        self.a.hypot(self.b)
    }
}

/// The least-squares similarity taking `from` onto `to`.
fn similarity(pairs: &[(Vec2, Vec2)]) -> Option<Fit> {
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return None;
    }
    let (sp, sq) = pairs.iter().fold((Vec2::new(0.0, 0.0), Vec2::new(0.0, 0.0)), |(a, b), (p, q)| (a + *p, b + *q));
    let (cp, cq) = (Vec2::new(sp.x / n, sp.y / n), Vec2::new(sq.x / n, sq.y / n));
    let (mut dot, mut cross, mut norm) = (0.0, 0.0, 0.0);
    for (p, q) in pairs {
        let (u, v) = (*p - cp, *q - cq);
        dot += u.x * v.x + u.y * v.y;
        cross += u.x * v.y - u.y * v.x;
        norm += u.x * u.x + u.y * u.y;
    }
    if !(norm.is_finite() && norm > 0.0) {
        return None;
    }
    let (a, b) = (dot / norm, cross / norm);
    let fit = Fit { a, b, tx: cq.x - (a * cp.x - b * cp.y), ty: cq.y - (b * cp.x + a * cp.y) };
    (fit.scale().is_finite() && fit.scale() > 0.0).then_some(fit)
}

/// The fit of a plan's room numbers onto the model's rooms of its level (number → middle):
/// the worst pair dropped while one is farther than `tol` off, then kept when enough pairs
/// agree. The fit and the pairs it kept and its RMS (model units).
pub(crate) fn fit_rooms(plan: &[(String, Vec2)], model: &BTreeMap<String, Vec2>, tol: f64, rms_most: f64) -> Option<(Fit, usize, f64)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (n, _) in plan {
        *counts.entry(n.as_str()).or_default() += 1;
    }
    let mut pairs: Vec<(Vec2, Vec2)> =
        plan.iter().filter(|(n, _)| counts.get(n.as_str()) == Some(&1)).filter_map(|(n, p)| model.get(n).map(|q| (*p, *q))).take(MAX_ROOMS).collect();
    loop {
        let fit = similarity(&pairs)?;
        let worst = pairs.iter().enumerate().map(|(i, (p, q))| (i, fit.apply(*p).dist(*q))).max_by(|a, b| a.1.total_cmp(&b.1));
        match worst {
            Some((i, d)) if d > tol && pairs.len() > FIT_LEAST => {
                pairs.remove(i);
            }
            _ => {
                let rms = (pairs.iter().map(|(p, q)| fit.apply(*p).dist(*q).powi(2)).sum::<f64>() / pairs.len().max(1) as f64).sqrt();
                return (pairs.len() >= FIT_LEAST && rms <= rms_most).then_some((fit, pairs.len(), rms));
            }
        }
    }
}

/// A level's rooms by number (a number two rooms carry is none).
fn level_rooms(rooms: &[ModelRoom], level: &str) -> BTreeMap<String, Vec2> {
    let mut m: BTreeMap<String, Vec2> = BTreeMap::new();
    let mut twice: BTreeSet<String> = BTreeSet::new();
    for r in rooms.iter().filter(|r| r.level == level && !r.number.trim().is_empty()) {
        let n = r.number.trim().to_string();
        if m.insert(n.clone(), r.at).is_some() {
            twice.insert(n);
        }
    }
    m.retain(|n, _| !twice.contains(n));
    m
}

/// A model room with its number, level and middle.
pub(crate) struct ModelRoom {
    pub number: String,
    pub level: String,
    pub at: Vec2,
}

/// What [`apply`] did.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct Applied {
    pub docs: Vec<String>,
    /// Plans laid onto their levels: `doc p4 2nd Fl. …: level 2, 31 rooms fit (0.9 ft)`.
    pub plans: Vec<String>,
    /// Plans that couldn't be: why.
    pub not_fit: Vec<String>,
    /// Design devices the shop drawing's appliance took the place of; appliances added; design
    /// devices left out (no appliance near them: review items).
    pub superseded: usize,
    pub added: usize,
    pub left_out: Vec<(String, String)>,
    /// The legend's quantity against what was placed or read, where they differ.
    pub quantities: Vec<String>,
    pub by_kind: BTreeMap<String, usize>,
    /// The design's devices that took a shop drawing device's loop address (and its spot), and
    /// the shop drawing's devices no design device was near (added from it).
    pub addressed: usize,
    pub initiating_unmatched: usize,
    /// The shop drawing's other devices (Q6691): those that took a design device's place, those
    /// of them that retyped it (the design read a door holder as a detector), those added; the
    /// design's fire alarm devices no shop device was near (kept, for review).
    pub devices_superseded: usize,
    pub retyped: Vec<String>,
    pub devices_added: usize,
    pub design_kept: Vec<String>,
}

/// How far apart (feet) a shop drawing's equipment (a panel, a power supply) and the design's
/// of its kind may be and still be one.
const EQUIP_PAIR_FT: f64 = 30.0;

/// Whether a read device is a fire alarm device a shop drawing's (not an appliance) may take the
/// place of: a fire alarm plan's mark, or a kind `fire_alarm.design_kinds` lists.
fn fire_alarm_design(dv: &ReadDevice) -> bool {
    if notification(dv) || dv.fire_alarm.is_some() {
        return false;
    }
    dv.kind == Kind::FireAlarmDeviceWords
        || super::guided::legend_kind(&dv.kind_source).is_some_and(|(k, _)| cadaddy_mepfix::wordrules::words("fire_alarm.design_kinds").contains(&k))
}

/// Whether a read device is a notification appliance (`devices.legend_kind`): its mark, kind
/// and legend row read together.
pub(crate) fn notification(dv: &ReadDevice) -> bool {
    let words = format!("{} {} {}", dv.tag, dv.kind, dv.kind_source);
    super::guided::legend_kind(&words).is_some_and(|(k, _)| k == "fire_alarm_notification") || dv.kind == Kind::FireAlarmNotification
}

/// Lay the shop drawings' plans onto the model and let their appliances supersede the design
/// plans' notification devices on those levels (see the module's doc). `upf`: model units per
/// foot. The design devices left out are returned by handle with why (for the job's ledger).
pub(crate) fn apply(shops: &[FaShop], rooms: &[ModelRoom], devices: &mut Vec<ReadDevice>, upf: f64) -> Applied {
    let mut out = Applied::default();
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    for shop in shops {
        out.docs.push(shop.doc.clone());
        let mut placed_by_row: BTreeMap<usize, usize> = BTreeMap::new();
        let mut covered: BTreeSet<String> = BTreeSet::new();
        for plan in &shop.plans {
            let label = format!("{} p{} {}", shop.doc, plan.page, plan.title);
            // The model's levels it may be: the one its title names, else each (its room numbers
            // tell which).
            let mut levels: Vec<String> = Vec::new();
            for r in rooms.iter().filter(|r| plan.level.is_empty() || same_level(&r.level, &plan.level)) {
                if !levels.contains(&r.level) {
                    levels.push(r.level.clone());
                }
            }
            if levels.is_empty() {
                out.not_fit.push(format!("{label}: no level {} among the model's rooms", plan.level));
                continue;
            }
            let mut best: Option<(String, Fit, usize, f64)> = None;
            let mut printed = 0usize;
            for level in &levels {
                let model = level_rooms(rooms, level);
                printed = printed.max(plan.rooms.iter().filter(|(r, _)| model.contains_key(r)).count());
                if let Some((fit, n, rms)) = fit_rooms(&plan.rooms, &model, FIT_TOL_FT * upf, FIT_RMS_FT * upf)
                    && best.as_ref().is_none_or(|b| n > b.2 || (n == b.2 && rms < b.3))
                {
                    best = Some((level.clone(), fit, n, rms));
                }
            }
            let Some((level, fit, n, rms)) = best else {
                out.not_fit.push(format!(
                    "{label}: its room numbers don't line up with {} rooms ({} numbers printed, at most {printed} of them a level's)",
                    if plan.level.is_empty() { "any level's".to_string() } else { format!("level {}'s", plan.level) },
                    plan.rooms.len()
                ));
                continue;
            };
            covered.insert(level.clone());
            out.plans.push(format!(
                "{label}: level {level}{}, {n} rooms fit ({:.1} ft)",
                if plan.level.is_empty() { " (by its room numbers: its title isn't text)" } else { "" },
                rms / upf
            ));
            // The design's notification devices on the level, and the shop's appliances there.
            let design: Vec<usize> = devices.iter().enumerate().filter(|(_, dv)| dv.level == level && notification(dv)).map(|(i, _)| i).collect();
            let design_at: Vec<Vec2> = design.iter().filter_map(|i| devices.get(*i)).map(|dv| Vec2::new(dv.at[0], dv.at[1])).collect();
            let shop_at: Vec<Vec2> = plan.appliances.iter().map(|a| fit.apply(a.at)).collect();
            let pairs = super::archauthority::pair(&shop_at, &design_at, PAIR_FT * upf, |_, _| true);
            let paired_design: BTreeSet<usize> = pairs.iter().filter_map(|(_, j)| design.get(*j).copied()).collect();
            let mut by_shop: BTreeMap<usize, usize> = pairs.iter().filter_map(|(i, j)| design.get(*j).map(|d| (*i, *d))).collect();
            let mut added: Vec<ReadDevice> = Vec::new();
            for (i, (a, at)) in plan.appliances.iter().zip(&shop_at).enumerate() {
                let row = a.row.and_then(|r| shop.legend.get(r));
                if let Some(r) = a.row {
                    *placed_by_row.entry(r).or_default() += 1;
                }
                let tag = row.and_then(LegendRow::appliance).unwrap_or("STROBE");
                let facts = FireAlarmFacts {
                    address: a.address.clone(),
                    circuit: a.circuit.clone(),
                    candela: a.candela,
                    mount: row.and_then(LegendRow::mount).unwrap_or_default().to_string(),
                    model: row.map(|r| r.model.clone()).unwrap_or_default(),
                    weatherproof: a.weatherproof,
                    source: format!("{} ({})", shop.source(plan.page), plan.title),
                    row: row.map(|r| r.description.clone()).unwrap_or_default(),
                    row_basis: a.row_basis.clone(),
                    design: String::new(),
                    loop_device: false,
                    kind: Kind::default(),
                };
                let kind_source = format!(
                    "{} device legend: {}",
                    shop.source(shop.legend_page.unwrap_or(plan.page)),
                    row.map_or("(no legend row)", |r| r.description.as_str())
                );
                let ifc = row.and_then(|r| super::guided::legend_kind(&r.description)).map(|k| k.1).unwrap_or("IfcAlarm");
                match by_shop.remove(&i).and_then(|d| devices.get_mut(d)) {
                    Some(dv) => {
                        let was = Vec2::new(dv.at[0], dv.at[1]);
                        let moved = was.dist(*at) / upf;
                        let mut facts = facts;
                        facts.design = format!(
                            "the design plan's {} ({}{}) at [{:.1}, {:.1}] ft, {moved:.1} ft away",
                            dv.tag,
                            if dv.sheet.is_empty() { "?" } else { &dv.sheet },
                            if dv.kind_source.is_empty() { String::new() } else { format!("; {}", dv.kind_source) },
                            was.x / upf,
                            was.y / upf
                        );
                        if moved > 0.05 {
                            dv.drawn_at = Some([was.x, was.y]);
                            dv.moved = format!("at its appliance {} on the approved fire alarm shop drawing ({})", a.address, facts.source);
                        }
                        dv.at = [at.x, at.y];
                        dv.tag = tag.to_string();
                        dv.kind = Kind::FireAlarmDeviceWords;
                        dv.kind_source = kind_source;
                        dv.ifc_class = ifc.to_string();
                        dv.circuit = a.circuit.clone();
                        dv.aff_in = None;
                        dv.fire_alarm = Some(facts);
                        out.superseded += 1;
                    }
                    None => {
                        added.push(ReadDevice {
                            tag: tag.to_string(),
                            at: [at.x, at.y],
                            sheet: shop.source(plan.page),
                            level: level.clone(),
                            circuit: a.circuit.clone(),
                            kind: Kind::FireAlarmDeviceWords,
                            kind_source,
                            ifc_class: ifc.to_string(),
                            fire_alarm: Some(facts),
                            ..Default::default()
                        });
                        out.added += 1;
                    }
                }
                *out.by_kind.entry(tag.to_string()).or_default() += 1;
            }
            // The design's devices the shop drawing shows nothing near: left out, for review.
            let gone: BTreeSet<usize> = design.iter().copied().filter(|i| !paired_design.contains(i)).collect();
            for i in &gone {
                if let Some(dv) = devices.get(*i) {
                    out.left_out.push((
                        dv.handle.clone(),
                        format!(
                            "the design plan's {} on {} at [{:.1}, {:.1}] ft: the approved fire alarm shop drawing ({label}) supersedes the design's notification devices on level {level} and shows none within {PAIR_FT} ft; left out, to be reviewed",
                            dv.tag,
                            if dv.sheet.is_empty() { "?" } else { &dv.sheet },
                            dv.at[0] / upf,
                            dv.at[1] / upf
                        ),
                    ));
                }
            }
            let mut k = 0usize;
            devices.retain(|_| {
                let keep = !gone.contains(&k);
                k += 1;
                keep
            });
            devices.extend(added);
            lay_devices(shop, plan, &label, &fit, &level, devices, upf, &mut placed_by_row, &mut out);
        }
        if covered.is_empty() {
            continue;
        }
        // The legend's quantities against what its plans placed (every row a device kind,
        // Q6691); a counted kind its plans draw none of against the design plans' on every level.
        for (i, r) in shop.legend.iter().enumerate() {
            let Some(qty) = r.qty else { continue };
            let n = placed_by_row.get(&i).copied().unwrap_or(0);
            let counted = super::guided::legend_kind(&r.description)
                .map(|k| k.0)
                .filter(|k| cadaddy_mepfix::wordrules::words("fire_alarm.counted_kinds").contains(k));
            let Some(kind) = counted.filter(|_| n == 0 && r.appliance().is_none()) else {
                if n != qty as usize {
                    out.quantities.push(format!("{}: the legend lists {qty}, its plans show {n}", r.description));
                }
                continue;
            };
            let n = devices
                .iter()
                .filter(|dv| {
                    dv.fire_alarm.is_none()
                        && super::guided::legend_kind(&format!("{} {} {}", dv.tag, dv.kind, dv.kind_source)).is_some_and(|(k, _)| k == kind)
                })
                .count();
            if n != qty as usize {
                out.quantities.push(format!("{}: the legend lists {qty}, the design plans show {n}", r.description));
            }
        }
        // The riser's loop addresses against the plans' (they must agree), and the addresses
        // printed with no symbol by them.
        let on_plans: BTreeSet<String> =
            shop.plans.iter().flat_map(|p| p.devices.iter()).filter_map(|d| loop_parts(&d.address).map(|p| p.1)).collect();
        if !shop.riser_loop.is_empty() {
            let only_riser: Vec<&String> = shop.riser_loop.iter().filter(|a| !on_plans.contains(*a)).collect();
            let only_plans: Vec<&String> = on_plans.iter().filter(|a| !shop.riser_loop.contains(*a)).collect();
            let list = |v: &[&String]| v.iter().take(12).map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
            if !only_riser.is_empty() {
                out.quantities.push(format!("the riser lists {} loop addresses no plan shows a device at: {}", only_riser.len(), list(&only_riser)));
            }
            if !only_plans.is_empty() {
                out.quantities.push(format!("the plans show {} loop addresses the riser doesn't list: {}", only_plans.len(), list(&only_plans)));
            }
        }
        let unplaced: Vec<String> = shop.plans.iter().flat_map(|p| p.unplaced.iter().map(move |a| format!("{a} (p{})", p.page))).collect();
        if !unplaced.is_empty() {
            out.quantities.push(format!(
                "{} loop addresses are printed with no symbol by them: {}",
                unplaced.len(),
                unplaced.iter().take(12).cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    out
}

/// The shop drawing's other devices on a plan laid onto `level` by `fit` (Q6691): each takes the
/// place of the design's fire alarm device near it (its kind first, then any within a
/// detector's reach, then equipment of its kind farther off), retyping it when the legend says
/// it is another device; the rest are added from the shop drawing. Every one carries its address,
/// its loop (the signalling line circuit its address names), the legend's model, mounting and
/// height, and the shop drawing as its source.
#[allow(clippy::too_many_arguments)]
fn lay_devices(
    shop: &FaShop,
    plan: &ShopPlan,
    label: &str,
    fit: &Fit,
    level: &str,
    devices: &mut Vec<ReadDevice>,
    upf: f64,
    placed_by_row: &mut BTreeMap<usize, usize>,
    out: &mut Applied,
) {
    let source = format!("{} ({})", shop.source(plan.page), plan.title);
    let row_of = |d: &ShopDevice| d.row.and_then(|r| shop.legend.get(r));
    let shop_at: Vec<Vec2> = plan.devices.iter().map(|d| fit.apply(d.at)).collect();
    let shop_kinds: Vec<Option<&str>> = plan.devices.iter().map(|d| row_of(d).and_then(LegendRow::kind).map(|k| k.0)).collect();
    let cands: Vec<usize> = devices.iter().enumerate().filter(|(_, dv)| dv.level == level && fire_alarm_design(dv)).map(|(i, _)| i).collect();
    let cand_at: Vec<Vec2> = cands.iter().filter_map(|i| devices.get(*i)).map(|dv| Vec2::new(dv.at[0], dv.at[1])).collect();
    let cand_kind: Vec<Option<&'static str>> = cands
        .iter()
        .filter_map(|i| devices.get(*i))
        .map(|dv| shop_kind(&dv.kind_source).or_else(|| super::guided::legend_kind(&dv.kind_source)).map(|k| k.0))
        .collect();
    let cand_tag: Vec<String> = cands.iter().filter_map(|i| devices.get(*i)).map(|dv| dv.tag.trim().to_ascii_uppercase()).collect();
    // The same device: of one kind as read, or marked with the shop symbol's letters.
    let same = |i: usize, j: usize| {
        let kinds = shop_kinds.get(i).copied().flatten().zip(cand_kind.get(j).copied().flatten()).is_some_and(|(a, b)| a == b);
        let letters =
            plan.devices.get(i).is_some_and(|d| !d.letters.is_empty() && cand_tag.get(j).is_some_and(|t| t.eq_ignore_ascii_case(&d.letters)));
        kinds || letters
    };
    let equipment = cadaddy_mepfix::wordrules::words("fire_alarm.equipment_kinds");
    let mut by_shop: BTreeMap<usize, usize> = BTreeMap::new();
    let passes: [(f64, u8); 4] = [(INIT_PAIR_FT, 0), (PAIR_FT, 0), (INIT_PAIR_FT, 1), (EQUIP_PAIR_FT, 2)];
    for (reach, how) in passes {
        let used: BTreeSet<usize> = by_shop.values().copied().collect();
        let pairs = super::archauthority::pair(&shop_at, &cand_at, reach * upf, |i, j| {
            !by_shop.contains_key(&i)
                && !used.contains(&j)
                && match how {
                    0 => same(i, j),
                    1 => true,
                    _ => same(i, j) && shop_kinds.get(i).copied().flatten().is_some_and(|k| equipment.contains(&k)),
                }
        });
        by_shop.extend(pairs);
    }
    let paired: BTreeSet<usize> = by_shop.values().copied().collect();
    let mut added: Vec<ReadDevice> = Vec::new();
    for (i, (d, at)) in plan.devices.iter().zip(&shop_at).enumerate() {
        let row = row_of(d);
        if let Some(r) = d.row {
            *placed_by_row.entry(r).or_default() += 1;
        }
        let kind = row.and_then(LegendRow::kind);
        let tag = if !d.letters.is_empty() { d.letters.clone() } else { row.map_or_else(|| ADDRESSABLE.to_string(), LegendRow::mark) };
        let aff = row.and_then(LegendRow::aff_in);
        let mount =
            row.and_then(LegendRow::mount).map(str::to_string).unwrap_or_else(|| if aff.is_some() { "wall".to_string() } else { String::new() });
        let facts = FireAlarmFacts {
            address: d.address.clone(),
            circuit: d.circuit.clone(),
            loop_device: !d.address.is_empty(),
            mount,
            model: row.map(|r| r.model.clone()).unwrap_or_default(),
            weatherproof: row.is_some_and(LegendRow::outdoor),
            source: source.clone(),
            row: row.map(|r| r.description.clone()).unwrap_or_default(),
            row_basis: d.row_basis.clone(),
            kind: kind.map(|k| Kind::parse(k.0)).unwrap_or_default(),
            ..Default::default()
        };
        let kind_source = format!(
            "{} device legend: {}",
            shop.source(shop.legend_page.unwrap_or(plan.page)),
            row.map_or("(no legend row: its symbol matched none)", |r| r.description.as_str())
        );
        let ifc = kind.map_or("IfcAlarm", |k| k.1);
        match by_shop.get(&i).and_then(|j| cands.get(*j)).and_then(|c| devices.get_mut(*c)) {
            Some(dv) => {
                let was = Vec2::new(dv.at[0], dv.at[1]);
                let moved = was.dist(*at) / upf;
                let design_kind = shop_kind(&dv.kind_source).or_else(|| super::guided::legend_kind(&dv.kind_source)).map(|k| k.0);
                // Retyped: the legend names another device than the design read (a mark the
                // shop symbol's letters print is the same device).
                let same_mark = !d.letters.is_empty() && d.letters.eq_ignore_ascii_case(dv.tag.trim());
                let retype = row.is_some() && kind.map(|k| k.0) != design_kind && !same_mark;
                let mut facts = facts;
                facts.design = format!(
                    "the design plan's {} ({}{}) at [{:.1}, {:.1}] ft, {moved:.1} ft away{}",
                    dv.tag,
                    if dv.sheet.is_empty() { "?" } else { &dv.sheet },
                    if dv.kind_source.is_empty() { String::new() } else { format!("; {}", dv.kind_source) },
                    was.x / upf,
                    was.y / upf,
                    if retype { format!("; the shop drawing's legend says the device there is {}", facts.row) } else { String::new() }
                );
                if moved > 0.05 {
                    dv.drawn_at = Some([was.x, was.y]);
                    dv.moved = format!(
                        "at its symbol {} on the approved fire alarm shop drawing ({source})",
                        if d.address.is_empty() { tag.as_str() } else { d.address.as_str() }
                    );
                }
                if retype {
                    out.retyped.push(format!("{} → {} ({label})", dv.tag, facts.row));
                }
                dv.at = [at.x, at.y];
                if row.is_some() {
                    dv.tag = tag.clone();
                    dv.kind_source = kind_source;
                    dv.ifc_class = ifc.to_string();
                    dv.aff_in = if aff.is_some() || retype { aff } else { dv.aff_in };
                }
                dv.kind = Kind::FireAlarmDeviceWords;
                // Its circuit: the loop its address names, not the design's.
                if !d.circuit.is_empty() {
                    dv.circuit = d.circuit.clone();
                }
                dv.fire_alarm = Some(facts);
                out.devices_superseded += 1;
                if !d.address.is_empty() {
                    out.addressed += 1;
                }
            }
            None => {
                added.push(ReadDevice {
                    tag: tag.clone(),
                    at: [at.x, at.y],
                    sheet: shop.source(plan.page),
                    level: level.to_string(),
                    circuit: d.circuit.clone(),
                    kind: Kind::FireAlarmDeviceWords,
                    kind_source,
                    ifc_class: ifc.to_string(),
                    aff_in: aff,
                    fire_alarm: Some(facts),
                    ..Default::default()
                });
                out.devices_added += 1;
                out.initiating_unmatched += 1;
            }
        }
        *out.by_kind.entry(tag).or_default() += 1;
    }
    // The design's fire alarm devices the shop drawing shows nothing near: kept, for review.
    for (j, c) in cands.iter().enumerate() {
        if paired.contains(&j) {
            continue;
        }
        if let Some(dv) = devices.get(*c)
            && out.design_kept.len() < MAX_ROOMS
        {
            out.design_kept.push(format!(
                "the design plan's {} on {} at [{:.1}, {:.1}] ft ({label}: no shop drawing device within {PAIR_FT} ft)",
                dv.tag,
                if dv.sheet.is_empty() { "?" } else { &dv.sheet },
                dv.at[0] / upf,
                dv.at[1] / upf
            ));
        }
    }
    devices.extend(added);
}

/// The fire alarm panels the documents' words placed (`placed`: their tags) go where an
/// approved shop drawing draws a device of their kind (`fa_device_kind`; Q6691): the one on their
/// level, else the only one in the building. Their words' place is kept beside; the shop
/// drawing's device element is the panel, so it goes. Said per panel moved.
pub(crate) fn panels_to_shop_spots(sp: &mut cadaddy_walk3d::BuildingSpec, placed: &[String]) -> Vec<String> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut said = Vec::new();
    let mut gone: BTreeSet<String> = BTreeSet::new();
    let drawn: Vec<(String, String, String, [f64; 2], String)> = sp
        .tags
        .iter()
        .filter_map(|t| {
            let kind = t.fields.get("fa_device_kind")?.value.clone();
            let source = t.fields.get("shop_drawing").map(|f| f.value.clone()).unwrap_or_default();
            Some((t.id.clone(), kind, t.level.clone(), t.at_ft, source))
        })
        .collect();
    for e in sp.mep.equipment.iter_mut().filter(|e| placed.iter().any(|t| t.eq_ignore_ascii_case(&e.tag))) {
        let want = if e.kind == "annunciator" { "fa_annunciator" } else { "fire_alarm_panel" };
        let of_kind: Vec<&(String, String, String, [f64; 2], String)> = drawn.iter().filter(|d| d.1 == want && !gone.contains(&d.0)).collect();
        let here: Vec<&&(String, String, String, [f64; 2], String)> = of_kind.iter().filter(|d| d.2 == e.level).collect();
        let pick = match (here.as_slice(), of_kind.as_slice()) {
            ([one], _) => Some(**one),
            ([], [one]) => Some(*one),
            _ => None,
        };
        let Some((id, _, level, at, source)) = pick else { continue };
        let (w, d) = (e.max[0] - e.min[0], e.max[1] - e.min[1]);
        let was = [(e.min[0] + e.max[0]) / 2.0 / upf, (e.min[1] + e.max[1]) / 2.0 / upf];
        let c = [at[0] * upf, at[1] * upf];
        e.min = [c[0] - w / 2.0, c[1] - d / 2.0];
        e.max = [c[0] + w / 2.0, c[1] + d / 2.0];
        if let Some(p) = e.properties.get("PLACEMENT").cloned() {
            e.properties.insert("DESIGN_PLACEMENT".to_string(), format!("{p} at [{:.1}, {:.1}] ft on {}", was[0], was[1], e.level));
        }
        e.properties.insert("PLACEMENT".to_string(), format!("drawn: where the approved fire alarm shop drawing draws it ({source})"));
        e.sources.insert("position".to_string(), source.clone());
        e.sources.insert("status".to_string(), "drawn".to_string());
        let moved = ((was[0] - at[0]).powi(2) + (was[1] - at[1]).powi(2)).sqrt();
        said.push(format!("{} moved {moved:.1} ft to [{:.1}, {:.1}] ft on {level} ({source})", e.tag, at[0], at[1]));
        e.level = level.clone();
        gone.insert(id.clone());
    }
    sp.tags.retain(|t| !gone.contains(&t.id));
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_doc::{Circle, Entity, Line, Text};
    use cadaddy_geom::Vec3;

    fn push(d: &mut Drawing, k: EntityKind) {
        let h = cadaddy_doc::Handle(d.handseed.max(0x100));
        d.handseed = h.0 + 1;
        d.model.push(Entity::new(h, k));
    }
    fn text(d: &mut Drawing, at: [f64; 2], h: f64, v: &str) {
        push(
            d,
            EntityKind::Text(Text {
                insert: Vec3::new(at[0], at[1], 0.0),
                align_pt: None,
                height: h,
                value: v.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: Default::default(),
                valign: Default::default(),
            }),
        );
    }
    fn line(d: &mut Drawing, a: [f64; 2], b: [f64; 2]) {
        push(d, EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
    }
    fn circle(d: &mut Drawing, c: [f64; 2], r: f64) {
        push(d, EntityKind::Circle(Circle { center: Vec3::new(c[0], c[1], 0.0), radius: r }));
    }
    /// A made-up strobe: a circle with an X in it.
    fn strobe(d: &mut Drawing, c: [f64; 2], r: f64) {
        circle(d, c, r);
        let k = r * std::f64::consts::FRAC_1_SQRT_2;
        line(d, [c[0] - k, c[1] - k], [c[0] + k, c[1] + k]);
        line(d, [c[0] - k, c[1] + k], [c[0] + k, c[1] - k]);
    }
    /// A made-up horn/strobe: the strobe with a horn's box to its left.
    fn horn_strobe(d: &mut Drawing, c: [f64; 2], r: f64) {
        strobe(d, c, r);
        let x = c[0] - r;
        line(d, [x, c[1] - 0.5 * r], [x - r, c[1] - 0.5 * r]);
        line(d, [x - r, c[1] - 0.5 * r], [x - r, c[1] + 0.5 * r]);
        line(d, [x - r, c[1] + 0.5 * r], [x, c[1] + 0.5 * r]);
    }

    /// The legend page: SYMBOL | QTY | DESCRIPTION | MODEL # | MOUNTING, three appliance rows
    /// and a pull station's.
    fn legend_page() -> Drawing {
        let mut d = Drawing::new_imperial();
        let h = 0.1;
        for (x, w) in [(1.0, "SYMBOL"), (2.0, "QTY"), (3.0, "DESCRIPTION"), (6.0, "MODEL #"), (8.0, "MOUNTING")] {
            text(&mut d, [x, 20.0], h, w);
        }
        let rows: [(&str, &str, &str, &str); 4] = [
            ("4", "ACME CEILING MOUNT STROBE", "ZX-1", "CENTER OF TILE"),
            ("1", "ACME CEILING MOUNT HORN STROBE", "ZX-2", "CENTER OF TILE"),
            ("1", "ACME OUTDOOR WALL MOUNT STROBE", "ZX-3", "80\" AFF"),
            ("2", "ACME DUAL ACTION PULL STATION", "ZP-1", "48\" AFF"),
        ];
        for (i, (q, desc, model, mount)) in rows.iter().enumerate() {
            let y = 19.4 - 0.6 * i as f64;
            text(&mut d, [2.0, y], h, q);
            text(&mut d, [3.0, y + 0.08], h, desc);
            text(&mut d, [6.0, y], h, model);
            text(&mut d, [8.0, y], h, mount);
            let c = [1.2, y + 0.05];
            match i {
                0 => strobe(&mut d, c, 0.12),
                1 => horn_strobe(&mut d, c, 0.12),
                2 => {
                    strobe(&mut d, c, 0.12);
                    text(&mut d, [0.8, y + 0.15], 0.06, "WP");
                }
                _ => {
                    line(&mut d, [c[0] - 0.1, c[1] - 0.1], [c[0] + 0.1, c[1] - 0.1]);
                    line(&mut d, [c[0] - 0.1, c[1] - 0.1], [c[0], c[1] + 0.1]);
                }
            }
        }
        d
    }

    /// A plan page at 1/8" = 1': room numbers R-11..R-14 and five appliances.
    fn plan_page() -> Drawing {
        let mut d = Drawing::new_imperial();
        text(&mut d, [10.0, 22.0], 0.3, "1st Fl. FA Plan");
        text(&mut d, [10.0, 21.6], 0.2, "Scale: 1/8\" = 1'");
        // The plan's outline (its view region).
        for (a, b) in [([2.0, 4.0], [30.0, 4.0]), ([30.0, 4.0], [30.0, 20.0]), ([30.0, 20.0], [2.0, 20.0]), ([2.0, 20.0], [2.0, 4.0])] {
            line(&mut d, a, b);
        }
        for (i, n) in ["R-11", "R-12", "R-13", "R-14"].iter().enumerate() {
            text(&mut d, [4.0 + 6.0 * i as f64, 8.0], 0.1, n);
        }
        let appliances: [([f64; 2], &str, &str, u8); 5] = [
            ([4.5, 12.0], "BP7.N1.01", "15cd", 0),
            ([10.5, 12.0], "BP7.N1.02", "15cd", 0),
            ([16.5, 12.0], "BP7.N1.03", "75cd", 1),
            ([22.5, 12.0], "BP7.N2.01", "177cd", 0),
            ([28.5, 12.0], "BP7.N2.02", "30cd", 2),
        ];
        // A detector in room R-12 with its loop address.
        circle(&mut d, [8.0, 14.0], 0.12);
        text(&mut d, [8.2, 14.0], 0.1, "L7.42");
        for (c, addr, cd, kind) in appliances {
            match kind {
                1 => horn_strobe(&mut d, c, 0.12),
                _ => strobe(&mut d, c, 0.12),
            }
            if kind == 2 {
                text(&mut d, [c[0] - 0.35, c[1] + 0.1], 0.06, "WP");
            }
            text(&mut d, [c[0] + 0.25, c[1] + 0.05], 0.1, addr);
            text(&mut d, [c[0] + 0.25, c[1] - 0.12], 0.1, cd);
        }
        d
    }

    #[test]
    fn addresses_and_candelas_are_read_in_the_shop_drawings_format() {
        assert_eq!(address_of("BP7.N1.03"), Some(("BP7.N1.03".to_string(), "BP7.N1".to_string())));
        assert_eq!(address_of("CP.I/O2.04"), Some(("CP.I/O2.04".to_string(), "CP.I/O2".to_string())));
        assert_eq!(address_of("L7.42"), None, "an initiating device's loop address has two parts");
        assert_eq!(address_of("1.2.3"), None);
        assert_eq!(candela_of("15cd"), Some(15));
        assert_eq!(candela_of("177CD"), Some(177));
        assert_eq!(candela_of("cd"), None);
        assert_eq!(level_of_title("1st Fl. FA Plan").as_deref(), Some("1"));
        assert_eq!(level_of_title("Third Floor Fire Alarm Plan").as_deref(), Some("3"));
        assert!(same_level("Level 2", "2") && !same_level("Level 12", "2"));
    }

    #[test]
    fn the_legend_rows_and_each_appliance_by_its_symbol_are_read() {
        let shop = read_pages("Sample FA Shop.pdf", &[(3, legend_page()), (4, plan_page())]).unwrap_or_else(|| panic!("a shop drawing"));
        assert_eq!(shop.legend.len(), 4, "{:#?}", shop.legend);
        let first = shop.legend.first().unwrap_or_else(|| panic!("a row"));
        assert_eq!((first.qty, first.appliance(), first.mount(), first.model.as_str()), (Some(4), Some("STROBE"), Some("ceiling"), "ZX-1"));
        assert_eq!(shop.legend.get(1).and_then(LegendRow::appliance), Some("HORN/STROBE"));
        assert!(shop.legend.get(2).is_some_and(|r| r.outdoor() && r.mount() == Some("wall")));
        assert_eq!(shop.legend.get(3).and_then(LegendRow::appliance), None, "a pull station is no appliance");
        assert_eq!(shop.plans.len(), 1);
        let plan = shop.plans.first().unwrap_or_else(|| panic!("a plan"));
        assert_eq!((plan.level.as_str(), plan.appliances.len(), plan.rooms.len()), ("1", 5, 4), "{plan:#?}");
        let by: BTreeMap<&str, (Option<u32>, Option<usize>, bool)> =
            plan.appliances.iter().map(|a| (a.address.as_str(), (a.candela, a.row, a.weatherproof))).collect();
        assert_eq!(by.get("BP7.N1.01"), Some(&(Some(15), Some(0), false)));
        assert_eq!(by.get("BP7.N1.03"), Some(&(Some(75), Some(1), false)), "the horn/strobe by its symbol");
        assert_eq!(by.get("BP7.N2.01"), Some(&(Some(177), Some(0), false)));
        assert_eq!(by.get("BP7.N2.02").map(|v| v.2), Some(true), "the WP mark by it");
        // Each at its symbol, not its label.
        let a = plan.appliances.iter().find(|a| a.address == "BP7.N1.01").unwrap_or_else(|| panic!("BP7.N1.01"));
        assert!(a.at.dist(Vec2::new(4.5, 12.0)) < 0.05, "{a:?}");
    }

    /// The finding's case (Q6495): an electrical plan with two wall horn/strobes and a shop
    /// drawing with five ceiling strobes labelled with their circuits and candela. Before the shop
    /// drawings were read, the model kept the two design devices, no candela, no circuit.
    #[test]
    fn the_shop_drawings_appliances_supersede_the_design_symbols_with_candela_and_circuit() {
        let shop = read_pages("Sample FA Shop.pdf", &[(3, legend_page()), (4, plan_page())]).unwrap_or_else(|| panic!("a shop drawing"));
        // The model's plan in inches, 1/8" = 1': a sheet inch is 96 model inches, the plan sits
        // elsewhere and is turned a quarter.
        let to_model = |p: Vec2| Vec2::new(5000.0 - 96.0 * p.y, 200.0 + 96.0 * p.x);
        let rooms: Vec<ModelRoom> = ["R-11", "R-12", "R-13", "R-14"]
            .iter()
            .enumerate()
            .map(|(i, n)| ModelRoom { number: n.to_string(), level: "Level 1".into(), at: to_model(Vec2::new(4.09 + 6.0 * i as f64, 8.05)) })
            .chain(std::iter::once(ModelRoom { number: "R-21".into(), level: "Level 2".into(), at: Vec2::new(0.0, 0.0) }))
            .collect();
        let design = |tag: &str, p: Vec2, h: &str| ReadDevice {
            tag: tag.into(),
            at: [p.x, p.y],
            sheet: "E-901".into(),
            level: "Level 1".into(),
            handle: h.into(),
            kind: "fire alarm device".into(),
            kind_source: "E-901 legend: COMBINATION HORN & STROBE".into(),
            aff_in: Some(80.0),
            ..Default::default()
        };
        let mut devices = vec![
            // Near the first appliance (3 ft off), and one in a corridor the shop drawing has nothing near.
            design("HORN/STROBE", to_model(Vec2::new(4.5, 12.0)) + Vec2::new(36.0, 0.0), "A1"),
            design("HORN/STROBE", to_model(Vec2::new(16.0, 18.0)), "A2"),
            // A detector 2 ft from the shop drawing's, and one the shop drawing has nothing near.
            ReadDevice { kind_source: String::new(), ..design("SR", to_model(Vec2::new(8.0, 14.0)) + Vec2::new(0.0, 24.0), "D1") },
            ReadDevice { kind_source: String::new(), ..design("SR", to_model(Vec2::new(26.0, 6.0)), "D2") },
            // A receptacle is no appliance: untouched.
            ReadDevice { tag: "R".into(), at: [10.0, 10.0], level: "Level 1".into(), kind: "receptacle".into(), ..Default::default() },
        ];
        let done = apply(std::slice::from_ref(&shop), &rooms, &mut devices, 12.0);
        assert_eq!((done.superseded, done.added, done.left_out.len()), (1, 4, 1), "{done:#?}");
        assert_eq!(done.left_out.first().map(|l| l.0.as_str()), Some("A2"));
        let fa: Vec<&ReadDevice> = devices.iter().filter(|d| d.fire_alarm.as_ref().is_some_and(|f| !f.loop_device)).collect();
        assert_eq!(fa.len(), 5);
        assert!(devices.iter().any(|d| d.tag == "R"), "the receptacle stays");
        let get =
            |addr: &str| fa.iter().find(|d| d.fire_alarm.as_ref().is_some_and(|f| f.address == addr)).copied().unwrap_or_else(|| panic!("{addr}"));
        // The design device took the first appliance's place: its design spot and kind kept beside.
        let first = get("BP7.N1.01");
        assert_eq!(first.handle, "A1");
        assert_eq!((first.tag.as_str(), first.circuit.as_str(), first.aff_in), ("STROBE", "BP7.N1", None));
        let f = first.fire_alarm.as_ref().unwrap_or_else(|| panic!("facts"));
        assert_eq!((f.candela, f.mount.as_str(), f.model.as_str()), (Some(15), "ceiling", "ZX-1"));
        assert!(f.design.contains("HORN/STROBE") && f.design.contains("3.0 ft away"), "{f:?}");
        assert!(first.drawn_at.is_some() && first.moved.contains("BP7.N1.01"));
        assert!(to_model(Vec2::new(4.5, 12.0)).dist(Vec2::new(first.at[0], first.at[1])) < 6.0, "{:?}", first.at);
        let hs = get("BP7.N1.03");
        assert_eq!((hs.tag.as_str(), hs.level.as_str()), ("HORN/STROBE", "Level 1"));
        assert_eq!(get("BP7.N2.01").fire_alarm.as_ref().and_then(|f| f.candela), Some(177));
        let wp = get("BP7.N2.02").fire_alarm.as_ref().unwrap_or_else(|| panic!("facts"));
        assert!(wp.weatherproof && wp.mount == "wall", "{wp:?}");
        // The detector took its loop address and spot; the other kept its own.
        assert_eq!((done.addressed, done.initiating_unmatched), (1, 0), "{done:#?}");
        let d1 = devices.iter().find(|d| d.handle == "D1").and_then(|d| d.fire_alarm.as_ref()).unwrap_or_else(|| panic!("D1 addressed"));
        assert_eq!((d1.address.as_str(), d1.circuit.as_str(), d1.loop_device, d1.candela), ("L7.42", "L7", true, None));
        assert!(d1.design.contains("SR") && d1.design.contains("ft away"), "{d1:?}");
        let moved = devices
            .iter()
            .find(|d| d.handle == "D1")
            .and_then(|d| d.drawn_at.map(|w| Vec2::new(w[0], w[1]).dist(Vec2::new(d.at[0], d.at[1])) / 12.0));
        assert!(moved.is_some_and(|m| (m - 2.0).abs() < 0.5), "{moved:?}");
        assert!(devices.iter().find(|d| d.handle == "D2").is_some_and(|d| d.fire_alarm.is_none()));
        // The legend's quantities checked: 4 ceiling strobes listed, 3 on the plan.
        assert!(
            done.quantities.iter().any(|q| q.contains("CEILING MOUNT STROBE") && q.contains("lists 4") && q.contains("show 3")),
            "{:?}",
            done.quantities
        );
    }

    /// A plan whose title is drawn as shapes (no text), a detector with its loop address beside
    /// each appliance, and a riser page listing every appliance: the plan is found by its block
    /// of linework, its level by its room numbers; each label takes its own symbol; the riser is
    /// no plan.
    #[test]
    fn an_untitled_plans_level_comes_from_its_room_numbers_and_a_riser_is_no_plan() {
        let mut plan = Drawing::new_imperial();
        for (a, b) in [([2.0, 4.0], [30.0, 4.0]), ([30.0, 4.0], [30.0, 20.0]), ([30.0, 20.0], [2.0, 20.0]), ([2.0, 20.0], [2.0, 4.0])] {
            line(&mut plan, a, b);
        }
        // Its rooms' walls (the outline alone spans the page, a border to the region finder).
        // (drawn in short pieces, as a plan's walls are).
        for k in 0..5 {
            let x = 3.0 + 6.0 * k as f64;
            for j in 0..10 {
                line(&mut plan, [x, 6.0 + j as f64], [x, 7.0 + j as f64]);
            }
        }
        for j in 0..24 {
            for y in [6.0, 16.0] {
                line(&mut plan, [3.0 + j as f64, y], [4.0 + j as f64, y]);
            }
        }
        for (i, n) in ["R-21", "R-22", "R-23", "R-24"].iter().enumerate() {
            text(&mut plan, [4.0 + 6.0 * i as f64, 8.0], 0.1, n);
        }
        let mut riser = Drawing::new_imperial();
        for (i, (addr, cd)) in [("BP8.N1.01", "15cd"), ("BP8.N1.02", "30cd")].iter().enumerate() {
            let c = [6.0 + 8.0 * i as f64, 12.0];
            // The appliance, and a detector beside it with its loop address on its far side.
            circle(&mut plan, c, 0.12);
            circle(&mut plan, [c[0] - 0.4, c[1]], 0.12);
            text(&mut plan, [c[0] - 0.95, c[1] - 0.05], 0.1, &format!("L7.{}", 10 + i));
            text(&mut plan, [c[0] + 0.25, c[1] + 0.05], 0.1, addr);
            text(&mut plan, [c[0] + 0.25, c[1] - 0.12], 0.1, cd);
            text(&mut riser, [3.0, 10.0 - i as f64], 0.1, addr);
            text(&mut riser, [3.0, 9.85 - i as f64], 0.1, cd);
        }
        // The riser's lines between its boxes.
        line(&mut riser, [0.0, 0.0], [20.0, 0.0]);
        line(&mut riser, [20.0, 0.0], [20.0, 14.0]);
        for k in 0..6 {
            let y = 8.0 + 0.4 * k as f64;
            line(&mut riser, [2.5, y], [5.0, y]);
            line(&mut riser, [2.5, y], [2.5, y + 0.3]);
        }
        let shop = read_pages("Sample FA Shop.pdf", &[(3, legend_page()), (4, plan), (5, riser)]).unwrap_or_else(|| panic!("a shop drawing"));
        assert_eq!(shop.plans.len(), 1, "the riser page is no plan: {:#?}", shop.plans);
        let p = shop.plans.first().unwrap_or_else(|| panic!("a plan"));
        assert_eq!((p.page, p.level.as_str(), p.appliances.len()), (4, "", 2));
        for a in &p.appliances {
            let want = if a.address.ends_with("01") { Vec2::new(6.0, 12.0) } else { Vec2::new(14.0, 12.0) };
            assert!(a.at.dist(want) < 0.01, "{} at its own symbol, not the detector's: {:?}", a.address, a.at);
        }
        let to_model = |p: Vec2| Vec2::new(96.0 * p.x, 96.0 * p.y);
        let rooms: Vec<ModelRoom> = ["R-11", "R-12", "R-13", "R-14", "R-21", "R-22", "R-23", "R-24"]
            .iter()
            .enumerate()
            .map(|(i, n)| ModelRoom {
                number: n.to_string(),
                level: if i < 4 { "Level 1".into() } else { "Level 2".into() },
                at: to_model(Vec2::new(4.09 + 6.0 * (i % 4) as f64, 8.05 + if i < 4 { 3.0 } else { 0.0 })),
            })
            .collect();
        let mut devices = Vec::new();
        let done = apply(std::slice::from_ref(&shop), &rooms, &mut devices, 12.0);
        assert_eq!(done.added, 2, "{done:#?}");
        assert!(done.plans.first().is_some_and(|p| p.contains("level Level 2") && p.contains("room numbers")), "{done:#?}");
        assert!(devices.iter().all(|d| d.level == "Level 2"));
    }

    #[test]
    fn a_plan_whose_room_numbers_dont_line_up_changes_nothing() {
        let shop = read_pages("Sample FA Shop.pdf", &[(3, legend_page()), (4, plan_page())]).unwrap_or_else(|| panic!("a shop drawing"));
        let rooms: Vec<ModelRoom> = ["R-11", "R-12", "R-13", "R-14"]
            .iter()
            .enumerate()
            .map(|(i, n)| ModelRoom { number: n.to_string(), level: "1".into(), at: Vec2::new(100.0 * (i % 2) as f64, 900.0 * i as f64 * i as f64) })
            .collect();
        let mut devices = vec![ReadDevice {
            tag: "STROBE".into(),
            level: "1".into(),
            kind: "fire alarm device".into(),
            kind_source: "E-901 legend: WALL STROBE".into(),
            ..Default::default()
        }];
        let done = apply(std::slice::from_ref(&shop), &rooms, &mut devices, 12.0);
        assert_eq!((done.plans.len(), done.not_fit.len(), devices.len()), (0, 1, 1), "{done:#?}");
        assert!(devices.iter().all(|d| d.fire_alarm.is_none()));
    }

    #[test]
    fn a_similarity_drops_the_pair_that_doesnt_agree() {
        let to = |p: Vec2| Vec2::new(10.0 + 2.0 * p.x, -3.0 + 2.0 * p.y);
        let mut plan: Vec<(String, Vec2)> = (0..5).map(|i| (format!("{i}"), Vec2::new(i as f64, (i * i) as f64))).collect();
        let mut model: BTreeMap<String, Vec2> = plan.iter().map(|(n, p)| (n.clone(), to(*p))).collect();
        model.insert("4".into(), Vec2::new(500.0, 500.0));
        plan.push(("4".into(), Vec2::new(9.0, 9.0)));
        let (fit, n, rms) = fit_rooms(&plan, &model, 1.0, 1.0).unwrap_or_else(|| panic!("a fit"));
        // The number printed twice is no pair; the rest agree.
        assert_eq!(n, 4);
        assert!(rms < 1e-6 && (fit.scale() - 2.0).abs() < 1e-9);
    }

    /// A closed square symbol as a polyline (`lines`: as four lines) with its letters in it.
    fn lettered_box(d: &mut Drawing, c: [f64; 2], half: f64, letters: &str, lines: bool) {
        let corners = [[c[0] - half, c[1] - half], [c[0] + half, c[1] - half], [c[0] + half, c[1] + half], [c[0] - half, c[1] + half]];
        if lines {
            for k in 0..4 {
                line(d, corners[k], corners[(k + 1) % 4]);
            }
        } else {
            push(
                d,
                EntityKind::LwPolyline(cadaddy_doc::LwPolyline {
                    vertices: corners.iter().map(|p| cadaddy_geom::PolyVertex { p: Vec2::new(p[0], p[1]), ..Default::default() }).collect(),
                    closed: true,
                    const_width: 0.0,
                    elevation: 0.0,
                    plinegen: false,
                }),
            );
        }
        lettered(d, c, letters);
    }
    /// Letters centred on a point (text height 0.1).
    fn lettered(d: &mut Drawing, c: [f64; 2], letters: &str) {
        if !letters.is_empty() {
            text(d, [c[0] - 0.03 * letters.chars().count() as f64, c[1] - 0.05], 0.1, letters);
        }
    }

    /// Q6691's legend: every device of the system, each with its symbol (a lettered box, a
    /// lettered ring, the strobe's ring with an X).
    fn system_legend_page() -> Drawing {
        let mut d = Drawing::new_imperial();
        let h = 0.1;
        for (x, w) in [(1.0, "SYMBOL"), (2.0, "QTY"), (3.0, "DESCRIPTION"), (6.0, "MODEL #"), (8.0, "MOUNTING")] {
            text(&mut d, [x, 20.0], h, w);
        }
        let rows: [(&str, &str, &str, &str, &str); 12] = [
            ("", "2", "ACME CEILING MOUNT STROBE", "ZX-1", "CENTER OF TILE"),
            ("DM", "2", "ACME DUAL MONITOR MODULE", "ZM-2", "ABOVE CEILING"),
            ("M", "1", "ACME MONITOR MODULE", "ZM-1", "ABOVE CEILING"),
            ("R", "2", "ACME RELAY MODULE", "ZR-1", "ABOVE CEILING"),
            ("MVR", "1", "ACME MULTI-VOLTAGE RELAY MODULE", "ZR-6", "ABOVE CEILING"),
            ("IM", "1", "ACME ISOLATOR MODULE", "ZI-1", "ABOVE CEILING"),
            ("RCS", "2", "ACME AREA OF REFUGE CALL STATION", "ZC-1", "48\" AFF"),
            ("PS1", "1", "ACME REMOTE NAC POWER SUPPLY", "ZP-8", "72\" AFF"),
            ("EOL", "2", "ACME END OF LINE RESISTOR", "ZE-1", "IN LAST DEVICE"),
            ("P", "2", "ACME DUAL ACTION PULL STATION", "ZP-1", "48\" AFF"),
            ("DH", "1", "ACME MAGNETIC DOOR HOLDER", "ZD-1", "WALL 80\" AFF"),
            ("S", "2", "ACME PHOTOELECTRIC SMOKE DETECTOR", "ZS-1", "CEILING"),
        ];
        for (i, (letters, q, desc, model, mount)) in rows.iter().enumerate() {
            let y = 19.4 - 0.6 * i as f64;
            text(&mut d, [2.0, y], h, q);
            text(&mut d, [3.0, y + 0.08], h, desc);
            text(&mut d, [6.0, y], h, model);
            text(&mut d, [8.0, y], h, mount);
            let c = [1.2, y + 0.05];
            match i {
                0 => strobe(&mut d, c, 0.12),
                10 | 11 => {
                    circle(&mut d, c, 0.14);
                    lettered(&mut d, c, letters);
                }
                _ => lettered_box(&mut d, c, 0.14, letters, true),
            }
        }
        d
    }

    /// One floor's shop plan: its rooms, its strobe and its devices (letters, the address
    /// printed beside it, or none, and where), boxes as polylines or as lines.
    fn system_plan_page(title: &str, rooms: &[&str], strobe_at: (&str, &str), devices: &[(&str, &str, [f64; 2])], lines: bool) -> Drawing {
        let mut d = Drawing::new_imperial();
        text(&mut d, [10.0, 22.0], 0.3, title);
        text(&mut d, [10.0, 21.6], 0.2, "Scale: 1/8\" = 1'");
        for (a, b) in [([2.0, 4.0], [30.0, 4.0]), ([30.0, 4.0], [30.0, 20.0]), ([30.0, 20.0], [2.0, 20.0]), ([2.0, 20.0], [2.0, 4.0])] {
            line(&mut d, a, b);
        }
        for (i, n) in rooms.iter().enumerate() {
            text(&mut d, [4.0 + 6.0 * i as f64, 8.0], 0.1, n);
        }
        strobe(&mut d, [4.5, 12.0], 0.12);
        text(&mut d, [4.75, 12.05], 0.1, strobe_at.0);
        text(&mut d, [4.75, 11.88], 0.1, strobe_at.1);
        for (letters, address, c) in devices {
            match *letters {
                "S" | "DH" => {
                    circle(&mut d, *c, 0.14);
                    lettered(&mut d, *c, letters);
                }
                // A pull station's letter and address printed as one text, the letter in its box.
                "P" => {
                    lettered_box(&mut d, *c, 0.14, "", lines);
                    text(&mut d, [c[0] - 0.03, c[1] - 0.05], 0.1, &format!("P {address}"));
                    continue;
                }
                _ => lettered_box(&mut d, *c, 0.14, letters, lines),
            }
            if !address.is_empty() {
                text(&mut d, [c[0] + 0.25, c[1] + 0.05], 0.1, address);
            }
        }
        d
    }

    fn system_shop() -> Vec<(u32, Drawing)> {
        let first: [(&str, &str, [f64; 2]); 12] = [
            ("DM", "L1.04.1/.2", [7.0, 12.0]),
            ("M", "L1.05", [9.0, 12.0]),
            ("R", "L1.06", [11.0, 12.0]),
            ("MVR", "L1.07", [13.0, 12.0]),
            ("IM", "L1.08", [15.0, 12.0]),
            ("RCS", "L1.09", [17.0, 12.0]),
            ("PS1", "", [19.0, 12.0]),
            ("EOL", "", [21.0, 12.0]),
            ("P", "L1.10", [23.0, 12.0]),
            ("DH", "", [25.0, 12.0]),
            ("S", "L1.12", [27.0, 12.0]),
            ("R", "L1.13", [27.0, 16.0]),
        ];
        let second: [(&str, &str, [f64; 2]); 5] = [
            ("DM", "L2.04.1/.2", [7.0, 12.0]),
            ("RCS", "L2.06", [17.0, 12.0]),
            ("EOL", "", [21.0, 12.0]),
            ("P", "L2.07", [23.0, 12.0]),
            ("S", "L2.08", [27.0, 12.0]),
        ];
        let mut riser = Drawing::new_imperial();
        let mut y = 18.0;
        for (addr, cd) in [("BP7.N1.01", "15cd"), ("BP7.N1.02", "15cd")] {
            text(&mut riser, [3.0, y], 0.1, addr);
            text(&mut riser, [4.2, y], 0.1, cd);
            y -= 0.4;
        }
        for (_, addr, _) in first.iter().chain(second.iter()).filter(|d| !d.1.is_empty()) {
            text(&mut riser, [3.0, y], 0.1, addr);
            y -= 0.4;
        }
        line(&mut riser, [0.0, 0.0], [20.0, 0.0]);
        line(&mut riser, [20.0, 0.0], [20.0, 20.0]);
        vec![
            (2, system_legend_page()),
            (4, system_plan_page("1st Fl. FA Plan", &["R-11", "R-12", "R-13", "R-14"], ("BP7.N1.01", "15cd"), &first, false)),
            (5, system_plan_page("2nd Fl. FA Plan", &["R-21", "R-22", "R-23", "R-24"], ("BP7.N1.02", "15cd"), &second, true)),
            (6, riser),
        ]
    }

    /// Q6691, the finding's case: a two-floor shop drawing whose legend lists modules, relays, an
    /// isolator, refuge call stations, a power supply, end-of-line resistors, pull stations, a
    /// door holder and detectors beside its strobes. Before the fix only the strobes were placed.
    /// Every legend row is placed as many times as its quantity, each at its symbol (not its
    /// text), with the legend's model and mounting height and its loop from its address; the
    /// design's detector drawn where the shop drawing shows a door holder is retyped.
    #[test]
    fn every_legend_device_of_the_shop_drawing_is_placed_with_its_address_loop_model_and_height() {
        let shop = read_pages("Sample FA Shop.pdf", &system_shop()).unwrap_or_else(|| panic!("a shop drawing"));
        let to_model = |p: [f64; 2]| Vec2::new(96.0 * p[0], 96.0 * p[1]);
        let rooms: Vec<ModelRoom> = ["R-11", "R-12", "R-13", "R-14", "R-21", "R-22", "R-23", "R-24"]
            .iter()
            .enumerate()
            .map(|(i, n)| ModelRoom {
                number: n.to_string(),
                level: if i < 4 { "Level 1".into() } else { "Level 2".into() },
                at: to_model([4.09 + 6.0 * (i % 4) as f64, 8.05]),
            })
            .collect();
        let design = |tag: &str, p: Vec2, h: &str, src: &str| ReadDevice {
            tag: tag.into(),
            at: [p.x, p.y],
            sheet: "E-901".into(),
            level: "Level 1".into(),
            handle: h.into(),
            kind: "fire alarm device".into(),
            kind_source: src.into(),
            circuit: "E-1".into(),
            ..Default::default()
        };
        let mut devices = vec![
            // The design plan read the door holder's symbol as a detector, 2 ft off.
            design("SD", to_model([25.0, 12.0]) + Vec2::new(24.0, 0.0), "X1", ""),
            // The design's pull station 3 ft from the shop drawing's.
            design("P", to_model([23.0, 12.0]) + Vec2::new(0.0, 36.0), "X2", "E-901 legend: MANUAL PULL STATION"),
        ];
        let done = apply(std::slice::from_ref(&shop), &rooms, &mut devices, 12.0);
        eprintln!(
            "read: {} plans, {} appliances, {} other devices; placed with shop facts: {}",
            shop.plans.len(),
            shop.appliances(),
            shop.plans.iter().map(|p| p.devices.len()).sum::<usize>(),
            devices.iter().filter(|d| d.fire_alarm.is_some()).count()
        );
        let mut by_row: BTreeMap<String, usize> = BTreeMap::new();
        for d in &devices {
            if let Some(f) = &d.fire_alarm {
                *by_row.entry(f.row.clone()).or_default() += 1;
            }
        }
        let want: BTreeMap<String, usize> = shop.legend.iter().filter_map(|r| r.qty.map(|q| (r.description.clone(), q as usize))).collect();
        assert_eq!(want.len(), 12, "{:#?}", shop.legend);
        assert_eq!(by_row, want, "per legend row: placed = the legend's quantity; {done:#?}");
        assert!(done.quantities.is_empty(), "the legend, the plans and the riser agree: {:?}", done.quantities);
        let by_address = |a: &str| {
            devices.iter().find(|d| d.fire_alarm.as_ref().is_some_and(|f| f.address == a)).unwrap_or_else(|| panic!("{a} placed: {devices:#?}"))
        };
        // Within half a foot: the plan lies on the model by its room numbers.
        let near = |d: &ReadDevice, p: [f64; 2]| Vec2::new(d.at[0], d.at[1]).dist(to_model(p)) < 6.0;
        // The dual monitor module: at its box, its two points' address, its loop, the legend's model.
        let dm = by_address("L1.04.1/.2");
        assert!(near(dm, [7.0, 12.0]), "{dm:?}");
        let f = dm.fire_alarm.as_ref().unwrap_or_else(|| panic!("facts"));
        assert_eq!((f.circuit.as_str(), dm.circuit.as_str(), f.model.as_str(), dm.level.as_str()), ("L1", "L1", "ZM-2", "Level 1"));
        // The pull station: the design's took the shop drawing's place, at its box (not the
        // middle of its "P L1.10" text), its loop from its address (not the design's circuit),
        // 48" from the legend.
        let p = devices.iter().find(|d| d.handle == "X2").unwrap_or_else(|| panic!("X2 kept"));
        assert_eq!(p.fire_alarm.as_ref().map(|f| f.address.as_str()), Some("L1.10"));
        assert!(near(p, [23.0, 12.0]), "at its symbol: {p:?}");
        assert_eq!((p.circuit.as_str(), p.aff_in), ("L1", Some(48.0)));
        // The refuge call station's mounting height and model; the second floor's loop.
        let rcs = by_address("L2.06");
        assert_eq!((rcs.level.as_str(), rcs.circuit.as_str(), rcs.aff_in), ("Level 2", "L2", Some(48.0)));
        assert_eq!(rcs.fire_alarm.as_ref().map(|f| f.model.as_str()), Some("ZC-1"));
        // The detector the design drew where the shop drawing shows a door holder is the door holder.
        let dh = devices.iter().find(|d| d.handle == "X1").unwrap_or_else(|| panic!("X1 kept"));
        assert!(near(dh, [25.0, 12.0]), "{dh:?}");
        assert_eq!(dh.fire_alarm.as_ref().map(|f| f.row.as_str()), Some("ACME MAGNETIC DOOR HOLDER"));
        assert_ne!(dh.tag, "SD");
        // Devices with no address (the power supply, the resistors) at their symbols too.
        let ps = devices
            .iter()
            .find(|d| d.fire_alarm.as_ref().is_some_and(|f| f.row == "ACME REMOTE NAC POWER SUPPLY"))
            .unwrap_or_else(|| panic!("the power supply"));
        assert!(near(ps, [19.0, 12.0]) && ps.aff_in == Some(72.0), "{ps:?}");
    }

    #[test]
    fn a_loop_address_names_its_loop_and_device_with_a_modules_points() {
        assert_eq!(loop_parts("L1.04"), Some(("L1".to_string(), "L1.04".to_string())));
        assert_eq!(loop_parts("L2.04.1/.2"), Some(("L2".to_string(), "L2.04".to_string())));
        assert_eq!(loop_parts("l3.117.2,"), Some(("L3".to_string(), "L3.117".to_string())));
        assert_eq!(loop_parts("SLC2.15"), Some(("SLC2".to_string(), "SLC2.15".to_string())));
        for no in ["BP7.N1.03", "1.04", "L.04", "L1.04.x", "L1.0456", "R-11"] {
            assert_eq!(loop_parts(no), None, "{no}");
        }
        assert!(address_of("L1.04.1").is_none(), "a module's point is no appliance address");
    }

    /// A panel the documents' words put along a wall of its room goes where the shop drawing
    /// draws it; its words' place kept beside; the shop drawing's device is the panel.
    #[test]
    fn a_panel_the_shop_drawing_draws_stands_where_it_draws_it() {
        let mut sp = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        let mut props = BTreeMap::new();
        props.insert("PLACEMENT".to_string(), "proposed: along a wall of room R-11".to_string());
        sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
            tag: "FP-1".into(),
            kind: "fire alarm panel".into(),
            level: "Level 1".into(),
            min: [0.0, 0.0],
            max: [24.0, 6.0],
            properties: props,
            ..Default::default()
        });
        let mut drawn = cadaddy_walk3d::tags::ElementTag {
            id: "device:Level 1:20.0,10.0".into(),
            kind: "fire_alarm_device".into(),
            level: "Level 1".into(),
            at_ft: [20.0, 10.0],
            ..Default::default()
        };
        drawn.set("fa_device_kind", "fire_alarm_panel", "submittal");
        drawn.set("shop_drawing", "Sample FA Shop.pdf p4 (1st Fl. FA Plan)", "submittal");
        let other = cadaddy_walk3d::tags::ElementTag { id: "device:Level 1:5.0,5.0".into(), level: "Level 1".into(), ..Default::default() };
        sp.tags = vec![drawn, other];
        let said = panels_to_shop_spots(&mut sp, &["FP-1".to_string()]);
        assert_eq!(said.len(), 1, "{said:?}");
        let e = sp.mep.equipment.first().unwrap_or_else(|| panic!("the panel"));
        assert_eq!((e.min, e.max), ([228.0, 117.0], [252.0, 123.0]));
        assert!(e.properties.get("PLACEMENT").is_some_and(|p| p.starts_with("drawn")), "{:?}", e.properties);
        assert!(e.properties.get("DESIGN_PLACEMENT").is_some_and(|p| p.contains("R-11") && p.contains("[1.0, 0.2]")), "{:?}", e.properties);
        assert_eq!(sp.tags.len(), 1, "the shop drawing's device is the panel");
        // A panel no shop drawing draws stays.
        let mut sp2 = cadaddy_walk3d::BuildingSpec { units_per_foot: 12.0, ..Default::default() };
        sp2.mep.equipment.push(cadaddy_walk3d::MepEquipment { tag: "FP-1".into(), kind: "fire alarm panel".into(), ..Default::default() });
        assert!(panels_to_shop_spots(&mut sp2, &["FP-1".to_string()]).is_empty());
    }
}
