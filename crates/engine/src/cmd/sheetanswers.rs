//! The job's answers channel (Q6836): everything the job reads off a sheet can be shown, corrected
//! and replayed through one form, the sheet-index answer of [`super::sheetcheck`] (`job.sheets.set`,
//! or `job.answer` on the checkpoint). Over Q6517's fields (type, level, title, discipline, scale,
//! plan view, not built, tables) an answer gives:
//! - `views`: what each rectangle of a mixed sheet is: its plan views (one region of the build each,
//!   with its own level) and the others (a detail, a section, a schedule, notes), whose contents are
//!   kept out of the reading as the rule data says for their kind;
//! - `not_linework`: a picked rectangle or a layer whose linework is no wall, no device or nothing;
//! - `registration`: two or more matching point pairs between this sheet (a trade's plan or an
//!   enlarged view) and the floor plan it lies on: the placer takes it over its own guesses;
//! - `symbols`: a legend symbol read off its picture: the drawing in a rectangle is a kind, with its
//!   mark and mounting (an entry of the set's symbol table, and a legend row for its mark).
//!
//! The job says how sure it is of each sheet's reading (each flag it raises weighs against it: rule
//! data `sheetanswers.json`). Below the bar the checkpoint is always asked, in auto mode too, with
//! the low readings' pictures: the job never builds on a reading it doubts without an answer.
//! Every answer is a learned rule in the job's drawing (the .cdy) with who gave it and when, is
//! replayed on a re-run, and carries to the next revision of the set (`job.start {answers_from}`)
//! when the revised sheet is the same sheet (number, title and discipline as read; the answers tied
//! to places on the page only when its paper is the same size).
//!
//! Rectangles and points are sheet inches from the page's lower-left corner, as in the packet.

use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::guided::{GuidedJob, SheetRegion, SheetScale, SheetSpan};
use super::sheetcheck::{Flag, NotLinework, RegPair, Registration, SheetCorrection, SymbolAnswer, ViewAnswer};
use cadaddy_mepfix::tagid::Sim;

const RULES: &str = include_str!("sheetanswers.json");

/// Rectangles one answer names for a sheet, at most (each list).
const MAX_ITEMS: usize = 200;
/// Point pairs a registration gives, at most.
const MAX_PAIRS: usize = 64;
/// Model objects looked at for one sheet's kept-out linework or symbol, at most.
const MAX_OBJECTS: usize = 5_000_000;
/// Questions `job.questions` lists, at most.
const MAX_LISTED: usize = 500;
/// Devices `job.sheets.review` lists for a sheet, at most (all are counted).
const MAX_REVIEW_DEVICES: usize = 100;
/// Pieces of one answered symbol's drawing, at most.
const MAX_SYMBOL_PIECES: usize = 64;

/// The answer form, as the packet and the commands say it.
pub const ANSWER_FORM: &str = "job.sheets.set {\"<number>\": {type?, level?, title?, discipline?, scale? (a note like 1/4\\\" = 1'-0\\\", or drawing inches a sheet inch), plan_view? [x0, y0, x1, y1], not_built?, tables? {panel_schedules?, fixture_schedule?, legend?, opening_schedule? [{kind: door|window, mark, width_in?, height_in?, type?, frame?, fire_rating?, hardware?, qty?}], finish_schedule? [{number, name?, floor?, base?, walls?, ceiling?, ceiling_ft?}]}, views? [{rect, is: plan|enlarged_plan|rcp|detail|section|elevation|schedule|legend|notes|key_plan|title_block|other, level?, title?}], not_linework? [{rect? | layer?, not: wall|device|any}], registration? {to: \"<plan sheet>\", pairs: [{sheet: [x, y], plan: [x, y]}, …], view? [x0, y0, x1, y1] (one view of the sheet, at its own scale)}, symbols? [{rect, kind, mark?, mounting?}]}, by?: agent|user|<name>} or job.answer on the checkpoint question with that object; \"Correct\" builds on the reading as it is. Rectangles and points are sheet inches from the page's lower-left corner";

/// The rule data (`sheetanswers.json`).
#[derive(Clone, Debug, Deserialize)]
pub struct Rules {
    /// The job asks, rather than builds, on a sheet reading less sure than this (0..1).
    pub confidence_bar: f64,
    /// How much each flag of [`super::sheetcheck::flags`] weighs against a reading (0..1).
    pub flag_weights: BTreeMap<String, f64>,
    /// A flag that weighs more when the set raises another (a plan read as no plan while a level
    /// has no floor plan).
    #[serde(default)]
    pub heavier_together: Vec<Together>,
    /// What a view rectangle of each kind is: `plan` (a region of the build), `any`, `wall` or
    /// `device` (kept out of the reading as `not_linework`), `none` (named only).
    pub view_kinds: BTreeMap<String, String>,
    /// What an answer may say linework is not, and what that keeps out.
    pub not_kinds: BTreeMap<String, String>,
    /// A straight piece this long (sheet inches) or longer is linework a wall could be read from.
    pub wall_min_sheet_in: f64,
    /// A piece no bigger than this (sheet inches) is a symbol's or lettering's.
    pub device_max_sheet_in: f64,
    /// Two papers within this (inches) each way are the same size.
    pub same_paper_in: f64,
    pub min_registration_pairs: usize,
    /// A registration's pairs must agree within this (sheet inches of the plan).
    pub registration_residual_sheet_in: f64,
}

/// A flag's weight when the set raises another flag too.
#[derive(Clone, Debug, Deserialize)]
pub struct Together {
    pub flag: String,
    pub when_set_has: String,
    pub weight: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            confidence_bar: 0.5,
            flag_weights: BTreeMap::new(),
            heavier_together: Vec::new(),
            view_kinds: BTreeMap::new(),
            not_kinds: BTreeMap::new(),
            wall_min_sheet_in: 0.5,
            device_max_sheet_in: 0.75,
            same_paper_in: 0.5,
            min_registration_pairs: 2,
            registration_residual_sheet_in: 0.25,
        }
    }
}

/// The rule data, read once.
pub fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

/// What the rule data says a view rectangle of kind `is` is (`plan`, `any`, `wall`, `device`,
/// `none`), `None` for a kind it doesn't know.
fn view_role(is: &str) -> Option<&'static str> {
    rules().view_kinds.get(is).map(String::as_str)
}

/// The view kinds an answer may name.
pub fn view_kinds() -> Vec<&'static str> {
    rules().view_kinds.keys().map(String::as_str).collect()
}

fn cut(t: &str, n: usize) -> String {
    t.chars().take(n).collect()
}

// ─── Parsing an answer ──────────────────────────────────────────────────────

/// Who an answer says gave it (`by`: `agent` by default, `user`, or a short name), checked.
pub(crate) fn answer_by(p: &Value) -> std::result::Result<String, String> {
    match p.get("by") {
        None | Some(Value::Null) => Ok("agent".into()),
        Some(Value::String(t)) => {
            let t = t.trim();
            if t.is_empty() || t.chars().count() > 40 || !t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ' | '.')) {
                return Err(format!(
                    "by '{}' must name who answers (agent, user or a name of 40 letters, digits, - or _ at most)",
                    t.chars().take(40).collect::<String>()
                ));
            }
            // (the job's own words for answers it took itself are not anyone's)
            if [super::guided::ASSUMED, "default", "go_on", "auto_guard", "carried"].contains(&t) {
                return Err(format!("by '{t}' is the job's own word for answers it took itself: name who answers (agent, user or a name)"));
            }
            Ok(t.to_string())
        }
        Some(other) => Err(format!("by must be text ({} given)", other.to_string().chars().take(30).collect::<String>())),
    }
}

/// A rectangle `[x0, y0, x1, y1]` in sheet inches on a page of `paper`.
pub(crate) fn parse_rect(v: &Value, paper: Option<[f64; 2]>, what: &str) -> std::result::Result<[f64; 4], String> {
    let r: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    let ok = <[f64; 4]>::try_from(r).ok().filter(|r| r.iter().all(|x| x.is_finite()) && r[2] > r[0] && r[3] > r[1] && r[0] >= -1.0 && r[1] >= -1.0);
    let Some(rect) = ok else {
        return Err(format!(
            "{what} must be [x0, y0, x1, y1] in sheet inches from the lower-left corner, x1 > x0 and y1 > y0 ({} given)",
            cut(&v.to_string(), 60)
        ));
    };
    if let Some([w, h]) = paper
        && (rect[2] > w + 1.0 || rect[3] > h + 1.0)
    {
        return Err(format!("{what} {} reaches off the {w}\" × {h}\" sheet", cut(&v.to_string(), 60)));
    }
    Ok(rect)
}

/// A point `[x, y]` in sheet inches on a page of `paper`.
fn parse_point(v: &Value, paper: Option<[f64; 2]>, what: &str) -> std::result::Result<[f64; 2], String> {
    let p: Vec<f64> = v.as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
    let Some(p) = <[f64; 2]>::try_from(p).ok().filter(|p| p.iter().all(|x| x.is_finite() && *x >= -1.0)) else {
        return Err(format!("{what} must be [x, y] in sheet inches from the lower-left corner ({} given)", cut(&v.to_string(), 40)));
    };
    if let Some([w, h]) = paper
        && (p[0] > w + 1.0 || p[1] > h + 1.0)
    {
        return Err(format!("{what} {} is off the {w}\" × {h}\" sheet", cut(&v.to_string(), 40)));
    }
    Ok(p)
}

fn list<'a>(v: &'a Value, what: &str, shape: &str) -> std::result::Result<&'a Vec<Value>, String> {
    let Some(a) = v.as_array() else { return Err(format!("{what} must be a list of {shape}")) };
    if a.is_empty() {
        return Err(format!("{what} is empty: give [{shape}, …]"));
    }
    if a.len() > MAX_ITEMS {
        return Err(format!("{what}: at most {MAX_ITEMS} ({} given)", a.len()));
    }
    Ok(a)
}

fn unknown_key(o: &serde_json::Map<String, Value>, known: &[&str], what: &str) -> std::result::Result<(), String> {
    match o.keys().find(|k| !known.contains(&k.as_str())) {
        Some(k) => Err(format!("{what}: '{}' is none of {}", cut(k, 30), known.join(", "))),
        None => Ok(()),
    }
}

/// `views`: `[{rect, is, level?, title?}]`.
pub(crate) fn parse_views(v: &Value, paper: Option<[f64; 2]>) -> std::result::Result<Vec<ViewAnswer>, String> {
    let mut out = Vec::new();
    for (i, x) in list(v, "views", "{rect, is, level?, title?}")?.iter().enumerate() {
        let what = format!("views[{i}]");
        let Some(o) = x.as_object() else { return Err(format!("{what} must be {{rect, is, level?, title?}}")) };
        unknown_key(o, &["rect", "is", key::LEVEL, "title"], &what)?;
        let rect = parse_rect(o.get("rect").unwrap_or(&Value::Null), paper, &format!("{what}.rect"))?;
        let is = o.get("is").and_then(Value::as_str).map(|t| t.trim().to_ascii_lowercase().replace(' ', "_")).unwrap_or_default();
        if view_role(&is).is_none() {
            return Err(format!("{what}.is '{}' is none of {}", cut(&is, 30), view_kinds().join(", ")));
        }
        let level = match o.get(key::LEVEL) {
            None | Some(Value::Null) => None,
            Some(Value::String(t)) => Some(super::sheetcheck::level_code(t).map_err(|e| format!("{what}: {e}"))?),
            Some(other) => return Err(format!("{what}.level must be text ({} given)", cut(&other.to_string(), 30))),
        };
        let title = o.get("title").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(|t| cut(t, 200));
        out.push(ViewAnswer { rect, is, level, title });
    }
    Ok(out)
}

/// The plan views of an answer's `views` (each `{rect, level, title}`), in its order.
pub(crate) fn plan_views(views: &[ViewAnswer]) -> Vec<Value> {
    views
        .iter()
        .filter(|v| view_role(&v.is) == Some("plan"))
        .map(|v| json!({"rect": v.rect, key::LEVEL: v.level, "title": v.title.clone().unwrap_or_else(|| format!("{} view (answer)", v.is.replace('_', " ")))}))
        .collect()
}

/// `not_linework`: `[{rect? | layer?, not}]`.
pub(crate) fn parse_not_linework(v: &Value, paper: Option<[f64; 2]>) -> std::result::Result<Vec<NotLinework>, String> {
    let mut out = Vec::new();
    let nots: Vec<&str> = rules().not_kinds.keys().map(String::as_str).collect();
    for (i, x) in list(v, "not_linework", "{rect? | layer?, not}")?.iter().enumerate() {
        let what = format!("not_linework[{i}]");
        let Some(o) = x.as_object() else { return Err(format!("{what} must be {{rect? | layer?, not}}")) };
        unknown_key(o, &["rect", "layer", "not"], &what)?;
        let rect = match o.get("rect") {
            None | Some(Value::Null) => None,
            Some(r) => Some(parse_rect(r, paper, &format!("{what}.rect"))?),
        };
        let layer = match o.get("layer") {
            None | Some(Value::Null) => None,
            Some(Value::String(t)) if !t.trim().is_empty() && t.chars().count() <= 255 => Some(t.trim().to_string()),
            Some(other) => return Err(format!("{what}.layer must be a layer's name ({} given)", cut(&other.to_string(), 30))),
        };
        if rect.is_none() && layer.is_none() {
            return Err(format!("{what}: give the rect or the layer the linework is in"));
        }
        let not = o.get("not").and_then(Value::as_str).map(|t| t.trim().to_ascii_lowercase()).unwrap_or_default();
        if !nots.contains(&not.as_str()) {
            return Err(format!("{what}.not '{}' is none of {}", cut(&not, 30), nots.join(", ")));
        }
        out.push(NotLinework { rect, layer, not });
    }
    Ok(out)
}

/// `registration`: `{to, pairs: [{sheet: [x, y], plan: [x, y]}]}` between the sheet `number` and
/// the plan sheet `to` (a sheet of the index, not itself). Its pairs must agree on one similarity
/// (a scale, a turn and a shift) within the rule data's residual.
pub(crate) fn parse_registration(
    v: &Value,
    number: &str,
    paper: Option<[f64; 2]>,
    known: &dyn Fn(&str) -> Option<String>,
    paper_of: &dyn Fn(&str) -> Option<[f64; 2]>,
) -> std::result::Result<Registration, String> {
    let Some(o) = v.as_object() else {
        return Err("registration must be {to: \"<plan sheet>\", pairs: [{sheet: [x, y], plan: [x, y]}, …]}".into());
    };
    unknown_key(o, &["to", "pairs", "view"], "registration")?;
    let to_given = o.get("to").and_then(Value::as_str).map(str::trim).unwrap_or("");
    let Some(to) = known(to_given) else {
        return Err(format!("registration.to '{}' is not a sheet of the set's index", cut(to_given, 40)));
    };
    let view = match o.get("view") {
        None | Some(Value::Null) => None,
        Some(r) => Some(parse_rect(r, paper, "registration.view")?),
    };
    if to.eq_ignore_ascii_case(number) && view.is_none() {
        return Err("registration.to is the sheet itself: name the plan it lies on (or give the view of the sheet it places)".into());
    }
    let min = rules().min_registration_pairs.max(2);
    let Some(a) = o.get("pairs").and_then(Value::as_array) else {
        return Err("registration.pairs must be a list of {sheet: [x, y], plan: [x, y]}".into());
    };
    if a.len() < min || a.len() > MAX_PAIRS {
        return Err(format!("registration.pairs: {min} to {MAX_PAIRS} matching points ({} given)", a.len()));
    }
    let plan_paper = paper_of(&to);
    let mut pairs = Vec::new();
    for (i, p) in a.iter().enumerate() {
        let what = format!("registration.pairs[{i}]");
        let Some(po) = p.as_object() else { return Err(format!("{what} must be {{sheet: [x, y], plan: [x, y]}}")) };
        unknown_key(po, &["sheet", "plan"], &what)?;
        let sheet = parse_point(po.get("sheet").unwrap_or(&Value::Null), paper, &format!("{what}.sheet"))?;
        let plan = parse_point(po.get("plan").unwrap_or(&Value::Null), plan_paper, &format!("{what}.plan"))?;
        pairs.push(RegPair { sheet, plan });
    }
    let sim = fit(&pairs).ok_or("registration.pairs: the points must be apart (at least two different points on each sheet)")?;
    let worst = pairs.iter().map(|p| dist(sim.apply(p.sheet), p.plan)).fold(0.0, f64::max);
    let tol = rules().registration_residual_sheet_in;
    if worst > tol {
        return Err(format!(
            "registration.pairs don't agree on one placement: a point lands {:.2}\" off its pair on {to} (at most {tol}\"); check each pair",
            worst
        ));
    }
    if let Some(v) = view
        && !pairs.iter().all(|p| inside(&v, p.sheet))
    {
        return Err("registration.pairs: each sheet point must lie in registration.view".into());
    }
    Ok(Registration { to, pairs, view })
}

fn fit(pairs: &[RegPair]) -> Option<Sim> {
    let p: Vec<([f64; 2], [f64; 2])> = pairs.iter().map(|p| (p.sheet, p.plan)).collect();
    Sim::least_squares(&p).filter(|s| s.scale().is_finite() && s.scale() > 1e-6)
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// `symbols`: `[{rect, kind, mark?, mounting?}]`.
pub(crate) fn parse_symbols(v: &Value, paper: Option<[f64; 2]>) -> std::result::Result<Vec<SymbolAnswer>, String> {
    let mut out = Vec::new();
    for (i, x) in list(v, "symbols", "{rect, kind, mark?, mounting?}")?.iter().enumerate() {
        let what = format!("symbols[{i}]");
        let Some(o) = x.as_object() else { return Err(format!("{what} must be {{rect, kind, mark?, mounting?}}")) };
        unknown_key(o, &["rect", key::KIND, "mark", key::MOUNTING], &what)?;
        let rect = parse_rect(o.get("rect").unwrap_or(&Value::Null), paper, &format!("{what}.rect"))?;
        let kind = o.get(key::KIND).and_then(Value::as_str).map(|t| t.trim().to_ascii_lowercase().replace([' ', '-'], "_")).unwrap_or_default();
        if kind.is_empty() || kind.chars().count() > 60 || !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("{what}.kind must be an object kind (like receptacle or smoke_detector), not '{}'", cut(&kind, 30)));
        }
        let mark = match o.get("mark") {
            None | Some(Value::Null) => None,
            Some(Value::String(t)) => {
                let m = t.trim().to_ascii_uppercase();
                if m.is_empty() || m.chars().count() > 12 || !m.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '/') {
                    return Err(format!("{what}.mark '{}' is not a type mark (12 letters or digits at most)", cut(t, 20)));
                }
                Some(m)
            }
            Some(other) => return Err(format!("{what}.mark must be text ({} given)", cut(&other.to_string(), 20))),
        };
        let mounting = o.get(key::MOUNTING).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()).map(|t| cut(t, 80));
        out.push(SymbolAnswer { rect, kind, mark, mounting });
    }
    Ok(out)
}

/// The legend rows answered symbols with a mark make: the mark and its line (`DUPLEX RECEPTACLE,
/// 18" AFF`), as a legend reads it.
pub(crate) fn symbol_legend_rows(symbols: &[SymbolAnswer]) -> Vec<(String, String)> {
    symbols
        .iter()
        .filter_map(|s| {
            let mark = s.mark.clone()?;
            let words = s.kind.replace('_', " ").to_ascii_uppercase();
            let line = match &s.mounting {
                Some(m) => format!("{words}, {}", m.to_ascii_uppercase()),
                None => words,
            };
            Some((mark, line))
        })
        .collect()
}

// ─── How sure the job is ────────────────────────────────────────────────────

fn weight(kind: &str) -> f64 {
    rules().flag_weights.get(kind).copied().filter(|w| w.is_finite()).map_or(0.0, |w| w.clamp(0.0, 1.0))
}

/// A flag's weight among the set's flags `all`: its own, or more when the set raises a flag the
/// rule data weighs it with (`heavier_together`).
fn weight_in(kind: &str, all: &[Flag]) -> f64 {
    rules()
        .heavier_together
        .iter()
        .filter(|t| t.flag == kind && t.weight.is_finite() && all.iter().any(|f| f.kind == t.when_set_has))
        .map(|t| t.weight.clamp(0.0, 1.0))
        .fold(weight(kind), f64::max)
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// How sure the job is of sheet `number`'s reading (0..1): one less the heaviest flag on it or on
/// a level it shows.
pub fn sheet_confidence(flags: &[Flag], number: &str, levels: &[String]) -> f64 {
    let base = |n: &str| n.split('/').next().unwrap_or(n).trim().to_ascii_uppercase();
    let heaviest = flags
        .iter()
        .filter(|f| {
            (!f.sheet.is_empty() && base(&f.sheet) == base(number))
                || (f.sheet.is_empty() && !f.level.is_empty() && levels.iter().any(|l| l.eq_ignore_ascii_case(&f.level)))
        })
        .map(|f| weight_in(f.kind, flags))
        .fold(0.0, f64::max);
    round2(1.0 - heaviest)
}

/// The job's bar: its own (`job.start {confidence_bar}`), else the rule data's.
pub fn bar(job: &GuidedJob) -> f64 {
    job.confidence_bar.filter(|b| b.is_finite()).unwrap_or(rules().confidence_bar).clamp(0.0, 1.0)
}

/// The readings below the job's bar: each flag that weighs the reading under it, with the sheet's
/// picture (the crop the question shows) and the correction that settles it.
pub fn below_bar(job: &GuidedJob) -> Vec<Value> {
    let bar = bar(job);
    let mut out = Vec::new();
    let all = super::sheetcheck::flags(job);
    for f in &all {
        let confidence = round2(1.0 - weight_in(f.kind, &all));
        if confidence >= bar {
            continue;
        }
        let picture = (!f.sheet.is_empty()).then(|| super::sheetcheck::sheet_picture(job, &f.sheet)).flatten();
        out.push(json!({
            "sheet": f.sheet,
            key::LEVEL: f.level,
            "flag": f.kind,
            key::CONFIDENCE: confidence,
            "says": f.says,
            "fix": f.fix,
            "picture": picture,
        }));
    }
    out
}

// ─── What answers keep out of the reading ──────────────────────────────────

/// One rectangle or layer an answer keeps (some of) out of a sheet's reading.
struct Zone {
    rect: Option<[f64; 4]>,
    layer: Option<String>,
    not: String,
    why: String,
}

fn zones(c: &SheetCorrection) -> Vec<Zone> {
    let mut out = Vec::new();
    for n in c.not_linework.iter().flatten() {
        out.push(Zone { rect: n.rect, layer: n.layer.clone(), not: n.not.clone(), why: format!("not {} (answer)", n.not) });
    }
    for v in c.views.iter().flatten() {
        if let Some(role @ ("any" | "wall" | "device")) = view_role(&v.is) {
            out.push(Zone {
                rect: Some(v.rect),
                layer: None,
                not: role.to_string(),
                why: format!("a {} rectangle (answer)", v.is.replace('_', " ")),
            });
        }
    }
    out
}

/// A sheet's drawing units a sheet inch and its lower-left corner on the drawing: its region's
/// width over its paper's.
fn placement(number: &str, regions: &[SheetRegion], scales: &[SheetScale]) -> Option<([f64; 2], f64, [f64; 4])> {
    let key = |n: &str| n.split('/').next().unwrap_or(n).trim().to_ascii_uppercase();
    let r = regions.iter().find(|r| key(&r.number) == key(number))?;
    let paper = scales.iter().find(|s| key(&s.sheet) == key(number)).and_then(|s| s.paper)?;
    let k = (r.rect[2] - r.rect[0]).abs() / paper[0];
    (k.is_finite() && k > 0.0).then_some(([r.rect[0].min(r.rect[2]), r.rect[1].min(r.rect[3])], k, r.rect))
}

fn to_drawing(o: [f64; 2], k: f64, r: [f64; 4]) -> [f64; 4] {
    [o[0] + r[0] * k, o[1] + r[1] * k, o[0] + r[2] * k, o[1] + r[3] * k]
}

fn inside(r: &[f64; 4], p: [f64; 2]) -> bool {
    p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3]
}

/// Whether an object of kind `k` is straight linework a wall could be read from.
fn straight(k: &cadaddy_doc::EntityKind) -> bool {
    use cadaddy_doc::EntityKind as K;
    matches!(k, K::Line(_) | K::LwPolyline(_) | K::Polyline3d(_) | K::Hatch(_) | K::Solid(_) | K::Trace(_) | K::MLine(_))
}

/// Whether an object of kind `k` is lettering or a symbol's block.
fn lettering(k: &cadaddy_doc::EntityKind) -> bool {
    use cadaddy_doc::EntityKind as K;
    matches!(k, K::Text(_) | K::MText(_) | K::AttDef(_) | K::Insert(_) | K::Leader(_) | K::MLeader(_) | K::Dimension(_) | K::Table(_))
}

/// Keeps out of the imported sheets what the answers say is not building (`not_linework`, and
/// the contents of `views` rectangles of a kind the rule data keeps out): the objects each sheet's
/// import made (`spans`) in the rectangle or on the layer, by what the answer says they are not.
/// Runs right after the import, before anything reads the sheets. One entry per sheet: what was
/// left out and why.
pub(crate) fn keep_out(
    d: &mut cadaddy_doc::Drawing,
    job: &GuidedJob,
    regions: &[SheetRegion],
    spans: &[SheetSpan],
    scales: &[SheetScale],
) -> Vec<Value> {
    let r = rules();
    let mut report = Vec::new();
    let key = |n: &str| n.split('/').next().unwrap_or(n).trim().to_ascii_uppercase();
    for (number, c) in super::sheetcheck::learned(job) {
        let zs = zones(&c);
        if zs.is_empty() {
            continue;
        }
        let Some((o, k, _)) = placement(&number, regions, scales) else {
            report.push(json!({"sheet": number, "left_out": 0, "note": "the sheet isn't imported (or its paper isn't known): nothing kept out"}));
            continue;
        };
        let ranges: Vec<(u64, u64)> = spans.iter().filter(|sp| key(&sp.sheet) == key(&number)).map(|sp| (sp.lo, sp.hi)).collect();
        let drawn: Vec<Option<[f64; 4]>> = zs.iter().map(|z| z.rect.map(|rr| to_drawing(o, k, rr))).collect();
        let (wall_min, device_max) = (r.wall_min_sheet_in * k, r.device_max_sheet_in * k);
        let mut gone: Vec<cadaddy_doc::Handle> = Vec::new();
        let mut by_why: BTreeMap<String, usize> = BTreeMap::new();
        for e in d.model.iter().take(MAX_OBJECTS) {
            let h = e.handle.0;
            if !ranges.iter().any(|(lo, hi)| h >= *lo && h < *hi) {
                continue;
            }
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            if b.is_empty() {
                continue;
            }
            let mid = b.center();
            let size = (b.max.x - b.min.x).max(b.max.y - b.min.y);
            for (z, rr) in zs.iter().zip(&drawn) {
                let here =
                    rr.is_some_and(|rr| inside(&rr, [mid.x, mid.y])) || z.layer.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(&e.common.layer));
                if !here {
                    continue;
                }
                let out = match z.not.as_str() {
                    "any" => true,
                    "wall" => straight(&e.kind) && size >= wall_min,
                    "device" => lettering(&e.kind) || size <= device_max,
                    _ => false,
                };
                if out {
                    gone.push(e.handle);
                    *by_why.entry(z.why.clone()).or_default() += 1;
                    break;
                }
            }
        }
        let n = gone.len();
        for h in gone {
            d.remove_entity(h);
        }
        report.push(json!({"sheet": number, "left_out": n, "why": by_why}));
    }
    report
}

// ─── Registration ───────────────────────────────────────────────────────────

/// A registration an answer gave, on the drawing: the sheet's rectangle and where its points go.
#[derive(Clone, Debug)]
pub(crate) struct AnsweredReg {
    pub sheet: String,
    pub onto: String,
    pub rect: [f64; 4],
    pub sim: Sim,
    /// It places one view of the sheet.
    pub view: bool,
}

/// The answered registrations as the drawing places the sheets (each sheet's pairs mapped through
/// its region and its plan's), ready for the placer.
pub(crate) fn registrations(job: &GuidedJob) -> Vec<AnsweredReg> {
    let mut out = Vec::new();
    for (number, c) in super::sheetcheck::learned(job) {
        let Some(reg) = c.registration else { continue };
        let (Some((o, k, rect)), Some((po, pk, _))) =
            (placement(&number, &job.sheet_regions, &job.sheet_scales), placement(&reg.to, &job.sheet_regions, &job.sheet_scales))
        else {
            continue;
        };
        let pairs: Vec<([f64; 2], [f64; 2])> =
            reg.pairs.iter().map(|p| ([o[0] + p.sheet[0] * k, o[1] + p.sheet[1] * k], [po[0] + p.plan[0] * pk, po[1] + p.plan[1] * pk])).collect();
        if let Some(sim) = Sim::least_squares(&pairs) {
            // (a registration of one view places only what lies in it)
            let rect = match reg.view {
                Some(v) => to_drawing(o, k, v),
                None => [rect[0].min(rect[2]), rect[1].min(rect[3]), rect[0].max(rect[2]), rect[1].max(rect[3])],
            };
            out.push(AnsweredReg { sheet: number, onto: reg.to, rect, sim, view: reg.view.is_some() });
        }
    }
    // A view's registration before its sheet's.
    out.sort_by_key(|r| !r.view);
    out
}

/// The placer with the answered registrations over it: a point on an answered sheet goes where
/// its answer puts it; any other point as `place` puts it.
pub(crate) fn with_registrations<F>(regs: Vec<AnsweredReg>, place: F) -> impl Fn([f64; 2], &str) -> Option<Sim> + 'static
where
    F: Fn([f64; 2], &str) -> Option<Sim> + 'static,
{
    move |p: [f64; 2], level: &str| match regs.iter().find(|r| inside(&r.rect, p)) {
        Some(r) => Some(r.sim),
        None => place(p, level),
    }
}

// ─── Answered schedules ─────────────────────────────────────────────────────

/// The door and window schedule rows the answers gave, every sheet's.
pub(crate) fn answered_openings(job: &GuidedJob) -> Vec<cadaddy_walk3d::ScheduleRow> {
    super::sheetcheck::answered_tables(job).into_iter().flat_map(|(_, t)| t.opening_schedule).collect()
}

/// Puts answered door and window rows over a schedule's: a row of the same kind and mark is
/// replaced, another added. How many it put in.
pub(crate) fn merge_openings(sched: &mut cadaddy_walk3d::Schedule, rows: Vec<cadaddy_walk3d::ScheduleRow>) -> usize {
    let n = rows.len();
    for r in rows {
        match sched.rows.iter_mut().find(|x| x.kind == r.kind && x.mark.trim().eq_ignore_ascii_case(r.mark.trim())) {
            Some(x) => *x = r,
            None => sched.rows.push(r),
        }
    }
    n
}

/// Puts the answered room finish rows over the ones read: a room of the same number is replaced,
/// another added. How many it put in.
pub(crate) fn merge_finishes(job: &GuidedJob, read: &mut Vec<super::finishsched::RoomRow>) -> usize {
    let rows: Vec<super::finishsched::RoomRow> = super::sheetcheck::answered_tables(job).into_iter().flat_map(|(_, t)| t.finish_schedule).collect();
    let n = rows.len();
    for r in rows {
        match read.iter_mut().find(|x| x.number.trim().eq_ignore_ascii_case(r.number.trim())) {
            Some(x) => *x = r,
            None => read.push(r),
        }
    }
    n
}

// ─── Legend symbols ─────────────────────────────────────────────────────────

/// The answered legend symbols as entries of the set's symbol table: each one's drawing (the
/// pieces of the sheet's objects lying in its rectangle, about their middle), its kind, and its
/// mark and mounting as a keyed line. A rectangle holding no drawing is no entry.
pub(crate) fn symbol_entries(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<super::symtable::Entry> {
    let key = |n: &str| n.split('/').next().unwrap_or(n).trim().to_ascii_uppercase();
    let mut out = Vec::new();
    for (number, c) in super::sheetcheck::learned(job) {
        let Some(symbols) = c.symbols.as_ref().filter(|s| !s.is_empty()) else { continue };
        let Some((o, k, rect)) = placement(&number, &job.sheet_regions, &job.sheet_scales) else { continue };
        let ranges: Vec<(u64, u64)> = job.sheet_spans.iter().filter(|sp| key(&sp.sheet) == key(&number)).map(|sp| (sp.lo, sp.hi)).collect();
        for (i, s) in symbols.iter().enumerate() {
            let r = to_drawing(o, k, s.rect);
            let tol = 0.02 * k;
            let mut pieces: Vec<super::unitmarks::Piece> = Vec::new();
            for e in d.model.iter().take(MAX_OBJECTS) {
                let h = e.handle.0;
                if !ranges.iter().any(|(lo, hi)| h >= *lo && h < *hi) || lettering(&e.kind) && !matches!(e.kind, cadaddy_doc::EntityKind::Insert(_)) {
                    continue;
                }
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                if b.is_empty() || b.min.x < r[0] - tol || b.min.y < r[1] - tol || b.max.x > r[2] + tol || b.max.y > r[3] + tol {
                    continue;
                }
                if matches!(e.kind, cadaddy_doc::EntityKind::Insert(_)) {
                    for part in super::modify::explode_kind(d, e).unwrap_or_default().iter().take(MAX_SYMBOL_PIECES) {
                        super::unitmarks::pieces(&part.kind, &mut pieces);
                    }
                } else {
                    super::unitmarks::pieces(&e.kind, &mut pieces);
                }
                if pieces.len() > MAX_SYMBOL_PIECES {
                    break;
                }
            }
            pieces.truncate(MAX_SYMBOL_PIECES);
            let strokes = centred(&pieces);
            if strokes.is_empty() {
                continue;
            }
            let rows = symbol_legend_rows(std::slice::from_ref(s));
            let name = match &s.mark {
                Some(m) => format!("{m} {}", s.kind.replace('_', " ")),
                None => s.kind.replace('_', " "),
            };
            out.push(super::symtable::Entry {
                id: format!("answer:{}:{}", key(&number), i + 1),
                name,
                kind: s.kind.clone(),
                strokes,
                text_h: 0.0,
                upi: Some(k),
                sheet_w: Some((rect[2] - rect[0]).abs()),
                origin: "answer".into(),
                source: format!("answer on sheet {number}, symbol {}{}", i + 1, if c.by.is_empty() { String::new() } else { format!(" ({})", c.by) }),
                confirmed: if c.by == "user" { "user" } else { "agent" }.into(),
                keys: rows
                    .into_iter()
                    .map(|(mark, line)| super::symtable::Key { mark, line, table: "answer".into(), sheet: number.clone() })
                    .collect(),
                ..super::symtable::Entry::default()
            });
        }
    }
    out
}

/// A drawing's pieces as strokes about the middle of their box.
fn centred(pieces: &[super::unitmarks::Piece]) -> Vec<super::symtable::Stroke> {
    use super::unitmarks::Piece;
    let b = pieces.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |a, p| {
        let q = match *p {
            Piece::Seg(a, b) => [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)],
            Piece::Round(c, r) => [c.x - r, c.y - r, c.x + r, c.y + r],
        };
        [a[0].min(q[0]), a[1].min(q[1]), a[2].max(q[2]), a[3].max(q[3])]
    });
    if !b.iter().all(|v| v.is_finite()) {
        return Vec::new();
    }
    let m = cadaddy_geom::Vec2::new(0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3]));
    pieces
        .iter()
        .map(|p| match *p {
            Piece::Seg(a, b) => super::symtable::Stroke::of(&Piece::Seg(a - m, b - m)),
            Piece::Round(c, r) => super::symtable::Stroke::of(&Piece::Round(c - m, r)),
        })
        .collect()
}

// ─── Carrying answers to a revision ─────────────────────────────────────────

/// The sheet corrections an earlier job learned: from its drawing (`.cdy`, its checkpoint or its
/// finished model) or its job state as JSON (`{"guided_job": {...}}` or `{"rules": [...]}`).
pub(crate) fn read_earlier(path: &str) -> std::result::Result<BTreeMap<String, SheetCorrection>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = path;
        Err("answers_from: files can't be read on the web".into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let bytes = std::fs::read(path).map_err(|e| format!("answers_from: can't read {}: {e}", cut(path, 200)))?;
        let state: Value = if bytes.first().is_some_and(|b| *b == b'{') {
            serde_json::from_slice(&bytes).map_err(|e| format!("answers_from: {} is no job state ({e})", cut(path, 200)))?
        } else {
            let d = cadaddy_io::cdy::read_cdy(&bytes).map_err(|e| format!("answers_from: {} is no CADaddy drawing ({e})", cut(path, 200)))?;
            let text = (*d.agent).clone().unwrap_or_default();
            serde_json::from_str(&text).unwrap_or(Value::Null)
        };
        let rules = state
            .get("guided_job")
            .and_then(|g| g.get("rules"))
            .or_else(|| state.get("rules"))
            .and_then(Value::as_array)
            .ok_or_else(|| format!("answers_from: {} holds no job (no answers to carry)", cut(path, 200)))?;
        Ok(rules
            .iter()
            .filter_map(|r| {
                let n = r.get("key")?.as_str()?.strip_prefix(super::sheetcheck::RULE_PREFIX)?;
                let c: SheetCorrection = serde_json::from_str(r.get("value")?.as_str()?).ok()?;
                Some((n.to_string(), c))
            })
            .collect())
    }
}

/// Words of a title, for a revision's sheet to match the earlier one's.
fn norm(t: &str) -> String {
    t.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Carries the earlier job's answers ([`GuidedJob::carry_in`]) to this set's sheets: a sheet of
/// the same number, read with the same title and discipline, takes them (those tied to places on
/// the page only when its paper is the same size); another sheet doesn't, and is said why. An
/// answer this job gave itself wins. Taken once (the learned rules keep them on re-runs).
pub(crate) fn carry(job: &mut GuidedJob) -> Value {
    if job.carry_in.is_empty() {
        return Value::Null;
    }
    let earlier = std::mem::take(&mut job.carry_in);
    let from = job.carry_from.clone();
    let from_name = std::path::Path::new(&from).file_name().map_or_else(|| from.clone(), |n| n.to_string_lossy().to_string());
    let sheets: Vec<Value> = job.index.as_ref().and_then(|i| i.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let base = |n: &str| n.split('/').next().unwrap_or(n).trim().to_ascii_uppercase();
    let same_paper = rules().same_paper_in;
    let known = super::sheetcheck::learned(job);
    let (mut carried, mut not_carried) = (Vec::new(), Vec::new());
    for (number, c) in earlier {
        let Some(sh) = sheets.iter().find(|s| s.get("number").and_then(Value::as_str).is_some_and(|n| base(n) == base(&number))) else {
            not_carried.push(json!({"sheet": number, "why": "no sheet of that number in this set"}));
            continue;
        };
        let read = c.read_as.clone().unwrap_or_default();
        let now_title = sh.get("title").and_then(Value::as_str).unwrap_or("");
        let now_disc = sh.get("discipline").and_then(Value::as_str).unwrap_or("");
        if !read.title.is_empty() && norm(&read.title) != norm(now_title) {
            not_carried.push(json!({"sheet": number, "why": format!("its title reads \"{}\" now, \"{}\" then: another sheet", cut(now_title, 80), cut(&read.title, 80))}));
            continue;
        }
        if !read.discipline.is_empty() && !now_disc.is_empty() && !read.discipline.eq_ignore_ascii_case(now_disc) {
            not_carried.push(json!({"sheet": number, "why": format!("its discipline reads {now_disc} now, {} then", read.discipline)}));
            continue;
        }
        let paper_now = super::sheetcheck::sheet_paper_of(job, &number);
        let same = match (read.paper, paper_now) {
            (Some(a), Some(b)) => (a[0] - b[0]).abs() <= same_paper && (a[1] - b[1]).abs() <= same_paper,
            _ => false,
        };
        let had = c.fields();
        let mut c = if same { c } else { c.without_places() };
        let dropped: Vec<&str> = had.iter().filter(|f| !c.fields().contains(f)).copied().collect();
        if c.fields().is_empty() {
            not_carried.push(json!({"sheet": number, "why": "its answers are all places on a page of another size"}));
            continue;
        }
        let was_by = if c.by.is_empty() { "answer".to_string() } else { c.by.clone() };
        c.carried_from = format!("{from_name} ({was_by})");
        c.by = "carried".into();
        c.read_as = Some(super::sheetcheck::ReadAs { title: now_title.to_string(), discipline: now_disc.to_string(), paper: paper_now });
        if let Some(own) = known.iter().find(|(n, _)| base(n) == base(&number)).map(|(_, k)| k.clone()) {
            c.merge(own);
        }
        let value = serde_json::to_string(&c).unwrap_or_default();
        job.learn_rule(&format!("{}{number}", super::sheetcheck::RULE_PREFIX), &value, "carried", super::guided::StageName::Classify);
        carried.push(json!({"sheet": number, "fields": c.fields(), "dropped": dropped, "was_by": was_by}));
    }
    json!({"from": from, "carried": carried, "not_carried": not_carried})
}

// ─── Listing and review ─────────────────────────────────────────────────────

/// Every question the job asked (open ones first; answered ones too with `all`), each with its
/// evidence: the crop picture, the sheet, the values, whether it is always asked.
pub(crate) fn questions(job: &GuidedJob, all: bool) -> Value {
    let mut open = Vec::new();
    let mut answered = Vec::new();
    for st in &job.stages {
        for q in st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter()) {
            let ev = q.evidence.as_ref();
            let v = json!({
                "id": q.id,
                "stage": q.stage.label_str(),
                "question": q.question,
                "why": q.why,
                "choices": q.choices,
                "default": q.default,
                key::KIND: q.kind,
                "always_asked": job.always_ask.contains(&q.id),
                "crop": ev.and_then(|e| e.crop_png_path.clone()),
                "sheet": ev.and_then(|e| e.sheet.clone()),
                "evidence": ev,
                "answer": q.answer,
                "answered_by": q.answered_by,
                "answered_at": q.answered_at,
            });
            if q.answer.is_none() {
                open.push(v);
            } else if all {
                answered.push(v);
            }
        }
    }
    let total = open.len() + answered.len();
    let open_n = open.len();
    open.extend(answered);
    open.truncate(MAX_LISTED);
    json!({
        "open": open_n,
        "listed": open.len(),
        "total": total,
        "questions": open,
        "answer": "job.answer {id, answer, by?} (many: {answers: [{id, answer}, …]}); the sheet index's corrections: job.sheets.set",
    })
}

/// Everything the job read on sheet `number`, for one review: its index entry (type, level,
/// title, discipline), the page as classify read it (paper, scale and its source, views with their
/// rectangles, the tables, its picture), how sure the job is and the flags, the answers given (who,
/// when, carried from), what the answers kept out of its reading, its import (scale, regions and
/// their levels and views), the devices read on it, its registration onto the plans, and the open
/// questions about it. And the form an answer takes.
pub(crate) fn review(job: &GuidedJob, number: &str) -> std::result::Result<Value, String> {
    let base = |n: &str| n.split('/').next().unwrap_or(n).trim().to_ascii_uppercase();
    let want = base(number);
    let sheets: Vec<Value> = job.index.as_ref().and_then(|i| i.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let Some(entry) = sheets.iter().find(|s| s.get("number").and_then(Value::as_str).is_some_and(|n| base(n) == want)).cloned() else {
        let some: Vec<&str> = sheets.iter().filter_map(|s| s.get("number").and_then(Value::as_str)).take(12).collect();
        return Err(format!("sheet '{}' is not in the job's sheet index ({} sheets: {})", cut(number, 40), sheets.len(), some.join(", ")));
    };
    let page = super::sheetcheck::sheet_page_of(job, number).cloned();
    let flags = super::sheetcheck::flags(job);
    let levels: Vec<String> =
        entry.get("levels").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let mine: Vec<&Flag> = flags
        .iter()
        .filter(|f| {
            (!f.sheet.is_empty() && base(&f.sheet) == want) || (f.sheet.is_empty() && levels.iter().any(|l| l.eq_ignore_ascii_case(&f.level)))
        })
        .collect();
    let answered = super::sheetcheck::learned(job).into_iter().find(|(n, _)| base(n) == want).map(|(_, c)| c);
    let rule = job.rules.iter().find(|r| r.key.strip_prefix(super::sheetcheck::RULE_PREFIX).is_some_and(|n| base(n) == want));
    let devices: Vec<&super::readers::ReadDevice> = job.devices.iter().filter(|dv| base(&dv.sheet) == want).collect();
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    for dv in &devices {
        *by_kind.entry(if dv.kind.as_str().trim().is_empty() { Kind::Unknown.to_string() } else { dv.kind.to_string() }).or_default() += 1;
    }
    let open: Vec<Value> = job
        .stages
        .iter()
        .flat_map(|st| st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter()))
        .filter(|q| q.answer.is_none() && q.evidence.as_ref().and_then(|e| e.sheet.as_deref()).is_some_and(|s| base(s) == want))
        .map(|q| json!({"id": q.id, "question": q.question}))
        .collect();
    let placed: Vec<Value> = job
        .device_placement
        .iter()
        .flat_map(|p| p.sheets.iter())
        .filter(|p| base(&p.sheet) == want)
        .map(|p| json!({key::LEVEL: p.level, "transform": p.transform, "scale": p.scale, "turn_deg": p.turn_deg, "why": p.why, "devices": p.devices.len()}))
        .collect();
    let answered_reg = registrations(job).into_iter().find(|r| base(&r.sheet) == want).map(
        |r| json!({"onto": r.onto, "scale": r.sim.scale(), "turn_deg": r.sim.rotation_deg(), "transform": [r.sim.a, r.sim.b, r.sim.tx, r.sim.ty]}),
    );
    Ok(json!({
        "sheet": entry.get("number"),
        "reading": {
            "title": entry.get("title"),
            "type": entry.get("type"),
            "discipline": entry.get("discipline"),
            key::LEVEL: entry.get(key::LEVEL),
            "levels": entry.get("levels"),
            "level_source": entry.get("level_source"),
            "corrected": entry.get("corrected"),
            "not_built": entry.get("not_built"),
            "plan_view": entry.get("plan_view"),
            "plan_views": entry.get("plan_views"),
        },
        "page": page,
        key::CONFIDENCE: sheet_confidence(&flags, number, &levels),
        "confidence_bar": bar(job),
        "flags": mine,
        "answers": answered.as_ref().map(|c| json!({"given": c, "fields": c.fields(), "by": c.by, "at": c.at, "carried_from": c.carried_from, "from_question": rule.map(|r| r.from_question.clone())})),
        "kept_out": job.kept_out.iter().filter(|k| k.get("sheet").and_then(Value::as_str).is_some_and(|n| base(n) == want)).collect::<Vec<_>>(),
        "import": {
            "scale": job.sheet_scales.iter().find(|s| base(&s.sheet) == want),
            "regions": job.sheet_regions.iter().filter(|r| base(&r.number) == want).map(|r| json!({key::LEVEL: r.level, "levels": r.levels, key::KIND: r.kind, "rect": r.rect, "view": r.view, "not_built": r.not_built})).collect::<Vec<_>>(),
        },
        "tables_answered": super::sheetcheck::answered_tables(job).into_iter().find(|(n, _)| base(n) == want).map(|(_, t)| t),
        "devices": {
            "count": devices.len(),
            "by_kind": by_kind,
            "listed": devices.iter().take(MAX_REVIEW_DEVICES).map(|dv| json!({key::KIND: dv.kind, "tag": dv.tag, "at": dv.at, key::LEVEL: dv.level})).collect::<Vec<_>>(),
        },
        "registration": {"answered": answered_reg, "placed": placed},
        "open_questions": open,
        "answer": ANSWER_FORM,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_data_reads_and_names_every_flag_the_checkpoint_raises() {
        let r: Rules = serde_json::from_str(RULES).expect("sheetanswers.json reads");
        for k in
            ["plan_title_not_plan", "plan_at_paper_size", "no_floor_plan", "plan_off_scale", "mixed_sheet", "trade_plan_no_level", "table_no_rows"]
        {
            assert!(r.flag_weights.contains_key(k), "{k}");
        }
        assert!(r.view_kinds.values().all(|v| matches!(v.as_str(), "plan" | "any" | "wall" | "device" | "none")), "{:?}", r.view_kinds);
        assert!(r.not_kinds.contains_key("any") && r.not_kinds.contains_key("wall") && r.not_kinds.contains_key("device"));
        assert!(r.confidence_bar > 0.0 && r.confidence_bar < 1.0);
    }

    #[test]
    fn a_registration_whose_pairs_agree_is_one_similarity_and_one_that_doesnt_is_refused() {
        let known = |n: &str| (n.eq_ignore_ascii_case("A-101") || n.eq_ignore_ascii_case("E-101")).then(|| n.to_ascii_uppercase());
        let paper = |_: &str| Some([36.0, 24.0]);
        // The trade sheet is the plan shifted 2" right and 1" up.
        let good = json!({"to": "a-101", "pairs": [{"sheet": [3.0, 2.0], "plan": [1.0, 1.0]}, {"sheet": [23.0, 2.0], "plan": [21.0, 1.0]}, {"sheet": [23.0, 16.0], "plan": [21.0, 15.0]}]});
        let r = parse_registration(&good, "E-101", Some([36.0, 24.0]), &known, &paper).expect("agrees");
        assert_eq!(r.to, "A-101");
        let s = fit(&r.pairs).expect("fit");
        assert!((s.scale() - 1.0).abs() < 1e-9 && (s.tx + 2.0).abs() < 1e-9 && (s.ty + 1.0).abs() < 1e-9, "{s:?}");
        for (bad, says) in [
            (json!({"to": "A-101", "pairs": [{"sheet": [3.0, 2.0], "plan": [1.0, 1.0]}]}), "matching points"),
            (json!({"to": "Z-9", "pairs": []}), "not a sheet"),
            (json!({"to": "E-101", "pairs": []}), "the sheet itself"),
            (json!({"to": "A-101", "pairs": [{"sheet": [3.0, 2.0], "plan": [1.0, 1.0]}, {"sheet": [3.0, 2.0], "plan": [1.0, 1.0]}]}), "apart"),
            (
                json!({"to": "A-101", "pairs": [{"sheet": [3.0, 2.0], "plan": [1.0, 1.0]}, {"sheet": [23.0, 2.0], "plan": [21.0, 1.0]}, {"sheet": [23.0, 16.0], "plan": [25.0, 15.0]}]}),
                "don't agree",
            ),
            (json!({"to": "A-101", "pairs": [{"sheet": [3.0], "plan": [1.0, 1.0]}, {"sheet": [9.0, 2.0], "plan": [7.0, 1.0]}]}), "must be [x, y]"),
            (json!({"to": "A-101", "pairs": [{"sheet": [99.0, 2.0], "plan": [1.0, 1.0]}, {"sheet": [9.0, 2.0], "plan": [7.0, 1.0]}]}), "off the"),
            (
                json!({"to": "A-101", "pairs": [{"sheet": [9.0, 2.0], "plan": [1.0, 1.0], "z": 1}, {"sheet": [9.0, 2.0], "plan": [7.0, 1.0]}]}),
                "none of",
            ),
            (json!("A-101"), "registration must be"),
        ] {
            let e = parse_registration(&bad, "E-101", Some([36.0, 24.0]), &known, &paper).expect_err("refused");
            assert!(e.contains(says), "{bad} → {e}");
        }
    }

    #[test]
    fn views_linework_and_symbols_are_checked_and_never_panic() {
        let paper = Some([36.0, 24.0]);
        let v = parse_views(&json!([{"rect": [1, 1, 20, 20], "is": "plan", "level": "Level 3"}, {"rect": [22, 1, 30, 10], "is": "Detail"}]), paper)
            .expect("views");
        assert_eq!((v[0].level.as_deref(), v[1].is.as_str()), (Some("3"), "detail"));
        assert_eq!(plan_views(&v).len(), 1);
        let n = parse_not_linework(&json!([{"rect": [1, 1, 5, 5], "not": "wall"}, {"layer": "A-FURN", "not": "any"}]), paper).expect("linework");
        assert_eq!(n.len(), 2);
        let s = parse_symbols(&json!([{"rect": [30, 20, 30.5, 20.5], "kind": "Smoke Detector", "mark": "sd", "mounting": "ceiling"}]), paper)
            .expect("symbols");
        assert_eq!((s[0].kind.as_str(), s[0].mark.as_deref()), ("smoke_detector", Some("SD")));
        assert_eq!(symbol_legend_rows(&s), [("SD".to_string(), "SMOKE DETECTOR, CEILING".to_string())]);
        for (bad, says) in [
            (parse_views(&json!([{"rect": [1, 1, 20, 20], "is": "castle"}]), paper).err(), "is none of"),
            (parse_views(&json!([{"rect": [20, 1, 1, 20], "is": "plan"}]), paper).err(), "must be [x0"),
            (parse_views(&json!([{"rect": [1, 1, 50, 20], "is": "plan"}]), paper).err(), "reaches off"),
            (parse_views(&json!([]), paper).err(), "is empty"),
            (parse_views(&json!({"rect": 1}), paper).err(), "must be a list"),
            (parse_views(&json!([{"rect": [1, 1, 2, 2], "is": "plan", "level": "!!"}]), paper).err(), "not a level code"),
            (parse_not_linework(&json!([{"not": "wall"}]), paper).err(), "rect or the layer"),
            (parse_not_linework(&json!([{"rect": [1, 1, 2, 2], "not": "door"}]), paper).err(), "is none of"),
            (parse_not_linework(&json!([{"layer": "", "not": "any"}]), paper).err(), "layer's name"),
            (parse_symbols(&json!([{"rect": [1, 1, 2, 2], "kind": "!!"}]), paper).err(), "object kind"),
            (parse_symbols(&json!([{"rect": [1, 1, 2, 2], "kind": "receptacle", "mark": "TOO-LONG-A-MARK"}]), paper).err(), "type mark"),
        ] {
            let e = bad.expect("refused");
            assert!(e.contains(says), "{e} / {says}");
        }
    }

    use super::super::guided::{JobGoal, SheetView, StageName};
    use cadaddy_doc::{Common, EntityKind, Line, Space};
    use cadaddy_geom::Vec3;

    /// A job of two imported sheets side by side, 36" × 24" at 48 drawing inches a sheet inch: the
    /// plan `A-1` at x 0, the trade sheet `E-1` at x 2000; the answers `corrections` learned.
    fn two_sheets(corrections: Value) -> GuidedJob {
        let mut job = GuidedJob::new("/prints", JobGoal::Bim);
        for (n, x0) in [("A-1", 0.0), ("E-1", 2000.0)] {
            job.sheet_regions.push(SheetRegion {
                number: n.into(),
                level: "1".into(),
                discipline: n.get(..1).unwrap_or("").into(),
                kind: "plan".into(),
                rect: [x0, 0.0, x0 + 36.0 * 48.0, 24.0 * 48.0],
                area: None,
                title_block: None,
                not_built: String::new(),
                levels: Vec::new(),
                view: None::<SheetView>,
            });
            job.sheet_scales.push(SheetScale {
                sheet: n.into(),
                kind: "plan".into(),
                scale: 48.0,
                source: "note".into(),
                plan_scale: None,
                paper: Some([36.0, 24.0]),
            });
        }
        if let Some(o) = corrections.as_object() {
            for (n, c) in o {
                let c: SheetCorrection = serde_json::from_value(c.clone()).expect("correction");
                job.learn_rule(
                    &format!("{}{n}", super::super::sheetcheck::RULE_PREFIX),
                    &serde_json::to_string(&c).expect("json"),
                    "Q-classify-1",
                    StageName::Classify,
                );
            }
        }
        job
    }

    fn line(d: &mut cadaddy_doc::Drawing, a: [f64; 2], b: [f64; 2], layer: &str) -> cadaddy_doc::Handle {
        let c = Common { layer: layer.into(), ..Common::default() };
        d.add(&Space::Model, c, EntityKind::Line(Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) })).expect("line")
    }

    #[test]
    fn an_answered_registration_places_its_sheets_points_and_leaves_the_rest_to_the_placer() {
        // E-1's sheet point (3, 2) is A-1's (1, 1); (23, 16) is (21, 15): shifted 2" and 1".
        let job = two_sheets(
            json!({"E-1": {"registration": {"to": "A-1", "pairs": [{"sheet": [3.0, 2.0], "plan": [1.0, 1.0]}, {"sheet": [23.0, 16.0], "plan": [21.0, 15.0]}]}}}),
        );
        let regs = registrations(&job);
        assert_eq!(regs.len(), 1);
        let place = with_registrations(regs, |_: [f64; 2], _: &str| None);
        // A point of E-1 on the drawing (sheet (10, 10)) lands on A-1's sheet (8, 9).
        let at = [2000.0 + 10.0 * 48.0, 10.0 * 48.0];
        let q = place(at, "1").expect("answered").apply(at);
        assert!((q[0] - 8.0 * 48.0).abs() < 1e-6 && (q[1] - 9.0 * 48.0).abs() < 1e-6, "{q:?}");
        // A point on A-1 is the placer's (none here).
        assert!(place([10.0 * 48.0, 10.0 * 48.0], "1").is_none());
    }

    #[test]
    fn a_registration_of_one_view_places_only_that_view_at_its_own_scale() {
        // A-1's enlarged view (sheet 26..34 × 2..10) at four times the plan's scale: its point
        // (26, 2) is the plan's (5, 5), (34, 10) is (7, 7).
        let job = two_sheets(json!({"A-1": {"registration": {"to": "A-1", "view": [26.0, 2.0, 34.0, 10.0],
            "pairs": [{"sheet": [26.0, 2.0], "plan": [5.0, 5.0]}, {"sheet": [34.0, 10.0], "plan": [7.0, 7.0]}]}}}));
        let regs = registrations(&job);
        assert!(regs.len() == 1 && regs[0].view && (regs[0].sim.scale() - 0.25).abs() < 1e-9, "{regs:?}");
        let place = with_registrations(regs, |_: [f64; 2], _: &str| None);
        let q = place([30.0 * 48.0, 6.0 * 48.0], "1").expect("in the view").apply([30.0 * 48.0, 6.0 * 48.0]);
        assert!((q[0] - 6.0 * 48.0).abs() < 1e-6 && (q[1] - 6.0 * 48.0).abs() < 1e-6, "{q:?}");
        assert!(place([10.0 * 48.0, 10.0 * 48.0], "1").is_none(), "the plan itself is the placer's");
        let known = |n: &str| n.eq_ignore_ascii_case("A-1").then(|| "A-1".to_string());
        let paper = |_: &str| Some([36.0, 24.0]);
        let outside = json!({"to": "A-1", "view": [26.0, 2.0, 34.0, 10.0], "pairs": [{"sheet": [1.0, 2.0], "plan": [5.0, 5.0]}, {"sheet": [34.0, 10.0], "plan": [7.0, 7.0]}]});
        assert!(parse_registration(&outside, "A-1", Some([36.0, 24.0]), &known, &paper).expect_err("refused").contains("lie in registration.view"));
    }

    #[test]
    fn answered_schedule_rows_go_over_the_read_ones_of_the_same_mark_or_room() {
        let job = two_sheets(json!({"A-1": {"tables": {
            "opening_schedule": [{"kind": "door", "mark": "1", "width_in": 36.0, "hardware": "HW-9"}, {"kind": "window", "mark": "A", "width_in": 48.0}],
            "finish_schedule": [{"number": "101", "floor": "CPT-2"}]
        }}}));
        let read = |kind: &str, mark: &str| -> cadaddy_walk3d::ScheduleRow {
            serde_json::from_value(json!({"kind": kind, "mark": mark, "width_in": 30.0})).expect("row")
        };
        let mut sched = cadaddy_walk3d::Schedule { rows: vec![read("door", "1"), read("door", "2")], tags: Vec::new(), window_tag: None };
        assert_eq!(merge_openings(&mut sched, answered_openings(&job)), 2);
        let got: Vec<(String, Option<f64>, Option<String>)> = sched.rows.iter().map(|r| (r.mark.clone(), r.width_in, r.hardware.clone())).collect();
        assert_eq!(got, [("1".into(), Some(36.0), Some("HW-9".into())), ("2".into(), Some(30.0), None), ("A".into(), Some(48.0), None)]);
        let mut rooms = vec![super::super::finishsched::RoomRow { number: "101".into(), floor: "VCT-1".into(), ..Default::default() }];
        assert_eq!(merge_finishes(&job, &mut rooms), 1);
        assert_eq!((rooms.len(), rooms[0].floor.as_str()), (1, "CPT-2"));
    }

    #[test]
    fn answers_keep_a_details_contents_and_linework_that_is_no_wall_out_of_the_reading() {
        let mut d = cadaddy_doc::Drawing::default();
        let lo = d.handseed;
        let s = |x: f64, y: f64| [x * 48.0, y * 48.0];
        // A-1: a wall line in the plan, a detail's two lines (in its rectangle 20..30 × 2..6), a
        // long line and a short symbol stroke in a rectangle that is no wall (2..8 × 14..20), and a
        // line on a furniture layer.
        let wall = line(&mut d, s(1.0, 1.0), s(15.0, 1.0), "A-WALL");
        let det1 = line(&mut d, s(21.0, 3.0), s(28.0, 3.0), "A-WALL");
        let det2 = line(&mut d, s(21.0, 4.0), s(28.0, 4.0), "A-WALL");
        let notwall = line(&mut d, s(3.0, 15.0), s(7.0, 15.0), "A-WALL");
        let stroke = line(&mut d, s(4.0, 17.0), s(4.2, 17.0), "A-WALL");
        let furn = line(&mut d, s(10.0, 10.0), s(12.0, 10.0), "A-FURN");
        let hi = d.handseed;
        let job = two_sheets(json!({"A-1": {
            "views": [{"rect": [20.0, 2.0, 30.0, 6.0], "is": "detail"}, {"rect": [0.5, 0.5, 19.0, 21.0], "is": "plan", "level": "1"}],
            "not_linework": [{"rect": [2.0, 14.0, 8.0, 20.0], "not": "wall"}, {"layer": "a-furn", "not": "any"}]
        }}));
        let spans = vec![SheetSpan { sheet: "A-1".into(), lo, hi }];
        let rep = keep_out(&mut d, &job, &job.sheet_regions, &spans, &job.sheet_scales);
        assert_eq!(rep.len(), 1, "{rep:?}");
        assert_eq!(rep[0]["left_out"], 4, "{rep:?}");
        for (h, kept) in [(wall, true), (det1, false), (det2, false), (notwall, false), (stroke, true), (furn, false)] {
            assert_eq!(d.model.contains(h), kept, "{h:?}");
        }
    }

    #[test]
    fn an_answered_legend_symbol_is_a_table_entry_of_its_drawing_kind_mark_and_mounting() {
        let mut d = cadaddy_doc::Drawing::default();
        let lo = d.handseed;
        let s = |x: f64, y: f64| [2000.0 + x * 48.0, y * 48.0];
        // A triangle in E-1's legend at sheet (30.0..30.4, 20.0..20.4), and a line outside it.
        line(&mut d, s(30.0, 20.0), s(30.4, 20.0), "E-SYM");
        line(&mut d, s(30.4, 20.0), s(30.2, 20.4), "E-SYM");
        line(&mut d, s(30.2, 20.4), s(30.0, 20.0), "E-SYM");
        line(&mut d, s(10.0, 10.0), s(20.0, 10.0), "E-SYM");
        let hi = d.handseed;
        let mut job = two_sheets(
            json!({"E-1": {"symbols": [{"rect": [29.9, 19.9, 30.5, 20.5], "kind": "data_outlet", "mark": "D", "mounting": "18\" AFF"}], "by": "user"}}),
        );
        job.sheet_spans.push(SheetSpan { sheet: "E-1".into(), lo, hi });
        let e = symbol_entries(&d, &job);
        assert_eq!(e.len(), 1, "{e:?}");
        assert_eq!((e[0].kind.as_str(), e[0].strokes.len(), e[0].confirmed.as_str(), e[0].upi), ("data_outlet", 3, "user", Some(48.0)));
        assert_eq!(e[0].keys.first().map(|k| (k.mark.as_str(), k.line.as_str())), Some(("D", "DATA OUTLET, 18\" AFF")));
        // The drawing about its middle.
        let xs: Vec<f64> = e[0]
            .strokes
            .iter()
            .filter_map(|s| match s {
                super::super::symtable::Stroke::Seg(v) => Some(v[0]),
                _ => None,
            })
            .collect();
        assert!(xs.iter().all(|x| x.abs() <= 0.2 * 48.0 + 1e-6), "{xs:?}");
        // Its mark is a legend row of the sheet.
        let t = super::super::sheetcheck::answered_tables(&job);
        assert_eq!(t.first().and_then(|(_, t)| t.legend.get("D")).map(String::as_str), Some("DATA OUTLET, 18\" AFF"));
    }

    #[test]
    fn who_answers_is_checked() {
        assert_eq!(answer_by(&json!({})).as_deref(), Ok("agent"));
        assert_eq!(answer_by(&json!({"by": "user"})).as_deref(), Ok("user"));
        for bad in [json!({"by": "default"}), json!({"by": ""}), json!({"by": 3}), json!({"by": "a;b"})] {
            assert!(answer_by(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_confidence_of_a_sheet_is_less_its_heaviest_flag_and_a_level_flag_counts_for_its_sheets() {
        let f = |kind: &'static str, sheet: &str, level: &str| Flag {
            kind,
            sheet: sheet.into(),
            level: level.into(),
            says: String::new(),
            fix: String::new(),
        };
        let flags =
            vec![f("plan_title_not_plan", "A-2", ""), f("table_no_rows", "A-2", ""), f("no_floor_plan", "", "3"), f("mixed_sheet", "A-4", "")];
        let w = |k: &str| rules().flag_weights.get(k).copied().unwrap_or(0.0);
        // (a plan read as no plan while a level has no floor plan weighs more)
        assert!((sheet_confidence(&flags, "A-2", &[]) - (1.0 - weight_in("plan_title_not_plan", &flags))).abs() < 1e-9);
        assert!(weight_in("plan_title_not_plan", &flags) > w("plan_title_not_plan"));
        assert!((sheet_confidence(&flags, "A-3", &["3".into()]) - (1.0 - w("no_floor_plan"))).abs() < 1e-9);
        assert!((sheet_confidence(&flags, "A-1", &["1".into()]) - 1.0).abs() < 1e-9);
        assert!(sheet_confidence(&flags, "A-4", &[]) > rules().confidence_bar, "a mixed sheet alone is read on");
        assert!(sheet_confidence(&flags, "A-2", &[]) < rules().confidence_bar, "a plan read as no plan, a level without one: asked");
        // Alone (an enlarged plans sheet typed as a schedule), it is read on.
        let alone = vec![f("plan_title_not_plan", "A-2", ""), f("table_no_rows", "A-2", "")];
        assert!(sheet_confidence(&alone, "A-2", &[]) >= rules().confidence_bar);
    }
}
