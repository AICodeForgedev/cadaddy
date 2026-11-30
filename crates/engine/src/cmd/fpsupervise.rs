//! Sprinkler valve supervision (Q6811): the fire protection documents' control valves and flow
//! points, each with the tamper (valve supervisory) and waterflow switches it carries, as fire
//! alarm initiating devices at the valve, each tied to the fire alarm drawings' input for it.
//!
//! - **The valves** ([`callouts`], [`merge`]): a callout on an FP plan, an FP detail or a sprinkler
//!   shop drawing page (a few stacked lines of text) that names a supervised valve kind of the
//!   rules data (`fpsupervise.json`: a floor control assembly, a riser manifold, a post indicator,
//!   an OS&Y, a butterfly or another control valve; never a check, drain, test or hose valve), its
//!   size, its floor (`3RD FLOOR SYSTEM`, or the floor plan it is printed on), its height (`7'-0"
//!   AFF`) and the switches the text names (`W/ TAMPER SWITCH`; a lone `TAMPER SWITCH` label beside
//!   a valve is that valve's). A legend's or a note's wording is no valve. The same valve printed
//!   twice (a riser diagram and the floor plan, two copies of one detail) is one.
//! - **The switches**: those the documents name, else those the valve kind carries by the rules
//!   data (a control valve: a tamper switch; a floor control assembly or riser manifold: a
//!   waterflow switch), each with its provenance (drawn / inferred) and basis.
//! - **The inputs** ([`fa_inputs`], [`supervise`]): each addressed input the fire alarm documents
//!   list for a tamper or waterflow switch (`N2.12.1 SPRINKLER ZONE B TAMPER AND WATERFLOW`), and the
//!   tamper / flow switch devices the fire alarm plans draw. Each switch takes one, the floor
//!   systems' first; a switch the fire alarm documents give no input is a conflict between the
//!   documents (an RFI, `FA-SUPERVISORY-INPUT`) and is built corrected: a monitor module the field
//!   would add beside it, inferred, with the design (no input) kept beside.
//!
//! Every word, height and limit is rules data with its source; nothing names a job.

use cadaddy_mepfix::key;
use std::collections::{BTreeMap, BTreeSet};

use cadaddy_mepfix::sheet_facts::TextItem;
use cadaddy_walk3d::{BuildingSpec, Mep, MepEquipment};
use serde::Deserialize;
use serde_json::{Value, json};

const RULES: &str = include_str!("fpsupervise.json");
/// The valve elements' kind.
pub(crate) const VALVE_KIND: &str = "fp_control_valve";
/// Texts looked at on one page, callouts kept from one page, from a whole set (hostile input).
const MAX_TEXTS: usize = 50_000;
const MAX_PAGE_CALLOUTS: usize = 2_000;
const MAX_SET_CALLOUTS: usize = 20_000;
/// Valves one set builds, inputs read, at most.
const MAX_VALVES: usize = 2_000;
const MAX_INPUTS: usize = 5_000;
/// Lines one callout joins, and texts a line is compared with, at most.
const MAX_GROUP_LINES: usize = 8;
const MAX_SCAN: usize = 400;

// ─── Rules ──────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ValveRule {
    pub kind: String,
    pub name: String,
    pub any: Vec<String>,
    pub none: Vec<String>,
    pub tamper: bool,
    pub flow: bool,
    pub basis: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct SwitchRules {
    pub tamper_kind: String,
    pub tamper_name: String,
    pub flow_kind: String,
    pub flow_name: String,
    pub box_in: [f64; 3],
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ModuleRules {
    pub kind: String,
    pub name: String,
    pub box_in: [f64; 3],
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct InputRules {
    pub max_chars: usize,
    pub reach_x_h: f64,
    pub reach_y_h: f64,
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct Rules {
    pub source: String,
    pub valves: Vec<ValveRule>,
    pub match_order: Vec<String>,
    pub tamper_words: Vec<String>,
    pub flow_words: Vec<String>,
    pub note_words: Vec<String>,
    pub legend_words: Vec<String>,
    pub group_gap_h: f64,
    pub group_join_h: f64,
    pub attach_reach_h: f64,
    pub legend_reach_h: f64,
    pub max_callout_chars: usize,
    pub max_switch_label_chars: usize,
    pub same_valve_ft: f64,
    pub snap_ft: f64,
    pub beside_ft: f64,
    pub valve_box_in: f64,
    pub default_bottom_ft: f64,
    pub heights_source: String,
    pub riser_source: String,
    pub level_source: String,
    pub switch: SwitchRules,
    pub module: ModuleRules,
    pub inputs: InputRules,
}

pub(crate) fn rules() -> &'static Rules {
    static R: std::sync::OnceLock<Rules> = std::sync::OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).unwrap_or_default())
}

impl Rules {
    fn valve(&self, kind: &str) -> Option<&ValveRule> {
        self.valves.iter().find(|v| v.kind == kind)
    }
    /// Where a valve kind comes in the order switches take the fire alarm's inputs.
    fn rank(&self, kind: &str) -> usize {
        self.match_order.iter().position(|k| k == kind).unwrap_or(self.match_order.len())
    }
}

/// Whether `up` (upper case) says `w`: a short word as a whole word, a phrase anywhere.
fn says(up: &str, w: &str) -> bool {
    let w = w.trim_end();
    if w.is_empty() {
        return false;
    }
    if w.chars().all(|c| c.is_ascii_alphanumeric()) && w.len() <= 4 {
        return up.split(|c: char| !c.is_ascii_alphanumeric()).any(|t| t == w);
    }
    up.contains(w)
}

fn says_any(up: &str, words: &[String]) -> Option<String> {
    words.iter().find(|w| says(up, w)).map(|w| w.trim().to_string())
}

// ─── Callouts ───────────────────────────────────────────────────────────────

type P = [f64; 2];

fn dist(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// One callout of a supervised valve on one page.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Callout {
    /// The rules' valve kind (`floor_control`).
    pub kind: String,
    /// The callout's lines joined, as printed.
    pub text: String,
    /// Its size as printed (`4"`, `2-1/2"`), empty when none.
    pub size: String,
    /// The words naming a tamper switch / a waterflow switch on it, when the documents name one.
    pub tamper: Option<String>,
    pub flow: Option<String>,
    /// The spec's level name; empty when the page doesn't say.
    pub level: String,
    /// `plan` (the floor plan it is printed on) or `text` (its own words), empty when unknown.
    pub level_from: &'static str,
    /// The level its own words name (`3RD FLOOR SYSTEM`), empty when none.
    pub named_level: String,
    /// Where it stands in the drawing (a floor plan's callout), none on a detail.
    pub at: Option<P>,
    /// Its height above the floor as printed (`7'-0" AFF`), feet.
    pub bottom_ft: Option<f64>,
    /// The page or sheet.
    pub source: String,
}

impl Callout {
    /// The callout as one in no plan view (a detail, a riser diagram): no place, its own words
    /// give its floor.
    pub fn unplaced(mut self) -> Self {
        self.at = None;
        self.level.clone_from(&self.named_level);
        self.level_from = if self.level.is_empty() { "" } else { "text" };
        self
    }
    /// The callout of a plan view on `level`, its page point carried by `to` onto the drawing.
    pub fn on_plan(&self, level: &str, to: &dyn Fn(P) -> P) -> Self {
        let mut c = self.clone();
        c.at = self.at.map(to).filter(|p| p.iter().all(|v| v.is_finite()));
        c.level = level.to_string();
        c.level_from = "plan";
        c
    }
}

#[derive(Clone, Debug)]
struct Line {
    text: String,
    up: String,
    mid: P,
    h: f64,
    x0: f64,
    x1: f64,
}

fn lines_of(texts: &[TextItem]) -> Vec<Line> {
    texts
        .iter()
        .take(MAX_TEXTS)
        .filter(|t| t.rotation.sin().abs() < 0.2 && t.height.is_finite() && t.height > 0.0 && t.at.x.is_finite() && t.at.y.is_finite())
        .filter_map(|t| {
            let text = t.value.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                return None;
            }
            let w = text.chars().count() as f64 * 0.7 * t.height;
            Some(Line {
                up: text.to_ascii_uppercase(),
                mid: [t.at.x + w / 2.0, t.at.y + t.height / 2.0],
                h: t.height,
                x0: t.at.x,
                x1: t.at.x + w,
                text,
            })
        })
        .collect()
}

/// Union-find root.
fn root(parent: &mut [usize], mut i: usize) -> usize {
    let mut hops = 0;
    while let Some(&p) = parent.get(i) {
        if p == i || hops > parent.len() {
            break;
        }
        i = p;
        hops += 1;
    }
    i
}

/// The page's lines in groups: lines stacked one under the other in one column (or pieces of one
/// line side by side), as a callout's lines are printed.
fn groups(lines: &[Line]) -> Vec<Vec<usize>> {
    let r = rules();
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| {
        let (ya, yb) = (lines.get(a).map_or(0.0, |l| l.mid[1]), lines.get(b).map_or(0.0, |l| l.mid[1]));
        yb.total_cmp(&ya)
    });
    let mut parent: Vec<usize> = (0..lines.len()).collect();
    for (k, &i) in order.iter().enumerate() {
        let Some(a) = lines.get(i) else { continue };
        for &j in order.iter().skip(k + 1).take(MAX_SCAN) {
            let Some(b) = lines.get(j) else { continue };
            let h = a.h.max(b.h);
            let dy = a.mid[1] - b.mid[1];
            if dy > r.group_gap_h * h {
                break;
            }
            // Similar lettering only (a title over a callout is no part of it).
            if a.h.max(b.h) > 1.6 * a.h.min(b.h) {
                continue;
            }
            let same_row = dy.abs() <= 0.4 * h;
            let joined = if same_row {
                let gap = (b.x0 - a.x1).max(a.x0 - b.x1);
                gap <= r.group_join_h * h
            } else {
                // Stacked: their spans overlap, or they start (or are centred) at one place.
                let overlap = a.x1.min(b.x1) - a.x0.max(b.x0);
                overlap > -0.5 * h || (a.x0 - b.x0).abs() <= h || (a.mid[0] - b.mid[0]).abs() <= h
            };
            if joined {
                let (ra, rb) = (root(&mut parent, i), root(&mut parent, j));
                if ra != rb
                    && let Some(p) = parent.get_mut(ra)
                {
                    *p = rb;
                }
            }
        }
    }
    let mut by_root: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..lines.len() {
        let rt = root(&mut parent, i);
        by_root.entry(rt).or_default().push(i);
    }
    by_root
        .into_values()
        .map(|mut g| {
            g.sort_by(|&a, &b| {
                let (la, lb) = (lines.get(a), lines.get(b));
                let ya = la.map_or(0.0, |l| l.mid[1]);
                let yb = lb.map_or(0.0, |l| l.mid[1]);
                if (ya - yb).abs() > 0.4 * la.map_or(1.0, |l| l.h) {
                    yb.total_cmp(&ya)
                } else {
                    la.map_or(0.0, |l| l.x0).total_cmp(&lb.map_or(0.0, |l| l.x0))
                }
            });
            g
        })
        .collect()
}

/// The size a callout prints first (`4"`, `2-1/2"`, `1 1/2"`).
fn size_of(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c != '"' {
            continue;
        }
        let mut s = i;
        while s > 0 && chars.get(s - 1).is_some_and(|c| c.is_ascii_digit() || matches!(c, '/' | '-' | ' ' | '.')) {
            s -= 1;
        }
        let size: String = chars.get(s..i).map(|v| v.iter().collect::<String>()).unwrap_or_default();
        let size = size.trim().trim_start_matches(['-', '/']).trim();
        // A height (`7'-0"`) is no size.
        if !size.is_empty() && size.chars().next().is_some_and(|c| c.is_ascii_digit()) && chars.get(s.saturating_sub(1)) != Some(&'\'') {
            let lead = chars.get(s.saturating_sub(2)..s).map(|v| v.iter().collect::<String>()).unwrap_or_default();
            if !lead.contains('\'') {
                return format!("{size}\"");
            }
        }
    }
    String::new()
}

/// A height printed above the floor (`7'-0" AFF`, `5' AFF`), feet.
fn aff_of(up: &str) -> Option<f64> {
    let at = up.find("AFF").or_else(|| up.find("A.F.F"))?;
    let before = up.get(..at)?.trim_end();
    let start = before.rfind(|c: char| !(c.is_ascii_digit() || matches!(c, '\'' | '"' | '-' | ' ' | '/' | '.'))).map_or(0, |i| i + 1);
    let t = before.get(start..)?.trim();
    let (ft, rest) = t.split_once('\'')?;
    let ft: f64 = ft.trim().parse().ok()?;
    let inch: f64 = rest.trim().trim_start_matches('-').trim().trim_end_matches('"').trim().parse().unwrap_or(0.0);
    let v = ft + inch / 12.0;
    (v.is_finite() && (0.0..60.0).contains(&v)).then_some(v)
}

/// The spec's level a callout's words name (`4TH FLOOR SYSTEM` → `Level 4`), if any.
fn level_in(text: &str) -> String {
    // Sizes, heights and addresses (`2" FLOOR CONTROL`, `N2.12.1`) name no floor.
    let words: Vec<&str> = text.split_whitespace().filter(|w| !w.contains(['"', '\'']) && !is_address(w)).collect();
    let code = cadaddy_mepfix::printset::level_of_title(&words.join(" "));
    if code.is_empty() || !super::printmep::building_level(&code) { String::new() } else { super::printmep::level_name(&code) }
}

/// A note (`ALL CONTROL VALVES SHALL BE SUPERVISED`, `6. PROVIDE MONITORING…`) is no callout.
fn is_note(up: &str) -> bool {
    let r = rules();
    let numbered = {
        let t = up.trim_start();
        let digits = t.chars().take_while(char::is_ascii_digit).count();
        digits > 0 && digits <= 2 && t.chars().nth(digits) == Some('.') && t.chars().nth(digits + 1).is_some_and(char::is_whitespace)
    };
    numbered || r.note_words.iter().any(|w| up.contains(w.as_str()))
}

/// The supervised-valve callouts a page prints. `plan`: the page is a floor plan (its level and
/// its point → the drawing's point); none: a detail or riser diagram (no place, its own words
/// give the floor).
pub(crate) fn callouts(texts: &[TextItem], source: &str, plan: Option<(&str, &dyn Fn(P) -> P)>) -> Vec<Callout> {
    let r = rules();
    let lines = lines_of(texts);
    // Legends and abbreviation lists: what lies under their heading is no callout.
    let headings: Vec<&Line> =
        lines.iter().filter(|l| l.text.chars().count() <= 40 && says_any(&l.up, &r.legend_words).is_some()).take(200).collect();
    let in_legend = |p: P, h: f64| {
        headings.iter().any(|hd| {
            let reach = r.legend_reach_h * h.max(hd.h * 0.5);
            let dy = hd.mid[1] - p[1];
            dy > 0.0 && dy <= reach && p[0] >= hd.x0 - 5.0 * h && p[0] <= hd.x0 + reach
        })
    };
    let mut out: Vec<Callout> = Vec::new();
    // Lone switch labels (`TAMPER SWITCH`): the valve beside them carries them.
    let mut lone: Vec<(P, f64, Option<String>, Option<String>)> = Vec::new();
    for g in groups(&lines) {
        let members: Vec<&Line> = g.iter().filter_map(|&i| lines.get(i)).collect();
        let Some(first) = members.first() else { continue };
        let text = members.iter().take(MAX_GROUP_LINES).map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
        let up = text.to_ascii_uppercase();
        let n = members.len().max(1) as f64;
        let mid = [members.iter().map(|l| l.mid[0]).sum::<f64>() / n, members.iter().map(|l| l.mid[1]).sum::<f64>() / n];
        let h = first.h;
        if text.chars().count() > r.max_callout_chars || is_note(&up) || in_legend(mid, h) {
            continue;
        }
        let tamper = says_any(&up, &r.tamper_words);
        let flow = says_any(&up, &r.flow_words);
        let kind = r.match_order.iter().filter_map(|k| r.valve(k)).find(|v| says_any(&up, &v.any).is_some() && says_any(&up, &v.none).is_none());
        match kind {
            Some(v) if out.len() < MAX_PAGE_CALLOUTS => {
                let named_level = level_in(&up);
                let (level, level_from, at) = match plan {
                    Some((level, to)) => {
                        (level.to_string(), if level.is_empty() { "" } else { "plan" }, Some(to(mid)).filter(|p| p.iter().all(|v| v.is_finite())))
                    }
                    None => {
                        let from = if named_level.is_empty() { "" } else { "text" };
                        (named_level.clone(), from, None)
                    }
                };
                out.push(Callout {
                    kind: v.kind.clone(),
                    text: text.chars().take(r.max_callout_chars).collect(),
                    size: size_of(&text),
                    tamper: tamper.map(|w| format!("{w} ({})", text.chars().take(80).collect::<String>())),
                    flow: flow.map(|w| format!("{w} ({})", text.chars().take(80).collect::<String>())),
                    level,
                    level_from,
                    named_level,
                    at,
                    bottom_ft: aff_of(&up),
                    source: source.to_string(),
                });
                // Kept apart from the lone labels: its own middle, to attach them by.
                lone.push((mid, -1.0, None, None));
            }
            None if (tamper.is_some() || flow.is_some()) && text.chars().count() <= r.max_switch_label_chars => {
                lone.push((mid, h, tamper.map(|w| format!("{w} ({text})")), flow.map(|w| format!("{w} ({text})"))));
            }
            _ => {}
        }
    }
    // Each lone label to the nearest valve callout within reach.
    let mids: Vec<P> = lone.iter().filter(|x| x.1 < 0.0).map(|x| x.0).collect();
    for (p, h, t, f) in lone.iter().filter(|x| x.1 >= 0.0) {
        let best =
            mids.iter().enumerate().map(|(i, m)| (i, dist(*m, *p))).filter(|(_, d)| *d <= r.attach_reach_h * h).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some(c) = best.and_then(|(i, _)| out.get_mut(i)) {
            if c.tamper.is_none() {
                c.tamper.clone_from(t);
            }
            if c.flow.is_none() {
                c.flow.clone_from(f);
            }
        }
    }
    out
}

// ─── Valves ─────────────────────────────────────────────────────────────────

/// One supervised valve of the set, its callouts merged.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Valve {
    pub kind: String,
    pub size: String,
    pub text: String,
    pub level: String,
    pub level_basis: String,
    pub at: Option<P>,
    pub position_basis: String,
    pub bottom_ft: Option<f64>,
    pub tamper: Option<String>,
    pub flow: Option<String>,
    pub sources: Vec<String>,
}

impl Valve {
    fn of(c: &Callout) -> Self {
        Valve {
            kind: c.kind.clone(),
            size: c.size.clone(),
            text: c.text.clone(),
            level: c.level.clone(),
            level_basis: match c.level_from {
                "plan" => format!("the floor plan {} prints it on", c.source),
                "text" => format!("its callout names the floor: {}", c.text),
                _ => String::new(),
            },
            at: c.at,
            position_basis: if c.at.is_some() { format!("at its callout on {}", c.source) } else { String::new() },
            bottom_ft: c.bottom_ft,
            tamper: c.tamper.clone(),
            flow: c.flow.clone(),
            sources: vec![c.source.clone()],
        }
    }
    /// What another callout of the same valve adds.
    fn take(&mut self, c: &Callout) {
        if self.size.is_empty() {
            self.size.clone_from(&c.size);
        }
        if self.bottom_ft.is_none() {
            self.bottom_ft = c.bottom_ft;
        }
        if self.tamper.is_none() {
            self.tamper.clone_from(&c.tamper);
        }
        if self.flow.is_none() {
            self.flow.clone_from(&c.flow);
        }
        if !self.sources.contains(&c.source) && self.sources.len() < 8 {
            self.sources.push(c.source.clone());
        }
        if c.text.chars().count() > self.text.chars().count() && self.at.is_none() {
            self.text.clone_from(&c.text);
        }
    }
}

/// The set's valves from every page's callouts: one valve per callout on a floor plan (two within
/// the rules' distance on one floor are one); the callouts of details and riser diagrams counted
/// per page, the page printing the most of a kind on a floor giving that many (the same detail
/// printed on two pages is one), the plan's callouts of that kind and floor counted among them; a
/// callout naming no floor is one of its kind's floor callouts first.
pub(crate) fn merge(callouts: &[Callout], upf: f64) -> Vec<Valve> {
    let r = rules();
    let same = r.same_valve_ft * if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let mut valves: Vec<Valve> = Vec::new();
    for c in callouts.iter().take(MAX_SET_CALLOUTS).filter(|c| c.at.is_some() && !c.level.is_empty()) {
        let Some(at) = c.at else { continue };
        if let Some(v) = valves.iter_mut().find(|v| v.kind == c.kind && v.level == c.level && v.at.is_some_and(|p| dist(p, at) <= same)) {
            v.take(c);
        } else if valves.len() < MAX_VALVES {
            valves.push(Valve::of(c));
        }
    }
    // The others, per (kind, level) and page.
    let mut per: BTreeMap<(String, String), BTreeMap<String, Vec<&Callout>>> = BTreeMap::new();
    for c in callouts.iter().take(MAX_SET_CALLOUTS).filter(|c| c.at.is_none() || c.level.is_empty()) {
        per.entry((c.kind.clone(), c.level.clone())).or_default().entry(c.source.clone()).or_default().push(c);
    }
    // Floors first, then the callouts naming none.
    for ((kind, level), pages) in per.iter().filter(|((_, l), _)| !l.is_empty()) {
        let list = most(pages);
        let mut have: Vec<usize> = valves.iter().enumerate().filter(|(_, v)| v.kind == *kind && v.level == *level).map(|(i, _)| i).collect();
        for c in list {
            if let Some(i) = (!have.is_empty()).then(|| have.remove(0))
                && let Some(v) = valves.get_mut(i)
            {
                v.take(&c);
            } else if valves.len() < MAX_VALVES {
                valves.push(Valve::of(&c));
            }
        }
    }
    for ((kind, _), pages) in per.iter().filter(|((_, l), _)| l.is_empty()) {
        let list = most(pages);
        let mut have: Vec<usize> = valves.iter().enumerate().filter(|(_, v)| v.kind == *kind).map(|(i, _)| i).collect();
        for c in list {
            if let Some(i) = (!have.is_empty()).then(|| have.remove(0))
                && let Some(v) = valves.get_mut(i)
            {
                v.take(&c);
            } else if valves.len() < MAX_VALVES {
                valves.push(Valve::of(&c));
            }
        }
    }
    valves
}

/// The callouts of the page that prints the most of them.
fn most(pages: &BTreeMap<String, Vec<&Callout>>) -> Vec<Callout> {
    let mut best: Vec<&Callout> = Vec::new();
    for v in pages.values() {
        if v.len() > best.len() {
            best.clone_from(v);
        }
    }
    best.into_iter().cloned().collect()
}

/// The point of segment `a`-`b` nearest `p`.
fn on_segment(p: P, a: P, b: P) -> P {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    if !(l2.is_finite() && l2 > 0.0) {
        return a;
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
    [a[0] + t * dx, a[1] + t * dy]
}

/// The order of the levels named, lowest first: the spec's elevations, else their numbers.
fn level_rank(levels: &[(String, f64)], name: &str) -> f64 {
    if let Some((_, e)) = levels.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return *e;
    }
    let up = name.to_ascii_uppercase();
    if up.contains("ROOF") {
        return 1.0e6;
    }
    up.split(|c: char| !c.is_ascii_digit()).filter(|t| !t.is_empty()).find_map(|t| t.parse::<f64>().ok()).map_or(1.0e5, |n| n * 10.0)
}

/// The valves into elements of `mep` (the set's fire protection read): each on its level (none
/// given: the lowest floor the fire protection reaches), at its plan callout, else beside the
/// riser's valve on its level, else at the start of its level's largest sprinkler main. The
/// valves no place could be found for are returned apart. `sheet` is what a re-read replaces.
pub(crate) fn into_equipment(valves: &[Valve], mep: &mut Mep, levels: &[(String, f64)], upf: f64) -> Vec<Valve> {
    let r = rules();
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let fp_levels: BTreeSet<String> = mep
        .runs
        .iter()
        .filter(|x| x.system == super::printfp::SYSTEM)
        .map(|x| x.level.clone())
        .chain(mep.terminals.iter().filter(|t| t.system == super::printfp::SYSTEM).map(|t| t.level.clone()))
        .chain(valves.iter().filter(|v| !v.level.is_empty()).map(|v| v.level.clone()))
        .filter(|l| !l.is_empty())
        .collect();
    let lowest = fp_levels.iter().min_by(|a, b| level_rank(levels, a).total_cmp(&level_rank(levels, b))).cloned();
    // A level's riser point: a placed valve there, else the start of its largest main.
    let main_start = |level: &str| -> Option<P> {
        let runs: Vec<&cadaddy_walk3d::MepRun> =
            mep.runs.iter().filter(|x| x.system == super::printfp::SYSTEM && x.level == level && x.points.len() >= 2).collect();
        let big = runs.iter().map(|x| x.size_in[0]).filter(|s| s.is_finite()).fold(0.0, f64::max);
        let ends: Vec<P> = runs.iter().flat_map(|x| [x.points.first().copied(), x.points.last().copied()]).flatten().collect();
        runs.iter()
            .filter(|x| (x.size_in[0] - big).abs() < 1e-6)
            .flat_map(|x| [x.points.first().copied(), x.points.last().copied()])
            .flatten()
            .map(|p| (p, ends.iter().filter(|q| dist(**q, p) <= 0.5 * upf).count()))
            .min_by(|a, b| a.1.cmp(&b.1).then(a.0[0].total_cmp(&b.0[0])).then(a.0[1].total_cmp(&b.0[1])))
            .map(|(p, _)| p)
    };
    let mut done: Vec<Valve> = valves.to_vec();
    for v in &mut done {
        if v.level.is_empty()
            && let Some(l) = &lowest
        {
            v.level.clone_from(l);
            v.level_basis = r.level_source.clone();
        }
    }
    // A callout's lettering stands beside its valve (often outside the plan, on a leader): the
    // valve is on the sprinkler pipe of its floor nearest the callout, within the rules' reach.
    let snap = r.snap_ft * upf;
    for v in done.iter_mut() {
        let Some(at) = v.at else { continue };
        let best = mep
            .runs
            .iter()
            .filter(|x| x.system == super::printfp::SYSTEM && x.level == v.level)
            .flat_map(|x| {
                x.points.windows(2).filter_map(|w| match w {
                    [a, b] => Some(on_segment(at, *a, *b)),
                    _ => None,
                })
            })
            .filter(|q| q.iter().all(|c| c.is_finite()))
            .map(|q| (q, dist(q, at)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((q, d)) = best
            && d <= snap
        {
            v.at = Some(q);
            v.position_basis = format!("on the sprinkler pipe nearest its callout ({:.0} ft off), {}", d / upf, v.position_basis);
        }
    }
    // Each valve's tag, in order (a valve set beside another names it).
    let mut tags: BTreeSet<String> = mep.equipment.iter().map(|e| e.tag.to_ascii_uppercase()).collect();
    let mut n = 0usize;
    let names: Vec<String> = done
        .iter()
        .map(|_| {
            loop {
                n += 1;
                let t = format!("FPV-{n}");
                if !tags.contains(&t) || n > 100_000 {
                    tags.insert(t.clone());
                    break t;
                }
            }
        })
        .collect();
    // The riser's other valves stand beside its placed valve, stepping toward the floor's
    // sprinklers (into the building, never out past its wall).
    let toward = |level: &str, p: P| -> P {
        let pts: Vec<P> = mep
            .terminals
            .iter()
            .filter(|t| t.system == super::printfp::SYSTEM && t.level == level)
            .map(|t| t.at)
            .chain(mep.runs.iter().filter(|x| x.system == super::printfp::SYSTEM && x.level == level).flat_map(|x| x.points.iter().copied()))
            .filter(|q| q.iter().all(|c| c.is_finite()))
            .take(200_000)
            .collect();
        let m = pts.len().max(1) as f64;
        let c = [pts.iter().map(|q| q[0]).sum::<f64>() / m, pts.iter().map(|q| q[1]).sum::<f64>() / m];
        let d = dist(c, p);
        if pts.is_empty() || !(d.is_finite() && d > 1e-9) { [1.0, 0.0] } else { [(c[0] - p[0]) / d, (c[1] - p[1]) / d] }
    };
    let placed: Vec<(String, P, String)> = done.iter().zip(&names).filter_map(|(v, t)| v.at.map(|p| (v.level.clone(), p, t.clone()))).collect();
    let mut beside: BTreeMap<String, usize> = BTreeMap::new();
    for v in done.iter_mut().filter(|v| v.at.is_none() && !v.level.is_empty()) {
        let k = beside.entry(v.level.clone()).or_insert(0);
        *k += 1;
        let step = r.beside_ft * upf * *k as f64;
        let on_level = placed.iter().find(|(l, _, _)| *l == v.level);
        let other = placed.first();
        let mut put = |p: P, why: String| {
            let dir = toward(&v.level, p);
            v.at = Some([p[0] + step * dir[0], p[1] + step * dir[1]]);
            v.position_basis = why;
        };
        if let Some((_, p, t)) = on_level {
            put(*p, format!("beside {t} (the riser's valve on its floor): {}", r.riser_source));
        } else if let Some((_, p, t)) = other {
            put(*p, format!("at the riser's plan point (another floor's valve {t}): {}", r.riser_source));
        } else if let Some(p) = main_start(&v.level) {
            put(p, format!("at the start of the floor's largest sprinkler main: {}", r.riser_source));
        }
    }
    let (built, unplaced): (Vec<(Valve, String)>, Vec<(Valve, String)>) =
        done.into_iter().zip(names).partition(|(v, _)| v.at.is_some() && !v.level.is_empty());
    let unplaced: Vec<Valve> = unplaced.into_iter().map(|(v, _)| v).collect();
    let hw = r.valve_box_in / 24.0 * upf;
    for (v, tag) in &built {
        let Some(at) = v.at else { continue };
        let Some(rule) = r.valve(&v.kind) else { continue };
        let tag = tag.clone();
        let mut p = BTreeMap::new();
        p.insert("VALVE_TYPE".to_string(), v.kind.clone());
        p.insert("NAME".to_string(), rule.name.clone());
        if !v.size.is_empty() {
            p.insert("SIZE".to_string(), v.size.clone());
        }
        p.insert("CALLOUT".to_string(), v.text.chars().take(160).collect());
        p.insert("TRADE".to_string(), "fire protection".to_string());
        p.insert("PROVENANCE".to_string(), "drawn".to_string());
        p.insert("DOCUMENTS".to_string(), v.sources.join("; "));
        let switch = |said: &Option<String>, by_rule: bool| match said {
            Some(w) => format!("drawn: the documents say {w}"),
            None if by_rule => format!("inferred: {}", rule.basis),
            None => String::new(),
        };
        let (t, f) = (switch(&v.tamper, rule.tamper), switch(&v.flow, rule.flow));
        if !t.is_empty() {
            p.insert("TAMPER_SWITCH".to_string(), t);
        }
        if !f.is_empty() {
            p.insert("FLOW_SWITCH".to_string(), f);
        }
        let mut s = BTreeMap::new();
        s.insert("sheet".to_string(), v.sources.first().cloned().unwrap_or_default());
        s.insert("position".to_string(), v.position_basis.clone());
        s.insert(key::LEVEL.to_string(), v.level_basis.clone());
        let bottom = v.bottom_ft.unwrap_or(r.default_bottom_ft);
        s.insert(
            "height".to_string(),
            if v.bottom_ft.is_some() { "as printed (AFF)".to_string() } else { format!("rules data: {}", r.heights_source) },
        );
        mep.equipment.push(MepEquipment {
            tag,
            kind: VALVE_KIND.to_string(),
            level: v.level.clone(),
            min: [at[0] - hw, at[1] - hw],
            max: [at[0] + hw, at[1] + hw],
            bottom_ft: bottom,
            height_ft: (r.valve_box_in / 12.0).max(0.1),
            systems: vec![super::printfp::SYSTEM.to_string()],
            title: format!("{} {}", v.size, rule.name).trim().to_string(),
            properties: p,
            sources: s,
            confidence: if v.position_basis.starts_with("at its callout") { 0.7 } else { 0.5 },
            ..Default::default()
        });
    }
    unplaced
}

// ─── The fire alarm's inputs ────────────────────────────────────────────────

/// One input the fire alarm documents give a sprinkler switch.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FaInput {
    /// Its address (`N2.12.1`), or the drawn device's tag.
    pub address: String,
    pub text: String,
    pub tamper: bool,
    pub flow: bool,
    /// The level its text names (or the device is drawn on); empty: none.
    pub level: String,
    pub source: String,
}

/// An addressable point (`N2.12.1`, `C3.M12`): two or three dotted parts of letters and digits,
/// a letter in it, the first part starting with a letter.
fn is_address(tok: &str) -> bool {
    let t = tok.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '(' | ')'));
    let parts: Vec<&str> = t.split('.').collect();
    (2..=3).contains(&parts.len())
        && t.len() <= 14
        && parts.iter().all(|p| !p.is_empty() && p.len() <= 5 && p.chars().all(|c| c.is_ascii_alphanumeric()))
        && parts.first().and_then(|p| p.chars().next()).is_some_and(|c| c.is_ascii_alphabetic())
        && t.chars().any(|c| c.is_ascii_digit())
}

fn address_in(text: &str) -> Option<String> {
    text.split_whitespace().find(|t| is_address(t)).map(|t| t.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '(' | ')')).to_ascii_uppercase())
}

/// The addressed inputs the fire alarm documents' pages list for tamper and waterflow switches:
/// a short line naming the switch with an address in it or beside it (a points list, a riser
/// diagram). Notes, legends and zone lists (no address) are none. One per address.
pub(crate) fn fa_inputs(pages: &[(String, Vec<TextItem>)]) -> Vec<FaInput> {
    let r = rules();
    let mut out: Vec<FaInput> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (source, texts) in pages {
        let lines = lines_of(texts);
        let addresses: Vec<(usize, &Line, String)> =
            lines.iter().enumerate().filter_map(|(i, l)| address_in(&l.text).map(|a| (i, l, a))).take(MAX_INPUTS * 4).collect();
        let mut used: BTreeSet<usize> = BTreeSet::new();
        for (i, l) in lines.iter().enumerate() {
            if out.len() >= MAX_INPUTS {
                break;
            }
            let (tamper, flow) = (says_any(&l.up, &r.tamper_words).is_some(), says_any(&l.up, &r.flow_words).is_some());
            if !(tamper || flow) || l.text.chars().count() > r.inputs.max_chars || is_note(&l.up) {
                continue;
            }
            let own = address_in(&l.text).map(|a| (i, a));
            let near = || {
                addresses
                    .iter()
                    .filter(|(j, a, _)| {
                        !used.contains(j) && (a.mid[1] - l.mid[1]).abs() <= r.inputs.reach_y_h * l.h && {
                            let gap = (a.x0 - l.x1).max(l.x0 - a.x1).max(0.0);
                            gap <= r.inputs.reach_x_h * l.h
                        }
                    })
                    .min_by(|x, y| dist(x.1.mid, l.mid).total_cmp(&dist(y.1.mid, l.mid)))
                    .map(|(j, _, a)| (*j, a.clone()))
            };
            let Some((j, address)) = own.or_else(near) else { continue };
            used.insert(j);
            if !seen.insert(address.clone()) {
                if let Some(x) = out.iter_mut().find(|x| x.address == address) {
                    x.tamper |= tamper;
                    x.flow |= flow;
                }
                continue;
            }
            out.push(FaInput { address, text: l.text.chars().take(120).collect(), tamper, flow, level: level_in(&l.up), source: source.clone() });
        }
    }
    out
}

// ─── Supervision ────────────────────────────────────────────────────────────

/// What [`supervise`] did.
#[derive(Clone, Debug, Default)]
pub(crate) struct Supervised {
    pub valves: usize,
    pub tamper_switches: usize,
    pub flow_switches: usize,
    /// Switches the fire alarm drawings already draw (the device's tag), not built again.
    pub drawn_by_fa: usize,
    /// Switches given a fire alarm input (address), and those with none (switch tag, valve).
    pub addressed: usize,
    pub no_input: Vec<(String, String)>,
    /// Monitor modules set (inferred) for the switches with no input.
    pub modules: Vec<String>,
    /// The fire alarm inputs no switch took (the fire alarm lists more than the FP documents show).
    pub inputs_left: Vec<String>,
    pub inputs: usize,
    /// The tags of the elements made.
    pub new: Vec<String>,
}

impl Supervised {
    pub fn to_json(&self) -> Value {
        json!({
            "valves": self.valves, "tamper_switches": self.tamper_switches, "flow_switches": self.flow_switches,
            "drawn_by_fire_alarm": self.drawn_by_fa, "fa_inputs_read": self.inputs, "addressed": self.addressed,
            "no_input": self.no_input.iter().take(100).map(|(s, v)| json!({"switch": s, "valve": v})).collect::<Vec<_>>(),
            "monitor_modules_inferred": self.modules, "fa_inputs_not_taken": self.inputs_left,
            "check": format!("{} switches for {} valves and flow points; {} with a fire alarm input, {} RFIs", self.tamper_switches + self.flow_switches, self.valves, self.addressed, self.no_input.len()),
            "rule": rules().source,
        })
    }
}

/// Whether `e` is one of this step's own elements (a re-run puts them again).
fn mine(e: &MepEquipment) -> bool {
    let r = rules();
    (e.kind == r.switch.tamper_kind || e.kind == r.switch.flow_kind || e.kind == r.module.kind) && e.properties.contains_key("SUPERVISES_VALVE")
}

/// The FP valves of `sp` (from the FP read) each given its tamper and waterflow switches as fire
/// alarm initiating devices beside it; each switch takes an input of `inputs` (the fire alarm
/// documents' addressed points, and the switch devices its plans draw: `drawn` = (kind, level,
/// tag), kind `tamper_switch` / `flow_switch`), the floor control assemblies' first, a floor's own
/// inputs before the others; a switch left with none gets a monitor module (inferred) and is
/// marked for its RFI.
pub(crate) fn supervise(sp: &mut BuildingSpec, inputs: &[FaInput], drawn: &[(String, String, String)]) -> Supervised {
    let r = rules();
    sp.mep.equipment.retain(|e| !mine(e));
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let levels: Vec<(String, f64)> = sp.levels.iter().map(|l| (l.name.clone(), l.elevation_ft)).collect();
    let mut valves: Vec<MepEquipment> = sp.mep.equipment.iter().filter(|e| e.kind == VALVE_KIND).cloned().collect();
    valves.sort_by(|a, b| {
        let ka = a.properties.get("VALVE_TYPE").map_or(usize::MAX, |k| r.rank(k));
        let kb = b.properties.get("VALVE_TYPE").map_or(usize::MAX, |k| r.rank(k));
        ka.cmp(&kb).then(level_rank(&levels, &a.level).total_cmp(&level_rank(&levels, &b.level))).then(a.tag.cmp(&b.tag))
    });
    let mut out = Supervised { valves: valves.len(), inputs: inputs.len(), ..Supervised::default() };
    // The inputs' two halves (tamper, flow), each taken once.
    let mut free: Vec<(bool, bool)> = inputs.iter().map(|i| (i.tamper, i.flow)).collect();
    let mut drawn_free: Vec<bool> = drawn.iter().map(|_| true).collect();
    let mut tags: BTreeSet<String> = sp.mep.equipment.iter().map(|e| e.tag.to_ascii_uppercase()).collect();
    let mut new: Vec<MepEquipment> = Vec::new();
    for v in &valves {
        let needs: Vec<bool> = [("TAMPER_SWITCH", true), ("FLOW_SWITCH", false)]
            .iter()
            .filter(|(k, _)| v.properties.get(*k).is_some_and(|s| !s.is_empty()))
            .map(|(_, t)| *t)
            .collect();
        if needs.is_empty() {
            continue;
        }
        let both = needs.len() == 2;
        // An input on the valve's floor first, then one naming no floor.
        let fits = |i: &FaInput| i.level.is_empty() || i.level.eq_ignore_ascii_case(&v.level);
        let order: Vec<usize> = {
            let mut o: Vec<usize> = (0..inputs.len()).filter(|&k| inputs.get(k).is_some_and(|i| !i.level.is_empty() && fits(i))).collect();
            o.extend((0..inputs.len()).filter(|&k| inputs.get(k).is_some_and(|i| i.level.is_empty())));
            o
        };
        let mut given: BTreeMap<bool, String> = BTreeMap::new();
        if both
            && let Some(&k) = order.iter().find(|&&k| free.get(k).is_some_and(|f| f.0 && f.1))
            && let (Some(f), Some(i)) = (free.get_mut(k), inputs.get(k))
        {
            *f = (false, false);
            let label = format!("{} {} ({})", i.address, i.text, i.source);
            given.insert(true, label.clone());
            given.insert(false, label);
        }
        for &t in &needs {
            if given.contains_key(&t) {
                continue;
            }
            let half = |f: &(bool, bool)| if t { f.0 } else { f.1 };
            if let Some(&k) = order.iter().find(|&&k| free.get(k).is_some_and(half))
                && let (Some(f), Some(i)) = (free.get_mut(k), inputs.get(k))
            {
                if t {
                    f.0 = false;
                } else {
                    f.1 = false;
                }
                given.insert(t, format!("{} {} ({})", i.address, i.text, i.source));
            }
        }
        let cx = (v.min[0] + v.max[0]) / 2.0;
        let cy = (v.min[1] + v.max[1]) / 2.0;
        let half_box = |b: &[f64; 3]| b[0] / 24.0 * upf;
        let mut unmonitored: Vec<String> = Vec::new();
        for (n, &t) in needs.iter().enumerate() {
            let (kind, name, key, short) = if t {
                (&r.switch.tamper_kind, &r.switch.tamper_name, "TAMPER_SWITCH", "TS")
            } else {
                (&r.switch.flow_kind, &r.switch.flow_name, "FLOW_SWITCH", "FS")
            };
            if t {
                out.tamper_switches += 1;
            } else {
                out.flow_switches += 1;
            }
            let said = v.properties.get(key).cloned().unwrap_or_default();
            // A switch the fire alarm plans draw (same floor first): it is this one, not built again.
            let want = if t { "tamper_switch" } else { "flow_switch" };
            let on = |same: bool| {
                drawn.iter().enumerate().position(|(k, (dk, dl, _))| {
                    drawn_free.get(k).copied().unwrap_or(false) && dk == want && (!same || dl.eq_ignore_ascii_case(&v.level))
                })
            };
            if let Some(k) = on(true).or_else(|| on(false))
                && let Some(f) = drawn_free.get_mut(k)
            {
                *f = false;
                out.drawn_by_fa += 1;
                if given.contains_key(&t) {
                    out.addressed += 1;
                }
                continue;
            }
            let base = format!("{}-{short}", v.tag);
            let mut tag = base.clone();
            let mut k = 2;
            while tags.contains(&tag.to_ascii_uppercase()) && k < 1_000 {
                tag = format!("{base}{k}");
                k += 1;
            }
            tags.insert(tag.to_ascii_uppercase());
            let hw = half_box(&r.switch.box_in);
            let at = [v.max[0] + hw * (1.0 + 2.5 * n as f64), cy];
            let mut p = BTreeMap::new();
            p.insert("SUPERVISES_VALVE".to_string(), v.tag.clone());
            // On its valve, not on a wall.
            p.insert("MOUNTED_ON".to_string(), v.tag.clone());
            p.insert("VALVE".to_string(), v.title.clone());
            p.insert("SWITCH".to_string(), if t { "tamper" } else { "flow" }.to_string());
            let drawn_text = said.starts_with("drawn");
            p.insert("PROVENANCE".to_string(), if drawn_text { "drawn" } else { "inferred" }.to_string());
            if !drawn_text {
                p.insert("STATUS".to_string(), "inferred".to_string());
            }
            p.insert("BASIS".to_string(), said.clone());
            match given.get(&t) {
                Some(label) => {
                    out.addressed += 1;
                    p.insert("FA_ADDRESS".to_string(), label.split_whitespace().next().unwrap_or_default().to_string());
                    p.insert("FA_INPUT".to_string(), label.clone());
                }
                None => {
                    unmonitored.push(tag.clone());
                    out.no_input.push((tag.clone(), v.title.clone()));
                    p.insert("FA_INPUT".to_string(), "none on the fire alarm drawings".to_string());
                    p.insert("FA_CONFLICT".to_string(), "yes".to_string());
                }
            }
            let mut s = BTreeMap::new();
            // Set beside its valve: it stands or goes with it.
            s.insert("position".to_string(), format!("beside {} (its valve: {})", v.tag, v.sources.get("position").cloned().unwrap_or_default()));
            s.insert("rule".to_string(), r.source.clone());
            new.push(MepEquipment {
                tag: tag.clone(),
                kind: kind.clone(),
                level: v.level.clone(),
                min: [at[0] - hw, at[1] - hw],
                max: [at[0] + hw, at[1] + hw],
                bottom_ft: v.bottom_ft,
                height_ft: (r.switch.box_in[2] / 12.0).max(0.05),
                systems: vec!["FA".to_string(), super::printfp::SYSTEM.to_string()],
                title: name.clone(),
                properties: p,
                sources: s,
                confidence: if drawn_text { 0.6 } else { 0.4 },
                ..Default::default()
            });
            out.new.push(tag);
        }
        // The field's correction: a monitor module for the switches the fire alarm drawings left off.
        if !unmonitored.is_empty() {
            let base = format!("{}-MM", v.tag);
            let mut tag = base.clone();
            let mut k = 2;
            while tags.contains(&tag.to_ascii_uppercase()) && k < 1_000 {
                tag = format!("{base}{k}");
                k += 1;
            }
            tags.insert(tag.to_ascii_uppercase());
            let hw = half_box(&r.module.box_in);
            let at = [cx, v.max[1] + hw * 2.0];
            let mut p = BTreeMap::new();
            p.insert("SUPERVISES_VALVE".to_string(), v.tag.clone());
            p.insert("MOUNTED_ON".to_string(), v.tag.clone());
            p.insert("FOR".to_string(), unmonitored.join(", "));
            p.insert("MODULE_KIND".to_string(), if unmonitored.len() > 1 { "dual monitor" } else { "monitor" }.to_string());
            p.insert("STATUS".to_string(), "inferred".to_string());
            p.insert("PROVENANCE".to_string(), "inferred".to_string());
            p.insert("RULE".to_string(), r.module.source.clone());
            p.insert("BASIS".to_string(), format!("inferred: the fire alarm drawings give {} no input; {}", unmonitored.join(", "), r.module.source));
            p.insert("DESIGN".to_string(), "no input on the fire alarm drawings".to_string());
            let mut s = BTreeMap::new();
            s.insert("position".to_string(), format!("beside {} (its valve; rules data)", v.tag));
            new.push(MepEquipment {
                tag: tag.clone(),
                kind: r.module.kind.clone(),
                level: v.level.clone(),
                min: [at[0] - hw, at[1] - hw],
                max: [at[0] + hw, at[1] + hw],
                bottom_ft: v.bottom_ft,
                height_ft: (r.module.box_in[2] / 12.0).max(0.05),
                systems: vec!["FA".to_string()],
                title: r.module.name.clone(),
                properties: p,
                sources: s,
                confidence: 0.4,
                ..Default::default()
            });
            out.modules.push(tag.clone());
            out.new.push(tag.clone());
            for e in new.iter_mut().filter(|e| unmonitored.contains(&e.tag)) {
                e.properties.insert(
                    "CORRECTION".to_string(),
                    format!("design: no fire alarm input; as installed: monitor module {tag} ({})", r.module.source),
                );
            }
        }
    }
    out.inputs_left = inputs
        .iter()
        .zip(&free)
        .filter(|(_, f)| f.0 || f.1)
        .map(|(i, f)| format!("{} {}{}", i.address, i.text, if f.0 && f.1 { "" } else { " (one half)" }))
        .take(100)
        .collect();
    sp.mep.equipment.extend(new);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadaddy_geom::Vec2;

    fn t(v: &str, x: f64, y: f64, h: f64) -> TextItem {
        TextItem { value: v.into(), at: Vec2::new(x, y), height: h, rotation: 0.0 }
    }

    #[test]
    fn the_shipped_rules_read() {
        let r = rules();
        assert!(r.valves.len() >= 6 && !r.tamper_words.is_empty() && !r.flow_words.is_empty());
        for k in &r.match_order {
            assert!(r.valve(k).is_some(), "{k}");
        }
        assert!(r.group_gap_h > 0.0 && r.same_valve_ft > 0.0 && !r.switch.tamper_kind.is_empty() && !r.module.kind.is_empty());
    }

    #[test]
    fn sizes_heights_and_addresses_read_as_printed() {
        assert_eq!(size_of("4\" BUTTERFLY VALVE W/ TAMPER SWITCH"), "4\"");
        assert_eq!(size_of("2-1/2\" FLOOR CONTROL VALVE"), "2-1/2\"");
        assert_eq!(size_of("7'-0\" AFF (SEE DETAIL) 2\" FLOOR CONTROL VALVE"), "2\"");
        assert_eq!(size_of("FLOOR CONTROL ASSEMBLY"), "");
        assert_eq!(aff_of("6'-0\" AFF (SEE DETAIL 3)"), Some(6.0));
        assert_eq!(aff_of("5'-6\" A.F.F."), Some(5.5));
        assert_eq!(aff_of("FLOOR CONTROL VALVE"), None);
        assert!(is_address("N2.12.1") && is_address("N2.M14") && !is_address("1.5") && !is_address("3.") && !is_address("W/"));
        assert!(is_note("2. ALL CONTROL VALVES SHALL BE SUPERVISED") && is_note("PROVIDE A FLOW SWITCH") && !is_note("4\" BUTTERFLY VALVE"));
    }

    /// A riser diagram (no plan): its floor control valves under their floor's system name, the
    /// supply's butterfly valve with its tamper switch over a check valve, the riser manifold, a
    /// post indicator with a lone tamper label; a check valve, a hose valve, a drain, a note and a
    /// legend name no supervised valve.
    fn riser_page() -> Vec<TextItem> {
        vec![
            t("RISER DETAIL", 10.0, 95.0, 0.4),
            t("3RD FLOOR SYSTEM", 40.0, 80.0, 0.1),
            t("2\" FLOOR CONTROL VALVE", 40.0, 79.85, 0.1),
            t("5'-6\" AFF", 40.0, 79.7, 0.1),
            t("2ND FLOOR SYSTEM", 40.0, 70.0, 0.1),
            t("2\" FLOOR CONTROL VALVE", 40.0, 69.85, 0.1),
            t("1ST FLOOR SYSTEM", 40.0, 60.0, 0.1),
            t("2-1/2\" FLOOR CONTROL VALVE", 40.0, 59.85, 0.1),
            t("RISER MANIFOLD W/", 20.0, 55.0, 0.1),
            t("DRAIN AND RELIEF VALVE", 20.0, 54.85, 0.1),
            t("4\" CHECK VALVE", 20.0, 50.0, 0.1),
            t("4\" BUTTERFLY", 20.0, 48.0, 0.1),
            t("VALVE W/ TAMPER", 20.0, 47.85, 0.1),
            t("SWITCH", 20.0, 47.7, 0.1),
            t("POST INDICATOR VALVE", 60.0, 40.0, 0.1),
            t("TAMPER SWITCH", 60.0, 40.5, 0.1),
            t("2 1/2\" HOSE VALVE W/ CAP", 60.0, 30.0, 0.1),
            t("1\" TEST AND DRAIN VALVE", 70.0, 30.0, 0.1),
            t("1. ALL CONTROL VALVES SHALL BE SUPERVISED.", 5.0, 10.0, 0.1),
            t("VALVE LEGEND", 80.0, 90.0, 0.12),
            t("OS&Y GATE VALVE", 80.0, 89.0, 0.1),
            t("BUTTERFLY VALVE", 80.0, 88.0, 0.1),
        ]
    }

    #[test]
    fn a_riser_diagrams_supervised_valves_are_read_with_their_floors_and_switches() {
        let c = callouts(&riser_page(), "FP-3", None);
        let kinds: Vec<(&str, &str)> = c.iter().map(|c| (c.kind.as_str(), c.level.as_str())).collect();
        assert_eq!(kinds.iter().filter(|(k, _)| *k == "floor_control").map(|(_, l)| *l).collect::<Vec<_>>().len(), 3, "{kinds:?}");
        assert!(kinds.contains(&("floor_control", "Level 3")) && kinds.contains(&("floor_control", "Level 1")), "{kinds:?}");
        let bf = c.iter().find(|c| c.kind == "butterfly").expect("butterfly");
        assert!(bf.tamper.is_some() && bf.size == "4\"", "{bf:?}");
        let piv = c.iter().find(|c| c.kind == "post_indicator").expect("piv");
        assert!(piv.tamper.as_deref().is_some_and(|w| w.contains("TAMPER")), "a lone tamper label beside it is its: {piv:?}");
        assert!(c.iter().any(|c| c.kind == "riser_manifold"));
        assert_eq!(c.len(), 6, "no check, hose or drain valve, note or legend row: {c:?}");
        let fcv3 = c.iter().find(|c| c.level == "Level 3").expect("L3");
        assert_eq!(fcv3.bottom_ft, Some(5.5));
    }

    #[test]
    fn a_valve_on_the_riser_diagram_and_its_floor_plan_is_one_and_two_copies_of_a_detail_are_one() {
        let riser = callouts(&riser_page(), "FP-3", None);
        let again = callouts(&riser_page(), "shop p.4", None);
        let to = |p: P| [p[0] * 12.0, p[1] * 12.0];
        let plan = callouts(&[t("FLOOR CONTROL ASSEMBLY", 10.0, 10.0, 0.1)], "shop p.2", Some(("Level 2", &to)));
        assert_eq!(plan.len(), 1);
        let all: Vec<Callout> = riser.iter().chain(&again).chain(&plan).cloned().collect();
        let v = merge(&all, 12.0);
        let n = |k: &str| v.iter().filter(|v| v.kind == k).count();
        assert_eq!((n("floor_control"), n("butterfly"), n("post_indicator"), n("riser_manifold")), (3, 1, 1, 1), "{v:?}");
        let l2 = v.iter().find(|v| v.kind == "floor_control" && v.level == "Level 2").expect("L2");
        assert!(l2.at.is_some() && l2.size == "2\"", "the plan gives its place, the riser its size: {l2:?}");
    }

    fn fp_spec() -> BuildingSpec {
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        sp.levels.clear();
        for (i, n) in ["Level 1", "Level 2", "Level 3"].iter().enumerate() {
            sp.levels.push(cadaddy_walk3d::Level {
                name: (*n).into(),
                elevation_ft: 10.0 * i as f64,
                height_ft: 10.0,
                ceiling_ft: 9.0,
                region: None,
                base: None,
                attr: None,
                sheet: None,
            });
        }
        let riser = callouts(&riser_page(), "FP-3", None);
        let to = |p: P| [p[0] * 12.0, p[1] * 12.0];
        let plan = callouts(&[t("FLOOR CONTROL ASSEMBLY", 10.0, 10.0, 0.1)], "FP-102", Some(("Level 2", &to)));
        let valves = merge(&riser.into_iter().chain(plan).collect::<Vec<_>>(), 12.0);
        let levels: Vec<(String, f64)> = sp.levels.iter().map(|l| (l.name.clone(), l.elevation_ft)).collect();
        let left = into_equipment(&valves, &mut sp.mep, &levels, 12.0);
        assert!(left.is_empty(), "every valve is placed beside the riser's: {left:?}");
        sp
    }

    #[test]
    fn every_supervised_valve_gets_its_switches_and_one_with_no_fire_alarm_input_is_a_conflict_corrected() {
        // The fire alarm riser lists one dual input per floor system, nothing else.
        let fa = vec![(
            "FA-1".to_string(),
            vec![
                t("N2.11.1 SPRINKLER ZONE A TAMPER AND WATERFLOW", 10.0, 30.0, 0.1),
                t("SPRINKLER ZONE B TAMPER AND WATERFLOW", 10.0, 28.0, 0.1),
                t("N2.12.1", 9.0, 27.8, 0.1),
                t("SPRINKLER ZONE C TAMPER AND WATERFLOW", 10.0, 26.0, 0.1),
                t("N2.13.1", 9.0, 26.0, 0.1),
                t("SPRINKLER TAMPER ZONE 7", 40.0, 30.0, 0.1),
                t("4. CONNECT ALL WATERFLOW AND TAMPER SWITCHES TO THE FACP.", 40.0, 10.0, 0.1),
            ],
        )];
        let inputs = fa_inputs(&fa);
        assert_eq!(inputs.len(), 3, "{inputs:?}");
        assert!(inputs.iter().all(|i| i.tamper && i.flow));
        let mut sp = fp_spec();
        let valves = sp.mep.equipment.iter().filter(|e| e.kind == VALVE_KIND).count();
        assert_eq!(valves, 6);
        let done = supervise(&mut sp, &inputs, &[]);
        // 3 floor control assemblies (tamper + flow), the butterfly and the PIV (tamper), the
        // manifold (flow): 5 tamper, 4 flow.
        assert_eq!((done.tamper_switches, done.flow_switches), (5, 4), "{done:?}");
        let switches: Vec<&MepEquipment> = sp.mep.equipment.iter().filter(|e| e.kind.starts_with("fa_") && e.kind.ends_with("_switch")).collect();
        assert_eq!(switches.len(), 9);
        // The floor systems take the three inputs; the butterfly, the PIV and the manifold have none.
        assert_eq!(done.addressed, 6);
        assert_eq!(done.no_input.len(), 3, "{:?}", done.no_input);
        for s in &switches {
            let p = &s.properties;
            assert!(p.contains_key("FA_ADDRESS") || p.get("FA_CONFLICT").is_some_and(|v| v == "yes"), "each has an address or an RFI: {p:?}");
            assert!(p.get("BASIS").is_some_and(|b| !b.is_empty()) && p.contains_key("PROVENANCE"));
        }
        let fcv = switches.iter().filter(|s| s.properties.get("VALVE").is_some_and(|v| v.contains("floor control"))).count();
        assert_eq!(fcv, 6);
        assert!(
            switches
                .iter()
                .filter(|s| s.properties.contains_key("FA_ADDRESS"))
                .all(|s| s.properties.get("VALVE").is_some_and(|v| v.contains("floor control")))
        );
        // The drawn butterfly's tamper switch is drawn; the manifold's flow switch is the rule's.
        let bf = switches.iter().find(|s| s.properties.get("VALVE").is_some_and(|v| v.contains("butterfly"))).expect("bf switch");
        assert_eq!(bf.properties.get("PROVENANCE").map(String::as_str), Some("drawn"));
        let mf = switches.iter().find(|s| s.properties.get("VALVE").is_some_and(|v| v.contains("manifold"))).expect("manifold switch");
        assert_eq!(mf.properties.get("PROVENANCE").map(String::as_str), Some("inferred"));
        assert!(mf.properties.get("CORRECTION").is_some_and(|c| c.contains("monitor module")));
        assert_eq!(done.modules.len(), 3);
        // Each switch and module stands (or goes) with its valve: set beside it, by its tag; the
        // riser's other valves beside the placed one.
        for e in sp.mep.equipment.iter().filter(|e| mine(e)) {
            let pos = e.sources.get("position").cloned().unwrap_or_default();
            let valve = e.properties.get("SUPERVISES_VALVE").cloned().unwrap_or_default();
            assert!(pos.starts_with(&format!("beside {valve} ")), "{pos}");
            assert_eq!(e.properties.get("MOUNTED_ON"), Some(&valve), "on its valve, not a wall");
        }
        let unplaced_valves =
            sp.mep.equipment.iter().filter(|e| e.kind == VALVE_KIND && !e.sources.get("position").is_some_and(|p| p.starts_with("at its callout")));
        for e in unplaced_valves {
            let pos = e.sources.get("position").cloned().unwrap_or_default();
            assert!(pos.starts_with("beside FPV-") || pos.starts_with("at the riser's plan point (another floor's valve FPV-"), "{pos}");
        }
        // The requirements raise one RFI per switch with no input, none for the addressed ones.
        let d = cadaddy_doc::Drawing::new_imperial();
        let ev = super::super::requirements::evaluate(&d, Some(&sp));
        let rfis: Vec<&cadaddy_walk3d::rfi::Rfi> = ev.rfis.iter().filter(|r| r.topic.contains("FA-SUPERVISORY-INPUT")).collect();
        assert_eq!(rfis.len(), 3, "{rfis:?}");
        assert!(rfis.iter().all(|r| r.about.starts_with("no fire alarm input") && r.assumed.contains("monitor module")), "{rfis:?}");
        let o = ev.outcomes.iter().find(|o| o.id == "FA-SUPERVISORY-INPUT").expect("outcome");
        assert_eq!((o.objects, o.documented, o.missing), (9, 6, 3));
        // A re-run makes the same, not twice as many.
        let again = supervise(&mut sp, &inputs, &[]);
        assert_eq!(again.new.len(), done.new.len());
        assert_eq!(sp.mep.equipment.iter().filter(|e| mine(e)).count(), done.new.len());
    }

    /// A floor plan's callout lettered outside the building on a leader: the valve is on the floor's
    /// sprinkler pipe nearest it (inside the plan, where the build can place it), and the riser's
    /// other valves stand beside it; a callout with no pipe in reach keeps its own place.
    #[test]
    fn a_plan_callouts_valve_is_on_the_pipe_nearest_it_and_the_risers_valves_beside_it() {
        let mut mep = Mep::default();
        mep.runs.push(cadaddy_walk3d::MepRun {
            system: super::super::printfp::SYSTEM.into(),
            level: "Level 2".into(),
            points: vec![[0.0, 0.0], [1200.0, 0.0]],
            size_in: [2.0, 0.0],
            bottoms_ft: vec![9.0],
            objects: Vec::new(),
            id: String::new(),
            encased: false,
            size_source: String::new(),
            height_source: String::new(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: "FP-102".into(),
            slope_in_per_ft: 0.0,
            made: cadaddy_walk3d::Made::Drawn,
            basis: String::new(),
            corrections: Vec::new(),
            storey_points: Default::default(),
        });
        let to = |p: P| [p[0] * 12.0, p[1] * 12.0];
        // 8 ft above the main (in sheet inches), and one 60 ft off any pipe.
        let mut calls = callouts(&[t("FLOOR CONTROL ASSEMBLY", 10.0, 8.0, 0.1)], "FP-102", Some(("Level 2", &to)));
        calls.extend(callouts(&[t("ZONE CONTROL VALVE", 10.0, 60.0, 0.1)], "FP-103", Some(("Level 2", &to))));
        calls.extend(callouts(&riser_page(), "FP-3", None).into_iter().filter(|c| c.kind == "butterfly"));
        let valves = merge(&calls, 12.0);
        assert_eq!(valves.len(), 3, "{valves:?}");
        let left = into_equipment(&valves, &mut mep, &[], 12.0);
        assert!(left.is_empty());
        let at = |k: &str| {
            mep.equipment
                .iter()
                .filter(|e| e.properties.get("CALLOUT").is_some_and(|c| c.contains(k)))
                .map(|e| ((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0, e.sources.get("position").cloned().unwrap_or_default()))
                .collect::<Vec<_>>()
        };
        let fca = at("ASSEMBLY");
        assert!(fca.first().is_some_and(|(_, y, why)| y.abs() < 1e-6 && why.starts_with("on the sprinkler pipe")), "{fca:?}");
        let far = at("ZONE");
        assert!(far.first().is_some_and(|(_, y, why)| *y > 700.0 && why.starts_with("at its callout")), "{far:?}");
        // The butterfly (no floor, no place) on the lowest floor, beside the riser's valve on it.
        let bf = mep.equipment.iter().find(|e| e.properties.get("VALVE_TYPE").is_some_and(|k| k == "butterfly")).expect("butterfly");
        assert_eq!(bf.level, "Level 2");
        assert!(((bf.min[1] + bf.max[1]) / 2.0).abs() < 1e-6, "{bf:?}");
    }

    #[test]
    fn switches_the_fire_alarm_plans_draw_are_not_built_twice_and_hostile_input_reads_nothing() {
        let mut sp = fp_spec();
        let drawn = vec![("flow_switch".to_string(), "Level 2".to_string(), "FS-1".to_string())];
        let done = supervise(&mut sp, &[], &drawn);
        assert_eq!(done.drawn_by_fa, 1);
        assert_eq!(done.tamper_switches + done.flow_switches, 9);
        assert_eq!(sp.mep.equipment.iter().filter(|e| e.kind == "fa_flow_switch").count(), 3);
        // Hostile texts: huge, NaN, empty.
        let bad = vec![t("", f64::NAN, 1.0, 0.1), t(&"BUTTERFLY ".repeat(10_000), 0.0, 0.0, 0.1), t("FLOOR CONTROL VALVE", 0.0, 0.0, f64::INFINITY)];
        assert!(callouts(&bad, "x", None).is_empty());
        assert!(fa_inputs(&[("x".into(), bad)]).is_empty());
        assert!(merge(&[], 12.0).is_empty());
    }
}
