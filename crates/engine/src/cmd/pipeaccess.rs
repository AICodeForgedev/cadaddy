//! Pipe and duct insulation, pipe hangers and riser clamps (Q6868): what the specifications
//! call for on the piping and ductwork, built as pieces of the model.
//!
//! - **Read** (`pipes.accessories.read`, and the guided job before its build): the insulation
//!   sections' schedules (Divisions 22 and 23: an article titled `... INSULATION SCHEDULE`, each
//!   heading a service, each line a size range and a thickness; the first material listed is laid,
//!   the others noted), the piping sections' hanger tables (`Install hangers for copper tubing with
//!   the following maximum horizontal spacing and minimum rod diameters: NPS 3/4 and Smaller: 60
//!   inches with 3/8-inch rod`), their vertical spacing and "at each floor", and each service's
//!   aboveground material. Stored in the drawing ([`DOC_FILE`]); `model.build` lays from it.
//! - **Build** (`model.build`, after the runs and their connections): on every built pipe and duct
//!   of a scheduled service, its insulation (a jacket of the schedule's thickness round the pipe's
//!   outside diameter, as long as the pipe, the pipe carrying the layer as a property); hangers
//!   along each straight piece above the floor at the table's spacing for its material and size,
//!   one within reach of each end (its fittings); a riser clamp where a vertical pipe passes each
//!   floor and between floors at the vertical spacing. Where the documents are silent the code's
//!   table and the trade's practice (`pipeaccess.json`) fill in; each piece's `placement`
//!   property names the spec line or the rule (its source a spec or a rule).
//!   Every piece is counted in the model's index (`bim.count {kind: pipe_insulation |
//!   duct_insulation | pipe_hanger | riser_clamp}`).
//! - **What a piece is** (Q6915): an element of its own kind ([`accessory_of`]: the 3D view,
//!   the sequence, 4D and fidelity never take it for its pipe or duct), with the provenance of the
//!   run it serves (on a drawn run it is drawn work: the run is, and the documents or the code
//!   say how it is hung and wrapped), its rod up to the underside of the structure over it.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet};

use cadaddy_doc::props::{self, Prop, Props, Source, SourceKind};
use cadaddy_doc::{Common, Drawing, EntityKind, Handle, Mesh, RawTag, Space};
use cadaddy_geom::{Vec2, Vec3};
use cadaddy_walk3d::{BuildingSpec, Made};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::{Result, Session};

const CMD: &str = "pipes.accessories.read";
/// What the documents say, among the drawing's embedded files.
pub(crate) const DOC_FILE: &str = "pipeaccess/specs.json";
/// Paths given, at most.
const MAX_PATHS: usize = 200;
/// Pages of one specification file read (a whole project manual: its sections are found by their
/// headers).
const MAX_PAGES: u32 = 1_500;
/// Lines of all the text looked at, at most.
const MAX_LINES: usize = 400_000;
/// Rows of each kind kept, at most.
const MAX_ROWS: usize = 400;
/// Model elements looked at, at most.
const MAX_ELEMENTS: usize = 2_000_000;
/// Pieces laid, at most (hostile models).
const MAX_PIECES: usize = 400_000;
/// Hangers along one straight piece, at most.
const MAX_ALONG: usize = 2_000;
/// Floors looked at, at most.
const MAX_LEVELS: usize = 400;
/// Notes kept in the report.
const MAX_NOTES: usize = 40;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec::new(CMD, "Read Insulation and Hanger Specifications", run_read).params(
        "{files?: path or [path] (specification PDFs or text files, a whole project manual, or folders of them: the Division 21, 22 and 23 files), text?: string (a specification's text), store?: bool (default true: kept in the drawing, model.build lays the insulation, hangers and riser clamps from it)} → {sections: [section read], insulation: [{kind: pipe|duct, services, min_in, max_in, thickness_in, material, exposed, alternatives, source}], local: [{heading, source}] (schedule lines for part of a service, not laid service-wide), hanger_tables: [{material, services, rows: [{min_in, max_in, spacing_ft, rod_in}], vertical_ft, source}], materials: [{service, material, source}], riser_each_floor (the text that says so, or empty), flex_connectors (the duct or air equipment section's paragraph calling flexible duct connectors at equipment, or empty), unread: [{file, error}], stored}: the specifications' insulation schedules, hanger spacing tables and pipe materials, which model.build builds every pipe's and duct's insulation, the pipe hangers and the riser clamps by",
    )]
}

// ---- Rules (data) -------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct File {
    pipe_access: Rules,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    spec_files: SpecFiles,
    insulation: InsRules,
    hangers: HangRules,
    risers: RiserRules,
    sizes: Sizes,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct SpecFiles {
    prefixes: Vec<String>,
    max_files: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct InsRules {
    schedule_words: Vec<String>,
    outdoor_words: Vec<String>,
    local_words: Vec<String>,
    duct_section_words: Vec<String>,
    pipe_section_words: Vec<String>,
    concealed_words: Vec<String>,
    exposed_words: Vec<String>,
    lined_words: Vec<String>,
    duct_types: BTreeMap<String, Vec<String>>,
    duct_types_default: Vec<String>,
    duct_types_default_basis: String,
    code_defaults: Vec<CodeDefault>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct CodeDefault {
    service: String,
    thickness_in: f64,
    material: String,
    basis: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct HangRules {
    near_fitting_ft: f64,
    near_fitting_basis: String,
    min_piece_ft: f64,
    section_services: Vec<Words>,
    materials: Vec<Words>,
    default_material: BTreeMap<String, String>,
    default_material_basis: String,
    code: CodeTables,
    rod_in: Vec<[f64; 2]>,
    rod_basis: String,
}

/// Words a text is matched by and what they stand for (a material's key, a section's services).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Words {
    key: String,
    words: Vec<String>,
    services: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct CodeTables {
    source: String,
    tables: BTreeMap<String, CodeTable>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct CodeTable {
    horizontal: Vec<[f64; 2]>,
    vertical_ft: f64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct RiserRules {
    basis: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Sizes {
    tube_materials: Vec<String>,
    tube_plus_in: f64,
    ips_od_in: Vec<[f64; 2]>,
}

pub(crate) fn rules() -> &'static Rules {
    static RULES: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    RULES.get_or_init(|| serde_json::from_str::<File>(include_str!("pipeaccess.json")).map(|f| f.pipe_access).unwrap_or_default())
}

// ---- What the documents say (stored) -------------------------------------------------------------

/// One insulation schedule line: what it covers and how thick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct InsRow {
    /// `pipe` or `duct`.
    pub kind: String,
    /// Pipe services (`cold`, `hot`, ...) or duct types (`supply`, `outside_air`, ...).
    pub services: Vec<String>,
    /// Nominal size range, inches (`max_in` 0: no upper bound).
    pub min_in: f64,
    pub max_in: f64,
    pub thickness_in: f64,
    pub material: String,
    /// For exposed ducts (else concealed, or both when the heading says neither).
    pub exposed: bool,
    pub concealed: bool,
    /// Other materials the line lists (the contractor's option).
    pub alternatives: usize,
    /// The section and the heading it was read from.
    pub source: String,
    /// The rule that set the services when the heading names none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub services_basis: String,
}

/// A schedule heading for part of a service only (exposed stops, drains near a condensate outlet).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Local {
    pub heading: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HangRow {
    pub min_in: f64,
    pub max_in: f64,
    pub spacing_ft: f64,
    pub rod_in: f64,
}

/// A hanger spacing table of one material.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HangTable {
    pub material: String,
    /// The services of the section it is in (empty: any service of the material).
    pub services: Vec<String>,
    pub rows: Vec<HangRow>,
    pub vertical_ft: Option<f64>,
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ServiceMaterial {
    pub service: String,
    pub material: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DocRules {
    pub sections: Vec<String>,
    pub insulation: Vec<InsRow>,
    pub local: Vec<Local>,
    pub hanger_tables: Vec<HangTable>,
    pub materials: Vec<ServiceMaterial>,
    pub riser_each_floor: String,
    /// The paragraph of a duct or air equipment section calling flexible connectors at the ducts'
    /// connections to equipment (Q6938, [`super::ductflex`]), or empty.
    pub flex_connectors: String,
}

impl DocRules {
    pub(crate) fn load(d: &Drawing) -> Option<DocRules> {
        d.embedded.get(DOC_FILE).and_then(|b| serde_json::from_slice(b).ok())
    }

    pub(crate) fn store(&self, d: &mut Drawing) {
        if let Ok(b) = serde_json::to_vec(self) {
            d.embedded.insert(DOC_FILE.into(), std::sync::Arc::new(b));
        }
    }

    fn table_for(&self, material: &str, service: &str) -> Option<&HangTable> {
        let of = |t: &&HangTable| t.material == material;
        self.hanger_tables
            .iter()
            .filter(of)
            .find(|t| t.services.iter().any(|s| s == service))
            .or_else(|| self.hanger_tables.iter().filter(of).find(|t| t.services.is_empty()))
            .or_else(|| self.hanger_tables.iter().find(of))
    }
}

// ---- Reading the text ---------------------------------------------------------------------------

/// Inches as a specification writes them: `1-1/2`, `1/2`, `3`, `0.75`, `3/8-inch`.
fn inches(t: &str) -> Option<f64> {
    let t = t.trim().trim_end_matches(['.', ',', ';', ':']).trim();
    let t = t.strip_suffix("-inches").or_else(|| t.strip_suffix("-inch")).unwrap_or(t).trim();
    let frac = |f: &str| -> Option<f64> {
        let (n, d) = f.split_once('/')?;
        let (n, d) = (n.trim().parse::<f64>().ok()?, d.trim().parse::<f64>().ok()?);
        (d > 0.0).then(|| n / d)
    };
    let v = match t.split_once('-') {
        Some((w, f)) if f.contains('/') => w.trim().parse::<f64>().ok()? + frac(f)?,
        Some(_) => return None,
        None if t.contains('/') => frac(t)?,
        None => t.parse::<f64>().ok()?,
    };
    (v.is_finite() && v > 0.0 && v < 1_000.0).then_some(v)
}

/// Text with its parentheses taken out (`1-1/2 inches (38 mm) thick` → `1-1/2 inches  thick`).
fn unbracketed(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut depth = 0usize;
    for c in t.chars() {
        match c {
            '(' => depth = depth.saturating_add(1),
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// The number of inches just before `end` in `t` (lower case): `1-1/2 inches`, `3/8-inch`, `60`.
fn inches_before(t: &str) -> Option<f64> {
    let mut p = t.trim_end();
    for unit in ["inches", "inch", "in.", "\""] {
        if let Some(x) = p.strip_suffix(unit) {
            p = x.trim_end().trim_end_matches('-');
            let tok = p.rsplit(char::is_whitespace).next()?;
            return inches(tok);
        }
    }
    None
}

/// An insulation thickness in a line (`1-1/2 inches (38 mm) thick`, `1/2 inch thick`): inches.
fn thickness(text: &str) -> Option<f64> {
    let low = unbracketed(&text.to_ascii_lowercase());
    let at = low.find(" thick")?;
    let v = inches_before(low.get(..at)?)?;
    (0.1..=6.0).contains(&v).then_some(v)
}

/// The nominal size range a line names before its colon (`NPS 1 and Smaller`, `NPS 1-1/4 and
/// Larger`, `NPS 3 to NPS 4`, `NPS 1 and NPS 1-1/4`, `NPS 2-1/2`, `All Pipe Sizes`): (min, max)
/// inches, max 0 for no upper bound.
fn size_range(text: &str) -> Option<(f64, f64)> {
    let low = unbracketed(&text.to_ascii_lowercase());
    let head = low.split(':').next().unwrap_or_default();
    if head.contains("all pipe sizes") || head.contains("all sizes") {
        return Some((0.0, 0.0));
    }
    let mut sizes = Vec::new();
    for part in head.split("nps").skip(1).take(4) {
        let tok = part.split_whitespace().next().unwrap_or_default();
        if let Some(v) = inches(tok) {
            sizes.push(v);
        }
    }
    let first = *sizes.first()?;
    if head.contains("smaller") || head.contains("less") {
        Some((0.0, first))
    } else if head.contains("larger") || head.contains("greater") {
        Some((first, 0.0))
    } else {
        Some((first, sizes.get(1).copied().unwrap_or(first)))
    }
}

/// A spacing after a line's colon (`60 inches`, `10 feet`): feet.
fn spacing_ft(text: &str) -> Option<f64> {
    let low = unbracketed(&text.to_ascii_lowercase());
    let tail = low.split_once(':').map_or(low.as_str(), |(_, t)| t);
    let words: Vec<&str> = tail.split_whitespace().take(40).collect();
    for w in words.windows(2) {
        let [n, u] = w else { continue };
        let Some(v) = inches(n) else { continue };
        let u = u.trim_end_matches(['.', ',', ';']);
        let ft = match u {
            "inches" | "inch" | "in" | "in." => v / 12.0,
            "feet" | "foot" | "ft" | "ft." => v,
            _ => continue,
        };
        if (0.5..=50.0).contains(&ft) {
            return Some(ft);
        }
    }
    None
}

/// A vertical spacing (`every 10 feet`, `every 48 inches`): feet.
fn every_ft(text: &str) -> Option<f64> {
    let low = text.to_ascii_lowercase();
    let at = low.find("every ")?;
    spacing_ft(&format!(": {}", low.get(at + 6..)?))
}

/// A rod size (`with 3/8-inch rod`, `5/8-inchrod`): inches.
fn rod_in(text: &str) -> Option<f64> {
    let low = unbracketed(&text.to_ascii_lowercase());
    let at = low.find("rod")?;
    let p = low.get(..at)?.trim_end();
    let p = p.strip_suffix("inch").or_else(|| p.strip_suffix("in.")).map(|x| x.trim_end_matches('-'))?;
    let tok = p.rsplit(char::is_whitespace).next()?;
    inches(tok).filter(|v| (0.25..=2.0).contains(v))
}

fn has_any(low: &str, words: &[String]) -> bool {
    words.iter().any(|w| !w.is_empty() && low.contains(w.as_str()))
}

/// The material a text names first (by the rules' words, earliest in the text).
fn material_in(low: &str, r: &Rules) -> Option<String> {
    r.hangers
        .materials
        .iter()
        .filter_map(|m| m.words.iter().filter_map(|w| low.find(w.as_str()).map(|at| (at, m.key.clone()))).min())
        .min()
        .map(|(_, k)| k)
}

/// One lettered or numbered paragraph: how deep it is (A. 1, 1. 2, a. 3; a plain line 0) and its
/// text (its continuation lines joined).
#[derive(Debug, Clone)]
struct Para {
    depth: u8,
    text: String,
}

#[derive(Debug, Clone, Default)]
struct Article {
    title: String,
    paras: Vec<Para>,
}

#[derive(Debug, Clone, Default)]
struct Section {
    /// `22 07 19`.
    number: String,
    title: String,
    articles: Vec<Article>,
}

/// A page's running footer or header (`PLUMBING PIPING INSULATION 220719 - 15`): six digits, a
/// dash and a page number.
fn is_running_line(l: &str) -> bool {
    let b = l.as_bytes();
    let mut run = 0usize;
    for (i, c) in b.iter().enumerate() {
        if c.is_ascii_digit() {
            run += 1;
            continue;
        }
        if run == 6 {
            let rest = l.get(i..).unwrap_or_default().trim_start();
            if let Some(r) = rest.strip_prefix('-') {
                let r = r.trim();
                if !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()) {
                    return true;
                }
            }
        }
        run = 0;
    }
    false
}

/// The CSI number a section header gives (`SECTION 220719 - PLUMBING ...`, `SECTION 22 07 19`):
/// `22 07 19` and the title after it.
fn section_header(l: &str) -> Option<(String, String)> {
    let t = l.trim();
    let rest = t.strip_prefix("SECTION ")?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == ' ' || *c == '.').filter(char::is_ascii_digit).take(6).collect();
    if digits.len() != 6 {
        return None;
    }
    let title = rest.split_once(['-', '–']).map_or("", |(_, b)| b).trim().to_string();
    Some((format!("{} {} {}", digits.get(..2)?, digits.get(2..4)?, digits.get(4..6)?), title))
}

/// A paragraph's enumerator: `A.` 1, `1.` 2, `a.` 3; an article number (`3.10`) as 0 with its title.
fn enumerator(l: &str) -> Option<(u8, &str)> {
    let t = l.trim_start();
    let (tok, rest) = t.split_once(char::is_whitespace)?;
    let rest = rest.trim_start();
    if rest.is_empty() {
        return None;
    }
    let body = tok.strip_suffix('.')?;
    let depth = if body.len() == 1 && body.chars().all(|c| c.is_ascii_uppercase()) {
        1
    } else if (1..=2).contains(&body.len()) && body.chars().all(|c| c.is_ascii_digit()) {
        2
    } else if body.len() == 1 && body.chars().all(|c| c.is_ascii_lowercase()) {
        3
    } else {
        return None;
    };
    Some((depth, rest))
}

/// An article's number and title (`3.10 INDOOR PIPING INSULATION SCHEDULE`).
fn article_header(l: &str) -> Option<String> {
    let t = l.trim();
    let (tok, rest) = t.split_once(char::is_whitespace)?;
    let (a, b) = tok.split_once('.')?;
    let num = |s: &str| !s.is_empty() && s.len() <= 2 && s.chars().all(|c| c.is_ascii_digit());
    let rest = rest.trim();
    let upper = rest.chars().filter(char::is_ascii_alphabetic).all(|c| c.is_ascii_uppercase());
    (num(a) && num(b) && upper && rest.chars().any(|c| c.is_ascii_alphabetic())).then(|| rest.to_string())
}

/// A specification's text as its sections, articles and paragraphs. A text with no section header
/// is one section, numbered and titled by `name` (its file's).
fn sections(text: &str, name: &str) -> Vec<Section> {
    let digits: String = name.chars().take(12).filter(char::is_ascii_digit).take(6).collect();
    let number = |d: &str| match (d.get(..2), d.get(2..4), d.get(4..6)) {
        (Some(a), Some(b), Some(c)) if d.len() == 6 => format!("{a} {b} {c}"),
        _ => name.to_string(),
    };
    let title = name.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '-' || c == '.').trim().to_string();
    let mut out: Vec<Section> = Vec::new();
    let mut cur = Section { number: number(&digits), title, articles: vec![Article::default()] };
    // An enumerator a page set on a line of its own (`A.`), put before the next line.
    let mut pending: Option<String> = None;
    for l in text.lines().take(MAX_LINES) {
        let line = l.trim();
        if line.is_empty() || is_running_line(line) || line.starts_with("--- page") {
            continue;
        }
        if enumerator(&format!("{line} x")).is_some() && !line.contains(char::is_whitespace) {
            pending = Some(line.to_string());
            continue;
        }
        let joined;
        let line = match pending.take() {
            Some(p) => {
                joined = format!("{p} {line}");
                joined.as_str()
            }
            None => line,
        };
        if let Some((n, t)) = section_header(line) {
            if cur.articles.iter().any(|a| !a.paras.is_empty()) {
                out.push(std::mem::take(&mut cur));
            }
            cur = Section { number: n, title: t, articles: vec![Article::default()] };
            continue;
        }
        if line.starts_with("END OF SECTION") {
            continue;
        }
        if let Some(t) = article_header(line) {
            cur.articles.push(Article { title: t, paras: Vec::new() });
            continue;
        }
        let Some(art) = cur.articles.last_mut() else { continue };
        match enumerator(line) {
            Some((depth, rest)) => art.paras.push(Para { depth, text: rest.to_string() }),
            None => match art.paras.last_mut() {
                Some(p) if p.text.len() < 4_000 => {
                    p.text.push(' ');
                    p.text.push_str(line);
                }
                Some(_) => {}
                None => art.paras.push(Para { depth: 0, text: line.to_string() }),
            },
        }
    }
    if cur.articles.iter().any(|a| !a.paras.is_empty()) {
        out.push(cur);
    }
    out
}

/// The text before a heading's colon, or the whole heading.
fn heading_of(text: &str) -> String {
    text.split(':').next().unwrap_or(text).trim().chars().take(200).collect()
}

/// The pipe services a schedule heading names (`Domestic Hot and Recirculated Hot Water` → hot).
fn heading_services(heading: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let whole = cadaddy_walk3d::pipeservice::pipe_service(heading, "");
    if !whole.is_empty() {
        out.push(whole.to_string());
    }
    for part in heading.split([',', ';']).take(12) {
        let s = cadaddy_walk3d::pipeservice::pipe_service(part, "");
        if !s.is_empty() && !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    }
    out
}

/// Reads one section into `out`.
fn read_section(s: &Section, r: &Rules, out: &mut DocRules) {
    let title_low = s.title.to_ascii_lowercase();
    let src = |what: &str| format!("spec {} {}: {}", s.number, s.title, what).chars().take(300).collect::<String>();
    // -- Flexible duct connectors at equipment (Q6938): the first call of a duct or air
    // equipment section. --
    if out.flex_connectors.is_empty()
        && super::ductflex::section_calls(&s.title)
        && let Some(t) = s
            .articles
            .iter()
            .flat_map(|a| a.paras.iter().map(|p| p.text.as_str()))
            .chain(s.articles.iter().map(|a| a.title.as_str()))
            .find(|t| super::ductflex::calls(t))
    {
        out.flex_connectors = src(t.trim());
    }
    let ins = &r.insulation;
    // -- Insulation schedules. --
    if title_low.contains("insulation") {
        let kind = if has_any(&title_low, &ins.duct_section_words) {
            "duct"
        } else if has_any(&title_low, &ins.pipe_section_words) {
            "pipe"
        } else {
            ""
        };
        for a in s.articles.iter().filter(|_| !kind.is_empty()) {
            let at = a.title.to_ascii_lowercase();
            if !has_any(&at, &ins.schedule_words) || has_any(&at, &ins.outdoor_words) {
                continue;
            }
            let mut heading = String::new();
            let mut range = (0.0, 0.0);
            let mut row_of: BTreeMap<String, usize> = BTreeMap::new();
            for p in &a.paras {
                if p.depth <= 1 {
                    heading = heading_of(&p.text);
                    range = (0.0, 0.0);
                }
                if let Some(rg) = size_range(&p.text).filter(|_| p.depth >= 2) {
                    range = rg;
                }
                let Some(t) = thickness(&p.text) else { continue };
                let hl = heading.to_ascii_lowercase();
                if has_any(&hl, &ins.local_words) && !(kind == "duct" && has_any(&hl, &ins.exposed_words)) {
                    if !out.local.iter().any(|l| l.heading == heading) && out.local.len() < MAX_ROWS {
                        out.local.push(Local { heading: heading.clone(), source: src(&heading) });
                    }
                    continue;
                }
                let key = format!("{heading}|{}|{}", range.0, range.1);
                if let Some(i) = row_of.get(&key) {
                    if let Some(row) = out.insulation.get_mut(*i) {
                        row.alternatives += 1;
                    }
                    continue;
                }
                // The material: what the line names before its colon (`Flexible Elastomeric: 1/2
                // inch thick`), unless that is the size range.
                let material = p
                    .text
                    .split_once(':')
                    .map(|(m, _)| m.trim())
                    .filter(|m| size_range(m).is_none() && m.chars().any(|c| c.is_ascii_alphabetic()) && m.len() <= 60)
                    .unwrap_or_default()
                    .to_string();
                let (services, basis) = if kind == "pipe" {
                    (heading_services(&heading), String::new())
                } else {
                    let named: Vec<String> = ins.duct_types.iter().filter(|(_, w)| has_any(&hl, w)).map(|(k, _)| k.clone()).collect();
                    if named.is_empty() { (ins.duct_types_default.clone(), ins.duct_types_default_basis.clone()) } else { (named, String::new()) }
                };
                if services.is_empty() || out.insulation.len() >= MAX_ROWS {
                    continue;
                }
                let exposed = has_any(&hl, &ins.exposed_words);
                let concealed = has_any(&hl, &ins.concealed_words) || !exposed;
                row_of.insert(key, out.insulation.len());
                out.insulation.push(InsRow {
                    kind: kind.into(),
                    services,
                    min_in: range.0,
                    max_in: range.1,
                    thickness_in: t,
                    material,
                    exposed,
                    concealed,
                    alternatives: 0,
                    source: src(&heading),
                    services_basis: basis,
                });
            }
        }
    }
    // -- Hanger tables, vertical supports and each service's material. --
    let services: Vec<String> =
        r.hangers.section_services.iter().filter(|w| has_any(&title_low, &w.words)).flat_map(|w| w.services.iter().cloned()).collect();
    for a in &s.articles {
        let mut table: Option<usize> = None;
        let mut table_depth = 0u8;
        let mut application: Option<u8> = None;
        for p in &a.paras {
            let low = unbracketed(&p.text.to_ascii_lowercase());
            if table.is_some() && p.depth <= table_depth {
                table = None;
            }
            if application.is_some_and(|d| p.depth <= d) {
                application = None;
            }
            if low.contains("hangers for") && low.contains("spacing") && low.contains("following") {
                if let Some(m) = material_in(&low, r)
                    && out.hanger_tables.len() < MAX_ROWS
                {
                    out.hanger_tables.push(HangTable {
                        material: m,
                        services: services.clone(),
                        rows: Vec::new(),
                        vertical_ft: None,
                        source: src(&heading_of(&p.text)),
                    });
                    table = Some(out.hanger_tables.len() - 1);
                    table_depth = p.depth;
                }
                continue;
            }
            if let Some(ti) = table
                && let (Some(rg), Some(sp)) = (size_range(&p.text), spacing_ft(&p.text))
                && let Some(t) = out.hanger_tables.get_mut(ti)
                && t.rows.len() < 40
            {
                t.rows.push(HangRow { min_in: rg.0, max_in: rg.1, spacing_ft: sp, rod_in: rod_in(&p.text).unwrap_or(0.0) });
                continue;
            }
            if low.contains("vertical") && low.contains("each floor") && out.riser_each_floor.is_empty() {
                out.riser_each_floor = src(p.text.trim());
            }
            if low.contains("vertical")
                && low.contains("every")
                && let (Some(m), Some(ft)) = (material_in(&low, r), every_ft(&low))
            {
                let have = out.hanger_tables.iter().rposition(|t| t.material == m && t.services == services);
                let room = out.hanger_tables.len() < MAX_ROWS;
                match have.and_then(|i| out.hanger_tables.get_mut(i)) {
                    Some(t) => {
                        if t.vertical_ft.is_none() {
                            t.vertical_ft = Some(ft);
                        }
                    }
                    None if room => out.hanger_tables.push(HangTable {
                        material: m,
                        services: services.clone(),
                        rows: Vec::new(),
                        vertical_ft: Some(ft),
                        source: src(p.text.trim()),
                    }),
                    None => {}
                }
                continue;
            }
            // `Aboveground domestic water piping, NPS 2 and smaller, shall be one of the
            // following:` then `1. Hard copper tube ...`.
            let above = ["aboveground", "above ground", "above-ground"].iter().any(|w| low.contains(w));
            if above && low.contains("piping") && low.contains("shall be") && !services.is_empty() {
                application = Some(p.depth);
                if let Some(m) = material_in(low.split_once("shall be").map_or("", |(_, t)| t), r) {
                    set_material(out, &services, &m, &src(&heading_of(&p.text)));
                }
                continue;
            }
            if let Some(ad) = application
                && p.depth == ad + 1
                && let Some(m) = material_in(&low, r)
            {
                set_material(out, &services, &m, &src(p.text.trim()));
                application = None;
            }
        }
    }
}

/// Each of `services` not given a material yet takes `m`.
fn set_material(out: &mut DocRules, services: &[String], m: &str, source: &str) {
    for s in services {
        if !out.materials.iter().any(|x| &x.service == s) && out.materials.len() < MAX_ROWS {
            out.materials.push(ServiceMaterial { service: s.clone(), material: m.to_string(), source: source.to_string() });
        }
    }
}

/// What a specification's text says (`name`: its file's name, for a text without section headers).
pub(crate) fn read_text(text: &str, name: &str, out: &mut DocRules) {
    let r = rules();
    for s in sections(text, name) {
        let before =
            (out.insulation.len(), out.hanger_tables.len(), out.materials.len(), out.riser_each_floor.is_empty(), out.flex_connectors.is_empty());
        read_section(&s, r, out);
        let after =
            (out.insulation.len(), out.hanger_tables.len(), out.materials.len(), out.riser_each_floor.is_empty(), out.flex_connectors.is_empty());
        if before != after && out.sections.len() < MAX_ROWS {
            out.sections.push(format!("{} {}", s.number, s.title).trim().to_string());
        }
    }
}

/// The specification files of `paths`: a file as it is; of a folder, the Division 21-23 files
/// (by their names' first digits), else (none so named) the PDFs and text files in it (a manual).
pub(crate) fn spec_files(paths: &[String]) -> Vec<std::path::PathBuf> {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>, depth: usize) {
        if depth > 4 || out.len() >= 4_000 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, out, depth + 1);
            } else {
                out.push(p);
            }
        }
    }
    let r = rules();
    let max = r.spec_files.max_files.clamp(1, 1_000);
    let is_doc = |p: &std::path::Path| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf") || x.eq_ignore_ascii_case("txt"));
    let digits = |p: &std::path::Path| -> String {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if !name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            return String::new();
        }
        name.chars().take(12).filter(char::is_ascii_digit).take(6).collect()
    };
    let mut out = Vec::new();
    for given in paths.iter().take(MAX_PATHS) {
        let p = std::path::Path::new(given.trim());
        if p.is_dir() {
            let mut found = Vec::new();
            walk(p, &mut found, 0);
            found.retain(|f| is_doc(f));
            let division: Vec<std::path::PathBuf> =
                found.iter().filter(|f| r.spec_files.prefixes.iter().any(|x| digits(f).starts_with(x.as_str()))).cloned().collect();
            if division.is_empty() {
                out.extend(found.into_iter().filter(|f| digits(f).is_empty()));
            } else {
                out.extend(division);
            }
        } else if p.is_file() {
            out.push(p.to_path_buf());
        }
    }
    out.truncate(max);
    out
}

/// Reads the specification files: what they say, the files read and those that couldn't be.
pub(crate) fn read_files(paths: &[String]) -> (DocRules, Vec<String>, Vec<Value>) {
    let mut doc = DocRules::default();
    let (mut read, mut unread) = (Vec::new(), Vec::new());
    for f in spec_files(paths) {
        let path = f.to_string_lossy().to_string();
        let name = f.file_stem().map_or_else(|| path.clone(), |n| n.to_string_lossy().to_string());
        let text = if path.to_ascii_lowercase().ends_with(".txt") {
            crate::readfile::read_string(&path).map_err(|e| e.to_string())
        } else {
            crate::readfile::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|b| super::spec_import::pdf_text_pages(&b, &path, MAX_PAGES).map_err(|e| e.to_string()))
        };
        match text {
            Ok(t) => {
                read_text(&t, &name, &mut doc);
                read.push(name);
            }
            Err(e) => unread.push(json!({"file": name, "error": e})),
        }
    }
    (doc, read, unread)
}

fn doc_json(doc: &DocRules) -> Value {
    json!({
        "sections": doc.sections,
        "insulation": doc.insulation,
        "local": doc.local,
        "hanger_tables": doc.hanger_tables,
        "materials": doc.materials,
        "riser_each_floor": doc.riser_each_floor,
        "flex_connectors": doc.flex_connectors,
    })
}

fn run_read(s: &mut Session, p: &Value) -> Result<Value> {
    let paths: Vec<String> = match p.get("files") {
        Some(Value::String(x)) => vec![x.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).take(MAX_PATHS).collect(),
        None | Some(Value::Null) => Vec::new(),
        Some(_) => return Err(bad(CMD, "`files` must be a path or a list of paths")),
    };
    let text = match p.get("text") {
        Some(Value::String(t)) => Some(t.as_str()),
        None | Some(Value::Null) => None,
        Some(_) => return Err(bad(CMD, "`text` must be a string")),
    };
    if paths.is_empty() && text.is_none() {
        return Err(bad(CMD, "give `files` (specification files, a project manual or a folder of them) or `text`"));
    }
    let store = p.get("store").and_then(Value::as_bool).unwrap_or(true);
    let (mut doc, files, unread) = read_files(&paths);
    if let Some(t) = text {
        read_text(t, "text", &mut doc);
    }
    if store {
        doc.store(s.doc_mut()?);
    }
    let mut out = doc_json(&doc);
    out["files"] = json!(files);
    out["unread"] = json!(unread);
    out["stored"] = json!(store);
    Ok(out)
}

/// The guided job's step (before its build): its specifications read and stored; a line said.
pub(crate) fn job_step(s: &mut Session, specs: &[String]) {
    if specs.is_empty() {
        return;
    }
    let (doc, files, _) = read_files(specs);
    if let Ok(d) = s.doc_mut() {
        doc.store(d);
    }
    super::guided::progress_line(&format!(
        "  insulation and hangers: {} schedule line(s), {} hanger table(s), {} service material(s) from {} spec file(s){}",
        doc.insulation.len(),
        doc.hanger_tables.len(),
        doc.materials.len(),
        files.len(),
        if doc.riser_each_floor.is_empty() { "" } else { "; risers supported at each floor" },
    ));
    if !doc.flex_connectors.is_empty() {
        super::guided::progress_line(&format!("  flexible duct connectors called: {}", doc.flex_connectors));
    }
}

// ---- Building -----------------------------------------------------------------------------------

/// The pieces [`build`] lays on a pipe or duct (its `part:atom:<piece>`): each an element kind
/// of its own, never the run's.
pub(crate) const PIECES: [&str; 4] = ["pipe_insulation", "duct_insulation", "pipe_hanger", "riser_clamp"];

/// What a pipe's or duct's insulation, hanger or riser clamp is (laid by [`build`]): its piece
/// ([`PIECES`]); None for anything else (the pipe or duct itself, a raceway's pieces).
pub(crate) fn accessory_of(e: &cadaddy_doc::Entity) -> Option<&'static str> {
    use super::bimlook::made_tag;
    if !matches!(made_tag(e, key::KIND), Some("pipe" | "duct")) {
        return None;
    }
    let piece = made_tag(e, "part")?.strip_prefix("atom:")?;
    PIECES.iter().copied().find(|p| p.eq_ignore_ascii_case(piece.trim()))
}

/// Whether an element is a pipe's or duct's insulation, hanger or riser clamp (laid by
/// [`build`]; a raceway's pieces cut again leave it alone).
pub(crate) fn is_accessory(e: &cadaddy_doc::Entity) -> bool {
    accessory_of(e).is_some()
}

/// A built pipe or duct piece the accessories go on.
struct Host {
    handle: Handle,
    layer: String,
    level: String,
    system: String,
    /// `pipe` or `duct`.
    kind: &'static str,
    size_in: [f64; 2],
    size_tag: String,
    /// A pipe's service (`cold`, `hot`, ...); a duct's type (`supply`, ...).
    service: String,
    duct_type: Option<String>,
    mepid: String,
    legs: Vec<super::mepqty::built::Leg>,
    /// A drop at a corner: its plan point and its rise's bottom and top (sheet units).
    drop: Option<(Vec2, f64, f64)>,
    /// Where its height came from (its `elevation` property's source): its pieces' heights follow it.
    height_source: Option<Source>,
    /// What it is by the documents and why (Q6915): its pieces are what it is.
    made: (Made, String),
}

fn host_of(e: &cadaddy_doc::Entity, upf: f64) -> Option<Host> {
    use super::bimlook::made_tag;
    if !super::wallgen::made_as(e)?.eq_ignore_ascii_case("mep") {
        return None;
    }
    let kind = match made_tag(e, key::KIND)? {
        "pipe" => "pipe",
        "duct" => "duct",
        _ => return None,
    };
    let part = made_tag(e, "part").unwrap_or_default();
    let size_tag = made_tag(e, "size").unwrap_or_default().to_string();
    let size_in = super::mepqty::built::size_of(&size_tag)?;
    let EntityKind::Mesh(m) = &e.kind else { return None };
    let (legs, drop) = match part {
        "segment" => (super::mepqty::built::legs(m), None),
        "fitting:drop" => {
            let (mut lo, mut hi) =
                (Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY), Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY));
            for v in m.vertices.iter().filter(|v| v.is_finite()).take(100_000) {
                lo = Vec3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
                hi = Vec3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
            }
            let depth = if size_in[1] > 0.0 { size_in[1] } else { size_in[0] } / 12.0 * upf;
            if (hi.z - lo.z).partial_cmp(&depth) != Some(std::cmp::Ordering::Greater) {
                return None;
            }
            (Vec::new(), Some((Vec2::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0), lo.z + depth / 2.0, hi.z - depth / 2.0)))
        }
        _ => return None,
    };
    let system = made_tag(e, key::SYSTEM).unwrap_or_default().to_string();
    let service = if kind == "pipe" {
        made_tag(e, "carries")
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| cadaddy_walk3d::pipeservice::pipe_service(&system, &e.common.layer).to_string())
    } else {
        made_tag(e, "duct_type").map(str::to_string).unwrap_or_else(|| duct_type_of(&system))
    };
    Some(Host {
        handle: e.handle,
        layer: e.common.layer.to_string(),
        level: super::bspec::made_level(e).unwrap_or_default(),
        system,
        kind,
        size_in,
        size_tag,
        service,
        duct_type: made_tag(e, "duct_type").map(str::to_string),
        mepid: made_tag(e, key::MEPID).unwrap_or_default().to_string(),
        legs,
        drop,
        height_source: props::read(&e.common.xdata).get("elevation").map(|p| p.source.clone()),
        made: super::provenance::of_element(e).unwrap_or((Made::Drawn, String::new())),
    })
}

/// A duct system's type by its name, when its build stamped none.
fn duct_type_of(system: &str) -> String {
    match super::bimlook::duct_trade(None, system) {
        "duct_supply" => "supply",
        "duct_return" => "return",
        "duct_exhaust" => "exhaust",
        "duct_outside" => "outside_air",
        _ => "other",
    }
    .into()
}

/// A pipe's outside diameter, inches: a tube size the nominal plus the rules' allowance, else the
/// iron-pipe-size table (between rows, the next larger's).
fn pipe_od_in(nominal: f64, material: &str, r: &Rules) -> f64 {
    let s = &r.sizes;
    if s.tube_materials.iter().any(|m| m == material) {
        return nominal + s.tube_plus_in.max(0.0);
    }
    s.ips_od_in.iter().find(|row| row[0] + 1e-6 >= nominal).map_or(nominal + 0.25, |row| row[1].max(nominal))
}

/// A pipe's material and where it came from: the documents' for its service, else the rules'.
fn material_of(service: &str, doc: &DocRules, r: &Rules) -> (String, Option<String>) {
    if let Some(m) = doc.materials.iter().find(|m| m.service == service) {
        return (m.material.clone(), Some(m.source.clone()));
    }
    let m = r.hangers.default_material.get(service).or_else(|| r.hangers.default_material.get("")).cloned().unwrap_or_else(|| "steel".into());
    (m, None)
}

/// The spacing of hangers (feet) and rod (inches) for a pipe; the source of the spacing and
/// whether a document gave it.
fn hanger_spacing(nominal: f64, material: &str, service: &str, doc: &DocRules, r: &Rules) -> (f64, f64, String, bool) {
    let rod_rule = || r.hangers.rod_in.iter().find(|x| x[0] + 1e-6 >= nominal).map_or(0.5, |x| x[1]);
    if let Some(t) = doc.table_for(material, service) {
        let covers = |row: &&HangRow| nominal + 1e-6 >= row.min_in && (row.max_in <= 0.0 || nominal <= row.max_in + 1e-6);
        // A size between two rows takes the smaller spacing of the next row up.
        let row = t
            .rows
            .iter()
            .find(covers)
            .or_else(|| t.rows.iter().filter(|x| x.max_in <= 0.0 || x.max_in + 1e-6 >= nominal).min_by(|a, b| a.min_in.total_cmp(&b.min_in)));
        if let Some(row) = row {
            return (row.spacing_ft, if row.rod_in > 0.0 { row.rod_in } else { rod_rule() }, t.source.clone(), true);
        }
    }
    let code = r.hangers.code.tables.get(material).or_else(|| r.hangers.code.tables.get("steel"));
    let sp = code.and_then(|c| c.horizontal.iter().find(|x| x[0] + 1e-6 >= nominal).map(|x| x[1])).unwrap_or(8.0);
    (sp, rod_rule(), format!("{} ({material})", r.hangers.code.source), false)
}

/// The vertical support spacing (feet) of a material: the documents' table, else the code's.
fn vertical_spacing(material: &str, service: &str, doc: &DocRules, r: &Rules) -> f64 {
    doc.table_for(material, service)
        .and_then(|t| t.vertical_ft)
        .or_else(|| r.hangers.code.tables.get(material).map(|c| c.vertical_ft))
        .filter(|v| v.is_finite() && *v >= 1.0)
        .unwrap_or(10.0)
}

/// The insulation a pipe or duct piece takes: thickness (inches), material, source, whether a
/// document gave it, the services basis. None: it isn't insulated.
fn insulation_for(h: &Host, exposed: bool, doc: &DocRules, r: &Rules) -> Option<(f64, String, String, bool)> {
    let nominal = h.size_in[0];
    let fits = |row: &&InsRow| {
        row.kind == h.kind
            && row.services.contains(&h.service)
            && nominal + 1e-6 >= row.min_in
            && (row.max_in <= 0.0 || nominal <= row.max_in + 1e-6)
            && (h.kind == "pipe" || if exposed { row.exposed } else { row.concealed })
    };
    if let Some(row) = doc.insulation.iter().find(fits) {
        let src = if row.services_basis.is_empty() { row.source.clone() } else { format!("{}; {}", row.source, row.services_basis) };
        return Some((row.thickness_in, row.material.clone(), src, true));
    }
    // A service the documents schedule (another size, or exposed/concealed) takes nothing more.
    if doc.insulation.iter().any(|row| row.kind == h.kind && row.services.contains(&h.service)) {
        return None;
    }
    if h.kind != "pipe" {
        return None;
    }
    r.insulation
        .code_defaults
        .iter()
        .find(|c| c.service == h.service && c.thickness_in > 0.0)
        .map(|c| (c.thickness_in, c.material.clone(), c.basis.clone(), false))
}

/// Feet and inches as a size label (`1-1/2"`).
fn inch_label(v: f64) -> String {
    let whole = v.floor();
    let frac = ((v - whole) * 16.0).round() as i64;
    let (n, d) = match frac {
        0 => (0, 1),
        16 => return format!("{}\"", whole + 1.0),
        f => {
            let g = gcd(f, 16);
            (f / g, 16 / g)
        }
    };
    match (whole as i64, n) {
        (w, 0) => format!("{w}\""),
        (0, n) => format!("{n}/{d}\""),
        (w, n) => format!("{w}-{n}/{d}\""),
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs().max(1) } else { gcd(b, a % b) }
}

fn r2(v: f64) -> f64 {
    if v.is_finite() { (v * 100.0).round() / 100.0 } else { 0.0 }
}

/// One accessory to put in the model.
struct Laid {
    host: usize,
    atom: &'static str,
    item: String,
    ty: String,
    mesh: Mesh,
    /// Whether the documents gave how it is laid (else the code or the trade's practice), and the
    /// line or rule: its `placement` property (its provenance is its run's, Q6915).
    made: Made,
    basis: String,
    props: Vec<(&'static str, Prop)>,
    id: String,
}

/// The ceiling heights (feet above their floor) of each level's areas.
fn ceiling_lookup(sp: &BuildingSpec) -> BTreeMap<String, Vec<(Vec<Vec2>, f64)>> {
    super::mep::ceiling_areas(sp, &[])
}

/// Lays the insulation, hangers and riser clamps on the built pipes and ducts; the report.
pub(crate) fn build(d: &mut Drawing, sp: &BuildingSpec) -> Value {
    let r = rules();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let inch = upf / 12.0;
    let stored = DocRules::load(d);
    let doc = stored.clone().unwrap_or_default();
    let hosts: Vec<Host> = d.model.iter().take(MAX_ELEMENTS).filter_map(|e| host_of(e, upf)).collect();
    let mut floors: Vec<(String, f64, f64)> = sp
        .levels
        .iter()
        .take(MAX_LEVELS)
        .filter(|l| l.elevation_ft.is_finite())
        .map(|l| (l.name.clone(), l.elevation_ft * upf, if l.height_ft.is_finite() && l.height_ft > 0.0 { l.height_ft * upf } else { 10.0 * upf }))
        .collect();
    floors.sort_by(|a, b| a.1.total_cmp(&b.1));
    let floor_of = |level: &str| sp.level(level).map_or(0.0, |l| if l.elevation_ft.is_finite() { l.elevation_ft * upf } else { 0.0 });
    // The underside of the structure over each level (Q6915: a rod hangs from it, never through
    // the floor over it), as the raceways' supports find it: the documented framing, the floor
    // assembly built over it, else the slab.
    let heights = super::ceilheight::Rule::load();
    let framed = super::mepatoms::build::framed_floors(d);
    let undersides: BTreeMap<String, f64> = sp
        .levels
        .iter()
        .take(MAX_LEVELS)
        .filter_map(|l| {
            let (u, _) = super::mepatoms::build::structure_top(&framed, sp, l, &heights)?;
            (u.is_finite()).then(|| (l.name.to_ascii_lowercase(), u * upf))
        })
        .collect();
    // The structure over a point at height z: its level's structure's underside over it, else the
    // next floor up, else its own storey's top.
    let deck_over = |level: &str, z: f64| -> f64 {
        if let Some(u) = undersides.get(&level.to_ascii_lowercase()).copied().filter(|u| *u > z + inch) {
            return u;
        }
        floors
            .iter()
            .map(|f| f.1)
            .find(|fz| *fz > z + inch)
            .unwrap_or_else(|| floor_of(level) + sp.level(level).map_or(10.0, |l| l.height_ft.max(1.0)) * upf)
    };
    let ceilings = ceiling_lookup(sp);
    let mut laid: Vec<Laid> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    // Per service: the pipe's length, the insulated length, what it took.
    let mut by_service: BTreeMap<String, (f64, f64, f64, String)> = BTreeMap::new();
    let mut duct_types: BTreeMap<String, (f64, f64, f64)> = BTreeMap::new();
    let (mut in_ground, mut not_scheduled) = (0usize, BTreeMap::<String, f64>::new());
    let mut host_props: Vec<(Handle, Vec<(&'static str, Prop)>)> = Vec::new();
    let mut hangers_by: BTreeMap<String, (usize, f64, f64, String)> = BTreeMap::new();
    let mut rod_ft_total = 0.0;
    // Vertical pipe legs: (system, x, y) → (z ranges, material, od, host).
    // Vertical pipe pieces by system and place in the building (each storey's plan less its
    // origin: before the levels are stacked each storey's pieces stand on its own plan): each
    // piece's heights, host and plan point; the stack's material and outer diameter.
    type Stack = (Vec<(f64, f64, usize, Vec2)>, String, f64);
    let mut stacks: BTreeMap<(String, i64, i64), Stack> = BTreeMap::new();
    for (hi, h) in hosts.iter().enumerate() {
        if laid.len() >= MAX_PIECES {
            notes.push(format!("stopped at {MAX_PIECES} pieces"));
            break;
        }
        let floor = floor_of(&h.level);
        let level_ceiling = sp.level(&h.level).map_or(0.0, |l| l.ceiling_ft);
        let top_of = |l: &super::mepqty::built::Leg| l.a.z.max(l.b.z);
        // In the ground or the slab: held by it, not insulated (underground piping).
        let all_low = (!h.legs.is_empty() && h.legs.iter().all(|l| top_of(l) < floor - inch)) || h.drop.is_some_and(|(_, _, z1)| z1 < floor - inch);
        if all_low {
            in_ground += 1;
            continue;
        }
        let (material, material_src) =
            if h.kind == "pipe" { material_of(&h.service, &doc, r) } else { ("galvanized steel".to_string(), Some(String::new())) };
        let nominal = h.size_in[0];
        let pipe_od = if h.kind == "pipe" { pipe_od_in(nominal, &material, r) } else { nominal };
        let length_ft: f64 = (h.legs.iter().map(|l| l.len()).sum::<f64>() + h.drop.map_or(0.0, |(_, z0, z1)| (z1 - z0).max(0.0))) / upf;
        // Exposed: a duct under the ceiling where it is.
        let exposed = h.kind == "duct"
            && h.legs.first().is_some_and(|l| {
                let mid = (l.a + l.b) * 0.5;
                let half = if h.size_in[1] > 0.0 { h.size_in[1] } else { h.size_in[0] } / 2.0 * inch;
                let areas = ceilings.get(&h.level.to_ascii_lowercase()).map(Vec::as_slice).unwrap_or_default();
                let ceil = areas.iter().find(|(o, _)| cadaddy_geom::point_in_polygon(o, Vec2::new(mid.x, mid.y))).map_or(level_ceiling, |a| a.1);
                ceil > 0.0 && mid.z - half < floor + ceil * upf - inch
            });
        // -- Insulation. --
        let ins = insulation_for(h, exposed, &doc, r);
        if h.kind == "pipe" {
            let e = by_service.entry(h.service.clone()).or_default();
            e.0 += length_ft;
        } else {
            let e = duct_types.entry(h.service.clone()).or_default();
            e.0 += length_ft;
        }
        match &ins {
            Some((t, mat, src, from_doc)) => {
                let t_u = t * inch;
                let mut m = super::wallgen::empty_mesh();
                for l in &h.legs {
                    let (a, b) = (Vec2::new(l.a.x, l.a.y), Vec2::new(l.b.x, l.b.y));
                    let round = h.kind == "pipe" || h.size_in[1] <= 0.0;
                    if !l.level_run() {
                        super::mep::add_upright_cylinder(&mut m, a, pipe_od / 2.0 * inch + t_u, l.a.z.min(l.b.z), l.a.z.max(l.b.z));
                    } else if round {
                        super::mep::add_round_segment_falling(&mut m, a, b, pipe_od / 2.0 * inch + t_u, l.a.z, l.a.z, l.a.z - l.b.z);
                    } else {
                        let zc = (l.a.z + l.b.z) / 2.0;
                        let half = h.size_in[1] / 2.0 * inch;
                        super::wallgen::add_box(&mut m, a, b, h.size_in[0] * inch + 2.0 * t_u, zc - half - t_u, zc + half + t_u);
                    }
                }
                if let Some((c, z0, z1)) = h.drop {
                    super::mep::add_upright_cylinder(&mut m, c, pipe_od / 2.0 * inch + t_u, z0, z1);
                }
                if !m.faces.is_empty() {
                    let od = pipe_od + 2.0 * t;
                    let what = if h.kind == "pipe" { "pipe insulation" } else { "duct insulation" };
                    let mat_label = if mat.trim().is_empty() { what.to_string() } else { format!("{} {what}", mat.trim().to_ascii_lowercase()) };
                    let item = format!("{} {mat_label}", inch_label(*t));
                    let source = if *from_doc { Source::from_doc(SourceKind::Spec, src) } else { Source::from_doc(SourceKind::Rule, src) };
                    let mut ps: Vec<(&'static str, Prop)> = vec![
                        ("thickness_in", Prop::new(format!("{}", r2(*t)), source.clone()).with_unit("in")),
                        ("length_ft", Prop::new(format!("{}", r2(length_ft)), Source::computed()).with_unit("ft")),
                    ];
                    if h.kind == "pipe" {
                        ps.push(("pipe_od_in", Prop::new(format!("{}", r2(pipe_od)), Source::computed()).with_unit("in")));
                        ps.push(("od_in", Prop::new(format!("{}", r2(od)), Source::computed()).with_unit("in")));
                    }
                    laid.push(Laid {
                        host: hi,
                        atom: if h.kind == "pipe" { "pipe_insulation" } else { "duct_insulation" },
                        item: item.clone(),
                        ty: mat.clone(),
                        mesh: m,
                        made: if *from_doc { Made::Derived } else { Made::Inferred },
                        basis: src.clone(),
                        props: ps,
                        id: format!("{}/insulation", h.mepid),
                    });
                    // The pipe or duct carries its layer.
                    let mut hp = vec![("insulation", Prop::new(item, source.clone()))];
                    if h.kind == "pipe" {
                        hp.push(("insulated_od_in", Prop::new(format!("{}", r2(od)), Source::computed()).with_unit("in")));
                    }
                    host_props.push((h.handle, hp));
                    if h.kind == "pipe" {
                        let e = by_service.entry(h.service.clone()).or_default();
                        e.1 += length_ft;
                        e.2 = *t;
                        e.3 = src.clone();
                    } else {
                        let e = duct_types.entry(h.service.clone()).or_default();
                        e.1 += length_ft;
                        e.2 = *t;
                    }
                }
            }
            None => {
                *not_scheduled
                    .entry(format!("{} {}", h.kind, if h.service.is_empty() { h.system.as_str() } else { h.service.as_str() }))
                    .or_default() += length_ft;
            }
        }
        if h.kind != "pipe" {
            continue;
        }
        let insul_t = ins.as_ref().map_or(0.0, |x| x.0);
        let outer = (pipe_od + 2.0 * insul_t) * inch;
        // -- Hangers along each straight piece above the floor. --
        let (spacing, rod, sp_src, sp_doc) = hanger_spacing(nominal, &material, &h.service, &doc, r);
        let spacing_u = spacing.max(0.5) * upf;
        let near = r.hangers.near_fitting_ft.clamp(0.0, 10.0) * upf;
        let min_piece = r.hangers.min_piece_ft.max(0.0) * upf;
        for l in h.legs.iter().filter(|l| l.level_run()) {
            if top_of(l) < floor - inch {
                continue;
            }
            let plan = l.plan();
            if plan.partial_cmp(&min_piece).is_none_or(|o| o == std::cmp::Ordering::Less) || laid.len() >= MAX_PIECES {
                continue;
            }
            let along: Vec<f64> = if plan <= 2.0 * near || plan <= spacing_u {
                if plan <= 2.0 * near { vec![plan / 2.0] } else { vec![near, plan - near] }
            } else {
                let span = plan - 2.0 * near;
                let n = ((span / spacing_u).ceil().max(1.0) as usize).min(MAX_ALONG);
                (0..=n).map(|k| near + span * k as f64 / n as f64).collect()
            };
            let dir = l.b - l.a;
            let (a2, b2) = (Vec2::new(l.a.x, l.a.y), Vec2::new(l.b.x, l.b.y));
            let u = if plan > 1e-9 { (b2 - a2) * (1.0 / plan) } else { Vec2::new(1.0, 0.0) };
            for s in along {
                let t = if plan > 1e-9 { s / plan } else { 0.0 };
                let c = l.a + dir * t;
                let c2 = Vec2::new(c.x, c.y);
                let mut m = super::wallgen::empty_mesh();
                // The band round the pipe (and its insulation's shield), then the rod to the deck.
                let band_top = c.z + outer / 2.0;
                super::wallgen::add_box(
                    &mut m,
                    c2 - u * (0.5 * inch),
                    c2 + u * (0.5 * inch),
                    outer + 0.5 * inch,
                    c.z - outer / 2.0 - 0.25 * inch,
                    band_top,
                );
                let deck = deck_over(&h.level, band_top);
                let rod_len = (deck - band_top).max(0.0);
                if rod_len > 1e-6 {
                    super::mep::add_upright_cylinder(&mut m, c2, rod / 2.0 * inch, band_top, deck);
                }
                let rod_ft = rod_len / upf;
                rod_ft_total += rod_ft;
                let e = hangers_by.entry(material.clone()).or_default();
                e.0 += 1;
                e.1 = spacing;
                e.2 += rod_ft;
                e.3 = sp_src.clone();
                let n = laid.len();
                let src = if sp_doc { Source::from_doc(SourceKind::Spec, &sp_src) } else { Source::from_doc(SourceKind::Rule, &sp_src) };
                laid.push(Laid {
                    host: hi,
                    atom: "pipe_hanger",
                    item: format!("{} {} pipe hanger", inch_label(nominal), material.replace('_', " ")),
                    ty: if insul_t > 0.0 { "clevis hanger with insulation shield".into() } else { "clevis hanger".into() },
                    mesh: m,
                    made: if sp_doc { Made::Derived } else { Made::Inferred },
                    basis: format!("{sp_src}; {}", r.hangers.near_fitting_basis),
                    props: vec![
                        ("spacing_ft", Prop::new(format!("{}", r2(spacing)), src).with_unit("ft")),
                        ("rod_in", Prop::new(format!("{}", r2(rod)), Source::from_doc(SourceKind::Rule, &r.hangers.rod_basis)).with_unit("in")),
                        ("rod_ft", Prop::new(format!("{}", r2(rod_ft)), Source::computed()).with_unit("ft")),
                        (
                            "material",
                            Prop::new(
                                material.clone(),
                                material_src.clone().map_or_else(
                                    || Source::from_doc(SourceKind::Rule, &r.hangers.default_material_basis),
                                    |s| Source::from_doc(SourceKind::Spec, &s),
                                ),
                            ),
                        ),
                    ],
                    id: format!("{}/hanger{n}", h.mepid),
                });
            }
        }
        // -- Vertical pieces: gathered into stacks for the riser clamps. --
        let base = sp.level(&h.level).and_then(|l| l.base).map_or(Vec2::new(0.0, 0.0), |b| Vec2::new(b[0], b[1]));
        for l in h.legs.iter().filter(|l| !l.level_run()) {
            let at = Vec2::new(l.a.x, l.a.y);
            let k = |v: f64| (v / (2.0 * inch)).round().clamp(-1e15, 1e15) as i64;
            let key = (h.system.clone(), k(at.x - base.x), k(at.y - base.y));
            let st = stacks.entry(key).or_insert_with(|| (Vec::new(), material.clone(), outer));
            st.2 = st.2.max(outer);
            if st.0.len() < 10_000 {
                st.0.push((l.a.z.min(l.b.z), l.a.z.max(l.b.z), hi, at));
            }
        }
    }
    // -- Riser clamps: at the base of each stack standing on a floor, where it passes each floor,
    // and between at its vertical spacing; each on the storey's piece there. --
    let (mut clamps, mut between) = (0usize, 0usize);
    let riser_doc = !doc.riser_each_floor.is_empty();
    let riser_src = if riser_doc { doc.riser_each_floor.clone() } else { r.risers.basis.clone() };
    for (_, (mut pieces, material, outer)) in stacks {
        pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Join the pieces that touch (a riser cut into a piece per storey).
        let mut spans: Vec<(f64, f64, Vec<usize>)> = Vec::new();
        for (i, p) in pieces.iter().enumerate() {
            match spans.last_mut() {
                Some(s) if p.0 <= s.1 + inch => {
                    s.1 = s.1.max(p.1);
                    s.2.push(i);
                }
                _ => spans.push((p.0, p.1, vec![i])),
            }
        }
        for (z0, z1, members) in spans {
            // The floors it stands on or passes (not one it stops at).
            let passed: Vec<f64> = floors.iter().map(|f| f.1).filter(|fz| *fz > z0 - inch && *fz < z1 - inch).collect();
            if passed.is_empty() {
                continue;
            }
            // One that only stands on its floor is a riser when it is a storey tall; a shorter one
            // is a drop held by the wall it is in.
            let interior = passed.iter().any(|fz| *fz > z0 + inch);
            let storey = floors.iter().find(|f| (f.1 - z0).abs() <= inch).map_or(f64::INFINITY, |f| f.2);
            if !interior && z1 - z0 < storey - inch {
                continue;
            }
            let mut at: Vec<(f64, bool)> = passed.iter().map(|z| (*z, true)).collect();
            let piece_at = |z: f64| -> Option<&(f64, f64, usize, Vec2)> {
                let m = || members.iter().filter_map(|i| pieces.get(*i));
                m().find(|p| p.0 <= z + inch && p.1 > z + inch).or_else(|| m().find(|p| p.0 <= z + inch && p.1 >= z - inch))
            };
            let Some(h0) = piece_at(z0).and_then(|p| hosts.get(p.2)) else { continue };
            let vspace = vertical_spacing(&material, &h0.service, &doc, r) * upf;
            // Between floors (and past the top one) at the vertical spacing.
            let mut marks: Vec<f64> = passed.clone();
            if passed.first().is_some_and(|f| *f > z0 + inch) {
                marks.insert(0, z0);
            }
            marks.push(z1);
            for w in marks.windows(2) {
                let [a, b] = w else { continue };
                let gap = b - a;
                if gap > vspace + inch {
                    let n = ((gap / vspace).ceil() as usize).saturating_sub(1).min(20);
                    for k in 1..=n {
                        at.push((a + gap * k as f64 / (n + 1) as f64, false));
                    }
                }
            }
            for (z, floor) in at {
                if laid.len() >= MAX_PIECES {
                    break;
                }
                let Some(&(_, _, hi, c)) = piece_at(z) else { continue };
                let Some(h) = hosts.get(hi) else { continue };
                let mut m = super::wallgen::empty_mesh();
                let w = outer + 3.0 * inch;
                super::wallgen::add_box(&mut m, c - Vec2::new(w / 2.0, 0.0), c + Vec2::new(w / 2.0, 0.0), 1.5 * inch, z, z + 0.5 * inch);
                clamps += 1;
                if !floor {
                    between += 1;
                }
                let n = laid.len();
                laid.push(Laid {
                    host: hi,
                    atom: "riser_clamp",
                    item: format!("{} {} riser clamp", inch_label(h.size_in[0]), material.replace('_', " ")),
                    ty: "riser clamp".into(),
                    mesh: m,
                    made: if riser_doc && floor { Made::Derived } else { Made::Inferred },
                    basis: if floor { riser_src.clone() } else { format!("vertical spacing of {material} pipe ({:.0} ft)", vspace / upf) },
                    props: vec![("at_floor", Prop::new(if floor { "true" } else { "false" }, Source::computed()))],
                    id: format!("{}/riser_clamp{n}", h.mepid),
                });
            }
        }
    }
    // -- Into the model. --
    let mut by_atom: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut insul_ft = (0.0f64, 0.0f64);
    for p in laid {
        let Some(h) = hosts.get(p.host) else { continue };
        if p.mesh.faces.is_empty() {
            continue;
        }
        let t = |v: String| RawTag { code: 1000, value: v.chars().take(250).collect() };
        let mut x = vec![
            RawTag { code: 1001, value: super::wallgen::APP.into() },
            t("mep".into()),
            t(h.level.clone()),
            t(h.handle.hex()),
            t(format!("system:{}", h.system)),
            t(format!("kind:{}", h.kind)),
            t(format!("part:atom:{}", p.atom)),
            t(format!("size:{}", h.size_tag)),
            t(format!("type:{}", p.item)),
        ];
        if let Some(dt) = &h.duct_type {
            x.push(t(format!("duct_type:{dt}")));
        }
        if h.kind == "pipe" && !h.service.is_empty() {
            x.push(t(format!("carries:{}", h.service)));
        }
        x.push(t(format!("mepid:{}", p.id)));
        // What the run it serves is (Q6915): a drawn pipe's hanger is drawn work, the documents
        // or the code only say how it is hung; a filled-in run's pieces are filled in with it.
        x.extend(super::provenance::tags(h.made.0, &h.made.1));
        let mut ps = Props::default();
        ps.set(super::mepatoms::ATOM_KEY, Prop::new(p.atom, Source::computed()));
        ps.set("item", Prop::new(p.item.clone(), Source::computed()));
        ps.set("type", Prop::new(p.ty.clone(), Source::computed()));
        ps.set("size", Prop::new(h.size_tag.clone(), Source::computed()));
        ps.set(key::SYSTEM, Prop::new(h.system.clone(), Source::computed()));
        let trade = if h.kind == "duct" { "mechanical" } else { cadaddy_walk3d::pipeservice::service_trade(&h.service) };
        ps.set("trade", Prop::new(trade, Source::computed()));
        ps.set(key::HOST, Prop::new(h.handle.hex(), Source::computed()));
        let placed = if p.made == Made::Derived { SourceKind::Spec } else { SourceKind::Rule };
        ps.set("placement", Prop::new(p.basis.chars().take(240).collect::<String>(), Source::from_doc(placed, &p.basis)));
        // Its height above its level, by its own body; its source the run's height's.
        let (lo, hi) =
            p.mesh.vertices.iter().filter(|v| v.z.is_finite()).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(v.z), b.max(v.z)));
        if hi >= lo {
            let src = h.height_source.clone().unwrap_or_else(Source::computed);
            for (k, v) in super::mepatoms::build::elevation_props(lo, hi, floor_of(&h.level), upf, false, &src) {
                ps.set(k, v);
            }
        }
        let length = p.props.iter().find(|(k, _)| *k == "length_ft").and_then(|(_, v)| v.text().parse::<f64>().ok()).unwrap_or(0.0);
        for (k, v) in p.props {
            ps.set(k, v);
        }
        let xdata = props::write(&x, &ps);
        if d.add(&Space::Model, Common { layer: h.layer.as_str().into(), xdata: xdata.into(), ..Common::default() }, EntityKind::Mesh(p.mesh)).is_ok()
        {
            *by_atom.entry(p.atom).or_default() += 1;
            match p.atom {
                "pipe_insulation" => insul_ft.0 += length,
                "duct_insulation" => insul_ft.1 += length,
                _ => {}
            }
        }
    }
    for (h, hp) in host_props {
        let _ = d.modify_entity(h, |e| {
            let mut ps = props::read(&e.common.xdata);
            for (k, v) in hp {
                ps.set(k, v);
            }
            e.common.xdata = props::write(&e.common.xdata, &ps).into();
        });
    }
    if stored.is_none() {
        notes.push(
            "no specification read for insulation or hangers (pipes.accessories.read, or a job's specifications): the code's and the trade's values"
                .into(),
        );
    }
    for l in doc.local.iter().take(10) {
        notes.push(format!("not laid service-wide (applies to part of a service): {}", l.source));
    }
    notes.truncate(MAX_NOTES);
    let scheduled: BTreeSet<&str> = by_service.iter().filter(|(_, v)| v.1 > 0.0).map(|(k, _)| k.as_str()).collect();
    json!({
        "insulation": {
            "pipe_pieces": by_atom.get("pipe_insulation").copied().unwrap_or(0),
            "pipe_ft": r2(insul_ft.0),
            "duct_pieces": by_atom.get("duct_insulation").copied().unwrap_or(0),
            "duct_ft": r2(insul_ft.1),
            "scheduled_pipe_ft": r2(by_service.iter().filter(|(k, _)| scheduled.contains(k.as_str())).map(|(_, v)| v.0).sum()),
            "by_service": by_service.iter().map(|(k, v)| (k.clone(), json!({"pipe_ft": r2(v.0), "insulated_ft": r2(v.1), "thickness_in": v.2, "source": v.3}))).collect::<serde_json::Map<_, _>>(),
            "ducts_by_type": duct_types.iter().map(|(k, v)| (k.clone(), json!({"duct_ft": r2(v.0), "insulated_ft": r2(v.1), "thickness_in": v.2}))).collect::<serde_json::Map<_, _>>(),
            "not_insulated_ft": not_scheduled.iter().map(|(k, v)| (k.clone(), json!(r2(*v)))).collect::<serde_json::Map<_, _>>(),
            "in_ground_pieces": in_ground,
        },
        "hangers": {
            "count": by_atom.get("pipe_hanger").copied().unwrap_or(0),
            "rod_ft": r2(rod_ft_total),
            "by_material": hangers_by.iter().map(|(k, v)| (k.clone(), json!({"count": v.0, "rod_ft": r2(v.2), "source": v.3}))).collect::<serde_json::Map<_, _>>(),
        },
        "riserClamps": clamps,
        "riserClampsBetweenFloors": between,
        "from_documents": stored.is_some(),
        "sections": doc.sections,
        "notes": notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSULATION: &str = "SECTION 220719 - PLUMBING PIPING INSULATION
PART 3 - EXECUTION
3.9 PIPING INSULATION SCHEDULE, GENERAL
A. Items Not Insulated: Unless otherwise indicated, do not install insulation on the following:
1. Underground piping.
3.10 INDOOR PIPING INSULATION SCHEDULE
A. Domestic Cold Water:
SAMPLE PIPING INSULATION 220719 - 9
1. Insulation shall be one of the following:
a. Mineral-Fiber: 1 inch thick.
b. Flexible Elastomeric: 3/4 inch thick.
B. Domestic Hot and Recirculated Hot Water:
1. NPS 1 and Smaller: Insulation shall be the following:
a. 1/2 inch thick.
2. NPS 1-1/4 and Larger: Insulation shall be the following:
a. 1-1/2 inches (38 mm) thick.
C. Exposed Sanitary Drains and Stops for Fixtures:
1. All Pipe Sizes: Insulation shall be one of the following:
a. Flexible Elastomeric: 1/2 inch thick.
END OF SECTION 220719
";

    const DUCTS: &str = "SECTION 23 07 13 - DUCT INSULATION
3.8 INDOOR DUCT AND PLENUM INSULATION SCHEDULE
A. Concealed duct insulation shall be one of the following:
1. Mineral-Fiber Blanket: 2 inches (50 mm) thick and 1.5-lb/cu. ft. nominal density.
B. Exposed duct shall be lined as per the metal ducts section.
";

    const WATER: &str = "SECTION 221116 - DOMESTIC WATER PIPING
3.1 PIPING APPLICATIONS
F. Aboveground domestic water piping, NPS 2 and smaller, shall be one of the following:
1. Hard copper tube, Type L; wrought-copper fittings.
2. PEX tube, NPS 1 and smaller.
3.6 HANGER AND SUPPORT INSTALLATION
C. Support vertical piping and tubing at base and at each floor.
E. Install hangers for copper tubing with the following maximum horizontal spacing and minimum rod
diameters:
1. NPS 3/4 and Smaller: 48 inches with 3/8-inch rod.
2. NPS 1 and NPS 1-1/4: 66 inches with 3/8-inch rod.
3. NPS 1-1/2 and NPS 2: 8 feet with 3/8-inch (10-mm) rod.
F. Install supports for vertical copper tubing every 9 feet.
";

    const DUCT_ACCESSORIES: &str = "SECTION 23 33 00 - AIR DUCT ACCESSORIES
2.4 FLEXIBLE CONNECTORS
A. Materials: Flame-retardant or noncombustible fabrics.
3.1 INSTALLATION
A. Install duct accessories according to applicable details.
B. Install flexible connectors to connect ducts to equipment.
END OF SECTION 23 33 00
";

    const HYDRONIC: &str = "SECTION 23 21 13 - HYDRONIC PIPING
3.2 INSTALLATION
A. Install flexible connectors at the pumps' suction and discharge.
END OF SECTION 23 21 13
";

    /// Q6938: the duct accessories section's call for flexible connectors at equipment, never a
    /// piping section's.
    #[test]
    fn a_duct_accessories_section_calls_flexible_connectors() {
        let mut d = DocRules::default();
        read_text(DUCT_ACCESSORIES, "x", &mut d);
        assert_eq!(d.flex_connectors, "spec 23 33 00 AIR DUCT ACCESSORIES: Install flexible connectors to connect ducts to equipment.", "{d:?}");
        assert!(d.sections.iter().any(|s| s.contains("AIR DUCT ACCESSORIES")), "{d:?}");
        let mut h = DocRules::default();
        read_text(HYDRONIC, "x", &mut h);
        assert!(h.flex_connectors.is_empty(), "{h:?}");
    }

    #[test]
    fn the_rules_load() {
        let r = rules();
        assert!(!r.hangers.code.tables.is_empty() && !r.insulation.local_words.is_empty() && !r.sizes.ips_od_in.is_empty(), "{r:?}");
    }

    #[test]
    fn numbers_read_as_a_spec_writes_them() {
        assert_eq!(thickness("a. 1-1/2 inches (38 mm) thick."), Some(1.5));
        assert_eq!(thickness("Flexible Elastomeric: 1/2 inch thick."), Some(0.5));
        assert_eq!(thickness("Water-Vapor Permeance: 0.05 perm at 43-mil dry film thickness."), None);
        assert_eq!(thickness("Aluminum, 0.020 inch thick."), None);
        assert_eq!(size_range("NPS 3/4 and Smaller: 60 inches"), Some((0.0, 0.75)));
        assert_eq!(size_range("NPS 1-1/4 and Larger: x"), Some((1.25, 0.0)));
        assert_eq!(size_range("NPS 3 to NPS 4: 10 feet"), Some((3.0, 4.0)));
        assert_eq!(size_range("NPS 2-1/2 (DN 65): 108 inches"), Some((2.5, 2.5)));
        assert_eq!(size_range("All Pipe Sizes: Insulation"), Some((0.0, 0.0)));
        assert_eq!(spacing_ft("NPS 3/4 and Smaller: 60 inches with 3/8-inch rod."), Some(5.0));
        assert_eq!(spacing_ft("NPS 3 to NPS 4: 10 feet with 1/2-inch rod."), Some(10.0));
        assert_eq!(rod_in("NPS 4 and NPS 5: 48 inches with 5/8-inchrod."), Some(0.625));
        assert_eq!(rod_in("NPS 1: 48 inches with 3/8-inch (10-mm) rod."), Some(0.375));
        assert_eq!(every_ft("Install supports for vertical copper tubing every 10 feet."), Some(10.0));
        assert!(is_running_line("SAMPLE PIPING INSULATION 220719 - 9"));
        assert!(!is_running_line("1. NPS 3/4 and Smaller: 60 inches"));
        assert_eq!(inch_label(1.5), "1-1/2\"");
        assert_eq!(inch_label(0.75), "3/4\"");
        assert_eq!(inch_label(2.0), "2\"");
    }

    #[test]
    fn the_insulation_schedule_is_read_per_service_and_size() {
        let mut d = DocRules::default();
        read_text(INSULATION, "x", &mut d);
        let cold: Vec<&InsRow> = d.insulation.iter().filter(|r| r.services.contains(&"cold".to_string())).collect();
        assert_eq!(cold.len(), 1, "{d:?}");
        assert_eq!((cold[0].thickness_in, cold[0].material.as_str(), cold[0].alternatives), (1.0, "Mineral-Fiber", 1));
        let hot: Vec<&InsRow> = d.insulation.iter().filter(|r| r.services.contains(&"hot".to_string())).collect();
        assert_eq!(hot.len(), 2, "{d:?}");
        assert_eq!((hot[0].max_in, hot[0].thickness_in), (1.0, 0.5));
        assert_eq!((hot[1].min_in, hot[1].thickness_in), (1.25, 1.5));
        assert!(d.insulation.iter().all(|r| !r.services.contains(&"sanitary".to_string())), "exposed stops are local: {d:?}");
        assert_eq!(d.local.len(), 1);
        assert!(d.sections.iter().any(|s| s.starts_with("22 07 19")), "{:?}", d.sections);
    }

    #[test]
    fn a_duct_schedule_naming_no_air_system_takes_the_rules_types() {
        let mut d = DocRules::default();
        read_text(DUCTS, "x", &mut d);
        assert_eq!(d.insulation.len(), 1, "{d:?}");
        let row = &d.insulation[0];
        assert_eq!((row.kind.as_str(), row.thickness_in, row.concealed, row.exposed), ("duct", 2.0, true, false));
        assert_eq!(row.services, vec!["supply".to_string(), "outside_air".to_string()]);
        assert!(!row.services_basis.is_empty());
    }

    #[test]
    fn hanger_tables_materials_and_risers_are_read() {
        let mut d = DocRules::default();
        read_text(WATER, "x", &mut d);
        let t = d.table_for("copper", "hot").expect("copper table");
        assert_eq!(t.rows.len(), 3, "{t:?}");
        assert_eq!((t.rows[1].min_in, t.rows[1].max_in, t.rows[1].spacing_ft), (1.0, 1.25, 5.5));
        assert_eq!(t.rows[2].rod_in, 0.375);
        assert_eq!(t.vertical_ft, Some(9.0));
        assert_eq!(t.services, vec!["cold".to_string(), "hot".to_string()]);
        assert!(d.materials.iter().any(|m| m.service == "cold" && m.material == "copper"), "{:?}", d.materials);
        assert!(!d.riser_each_floor.is_empty());
        let r = rules();
        assert_eq!(hanger_spacing(1.0, "copper", "cold", &d, r).0, 5.5);
        // Above the table: the code's.
        let (sp, _, src, from_doc) = hanger_spacing(4.0, "copper", "cold", &d, r);
        assert!(!from_doc && sp == 10.0, "{src}");
        // No document: the code's table for the rules' material.
        assert_eq!(hanger_spacing(1.0, "pvc", "sanitary", &DocRules::default(), r).0, 4.0);
    }

    #[test]
    fn a_whole_manual_is_read_section_by_section() {
        let mut d = DocRules::default();
        read_text(&format!("{INSULATION}\n{DUCTS}\n{WATER}"), "Project Manual", &mut d);
        assert_eq!(d.sections.len(), 3, "{:?}", d.sections);
        assert_eq!(d.insulation.len(), 4);
    }

    #[test]
    fn an_enumerator_on_its_own_line_starts_the_next_lines_paragraph() {
        let mut d = DocRules::default();
        let split = INSULATION.replace("A. Domestic Cold Water:", "A.\nDomestic Cold Water:").replace("a. Mineral-Fiber", "a.\nMineral-Fiber");
        read_text(&split, "x", &mut d);
        let cold: Vec<&InsRow> = d.insulation.iter().filter(|r| r.services.contains(&"cold".to_string())).collect();
        assert_eq!(cold.len(), 1, "{d:?}");
        assert_eq!(cold[0].thickness_in, 1.0);
    }

    #[test]
    fn outside_diameters_by_material() {
        let r = rules();
        assert!((pipe_od_in(1.0, "copper", r) - 1.125).abs() < 1e-9);
        assert!((pipe_od_in(2.0, "steel", r) - 2.375).abs() < 1e-9);
        assert!((pipe_od_in(3.0, "pvc", r) - 3.5).abs() < 1e-9);
    }

    #[test]
    fn hostile_text_reads_without_panicking() {
        let mut d = DocRules::default();
        for t in [
            "",
            "SECTION",
            "SECTION 2207",
            "3.1",
            "A.",
            "A. :",
            "1. NPS : thick",
            "a. -1/0 inch thick",
            "NPS NPS NPS",
            "every every",
            "rod rod",
            "(((( thick",
        ] {
            read_text(t, "", &mut d);
        }
        assert!(inches("1/0").is_none() && inches("-").is_none() && inches("1-").is_none());
    }
}
