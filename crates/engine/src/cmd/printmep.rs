//! Print-set MEP (Q5272): ductwork read on the mechanical plans and piping on the plumbing
//! plans of a print set, each sheet on its own, each run on its sheet's level.
//!
//! A job's drawing holds its plan sheets side by side (one rectangle each, with the handles its
//! import made); the readers see one sheet at a time, cut out of it, so an electrical or
//! architectural sheet never adds ducts or pipes, and what one sheet's tags say never reaches
//! another sheet's lines. What a sheet reads is moved onto the architectural plan of its level
//! (same sheet size: the same title block and plan placement) so a level's trades line up.

use cadaddy_doc::{Drawing, EntityStore, Space};
use cadaddy_mepfix::key;
use cadaddy_walk3d::{BuildingSpec, Level, Mep, MepKind, MepRun};
use serde_json::{Value, json};
use std::collections::BTreeMap;

use crate::Session;

/// How many runs a print set may add (hostile or huge sets).
const MAX_SET_RUNS: usize = 50_000;
/// How many sheets one read takes.
const MAX_SHEETS: usize = 500;
/// Invert notes kept per sheet and per set.
const MAX_SHEET_INVERTS: usize = 200;
const MAX_SET_INVERTS: usize = 2_000;
/// How near a drain an invert note is printed (feet): farther, it is another drawing's.
const INVERT_REACH_FT: f64 = 6.0;

/// An invert note a plan prints: its depth, its text, and the points it marks (along its text,
/// and the far end of a leader drawn from it).
struct InvertNote {
    depth_ft: f64,
    text: String,
    points: Vec<[f64; 2]>,
}

/// A character's width in its text's height (a plan's sans-serif text), for the box a note
/// covers: its insertion point is its left end.
const CHAR_WIDTH: f64 = 0.6;

/// The longest leader line from a note, in its text's heights.
const LEADER_MAX_H: f64 = 12.0;
/// The most pieces a leader is drawn in (a shoulder and a bend: three).
const LEADER_MAX_PIECES: usize = 3;

/// The invert notes of a sheet: each with points along its text's box (horizontal text: its
/// width from its characters) and the far end of each leader line that starts at the box
/// (within a text height of it, no longer than [`LEADER_MAX_H`] heights).
fn invert_notes(sub: &Drawing) -> Vec<InvertNote> {
    let mut out: Vec<(InvertNote, f64)> = cadaddy_mepfix::sheet_facts::texts(sub)
        .into_iter()
        .take(200_000)
        .filter_map(|t| {
            let depth_ft = super::mep::invert_tag(&t.value)?;
            let (x, y, h) = (t.at.x, t.at.y, t.height);
            let w = if t.rotation.abs() <= 0.01 { CHAR_WIDTH * h * t.value.trim().chars().count() as f64 } else { 0.0 };
            let points = (0..=4).flat_map(|k| [[x + w * f64::from(k) / 4.0, y], [x + w * f64::from(k) / 4.0, y + h]]).collect();
            Some((InvertNote { depth_ft, text: t.value.trim().to_string(), points }, h))
        })
        .take(MAX_SHEET_INVERTS)
        .collect();
    if out.is_empty() {
        return Vec::new();
    }
    // Every straight piece: lines, and open polylines' segments (a leader drawn with a bend
    // or a shoulder is one, or pieces of lines joined end to end).
    let lines: Vec<([f64; 2], [f64; 2])> = sub
        .model
        .iter()
        .take(2_000_000)
        .flat_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Line(l) => vec![([l.a.x, l.a.y], [l.b.x, l.b.y])],
            cadaddy_doc::EntityKind::LwPolyline(p) if !p.closed && p.vertices.len() <= LEADER_MAX_PIECES + 1 => {
                p.vertices.windows(2).filter_map(|w| if let [a, b] = w { Some(([a.p.x, a.p.y], [b.p.x, b.p.y])) } else { None }).collect()
            }
            _ => Vec::new(),
        })
        .filter(|(a, b)| a.iter().chain(b).all(|v| v.is_finite()))
        .collect();
    for (note, h) in &mut out {
        let h = *h;
        // The text's baseline and top, start to end.
        let base: Vec<[f64; 2]> = note.points.iter().step_by(2).copied().collect();
        let top: Vec<[f64; 2]> = note.points.iter().skip(1).step_by(2).copied().collect();
        let near_box = |p: [f64; 2]| {
            [&base, &top].iter().any(|row| match (row.first(), row.last()) {
                (Some(a), Some(b)) => seg_dist(p, *a, *b) <= h,
                _ => false,
            })
        };
        let mut ends: Vec<[f64; 2]> = Vec::new();
        let dist = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
        let join = 0.25 * h;
        for (a, b) in &lines {
            // A leader starts at the note's box and runs off it, piece by piece (each next piece
            // starting where the last ended), no longer than LEADER_MAX_H heights in all.
            let (mut far, mut len) = match (near_box(*a), near_box(*b)) {
                (true, false) => (*b, dist(*a, *b)),
                (false, true) => (*a, dist(*a, *b)),
                _ => continue,
            };
            let mut used = vec![(*a, *b)];
            for _ in 0..LEADER_MAX_PIECES {
                if len > LEADER_MAX_H * h {
                    break;
                }
                let next = lines
                    .iter()
                    .find(|(c, d)| !used.contains(&(*c, *d)) && (dist(*c, far) <= join || dist(*d, far) <= join) && !near_box(*c) && !near_box(*d));
                let Some((c, d)) = next else { break };
                used.push((*c, *d));
                let to = if dist(*c, far) <= dist(*d, far) { *d } else { *c };
                len += dist(far, to);
                far = to;
            }
            if len <= h || len > LEADER_MAX_H * h || near_box(far) {
                continue;
            }
            ends.push(far);
            if ends.len() >= 8 {
                break;
            }
        }
        note.points.extend(ends);
    }
    out.into_iter().map(|(n, _)| n).collect()
}
use crate::cmd::helpers::seg_dist_pts as seg_dist;

/// Feet to one decimal (never `-0.0`).
pub(crate) fn r1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0 + 0.0
}

/// One imported sheet of the drawing.
#[derive(Clone, Debug, Default)]
pub(crate) struct SheetRef {
    /// `M-101`.
    pub number: String,
    /// The level code the print set gives it (`1`, `R`), empty when none.
    pub level: String,
    /// `M`, `P`, `A`, `E`…
    pub discipline: String,
    /// `plan`, `enlarged_plan`…
    pub kind: String,
    /// Where it sits in the drawing, `[x0, y0, x1, y1]`.
    pub rect: [f64; 4],
    /// The handles its import made, `lo..hi` (none: what lies in `rect`).
    pub span: Option<(u64, u64)>,
    /// Its scale as printed (`1/8" = 1'-0"`), for a sheet left at paper size.
    pub scale_text: Option<String>,
    /// Every level this sheet covers (a typical-floor plan).  Empty = only `level`.
    pub levels: Vec<String>,
    /// The one view of a several-view sheet this is (`[x0, y0, x1, y1]`): only what lies in it
    /// is read. None: the whole sheet.
    pub view: Option<[f64; 4]>,
    /// Its title as classify read it (empty when none).
    pub title: String,
}

impl SheetRef {
    /// Whether the sheet is a plan (a floor plan or an enlarged one).
    pub fn is_plan(&self) -> bool {
        matches!(self.kind.as_str(), "plan" | "enlarged_plan")
    }
    /// Whether model elements are read off this sheet: a plan on a building level. A plan of no
    /// level (uncertain, not answered yet) or on the site datum is a reference sheet.
    pub fn builds(&self) -> bool {
        self.is_plan() && building_level(&self.level)
    }
    /// Whether it is a combined mechanical and plumbing sheet: by its number's letters (`ME7`),
    /// its title (`M.E.P. ROOF PLAN`) or its discipline (rule data
    /// `sheets.combined_mech_plumbing_codes`, Q6891/Q6947).
    pub fn combined(&self) -> bool {
        cadaddy_mepfix::sheet_facts::combined_mech_plumbing(&self.number, &self.title)
            || cadaddy_mepfix::sheet_facts::combined_mech_plumbing(&self.discipline, "")
    }
    /// The trades read on this sheet: ducts on mechanical plans, pipes on plumbing plans, both on
    /// a combined mechanical and plumbing plan (Q6947: an `MEP ROOF PLAN` numbered `ME`, whose
    /// discipline reads mechanical, draws the roof's gas piping beside its ductwork; Q6891: a
    /// combined plan's piping is read as a plumbing plan's).
    pub fn trades(&self) -> Vec<MepKind> {
        if !self.builds() {
            return Vec::new();
        }
        if self.combined() {
            return vec![MepKind::Duct, MepKind::Pipe];
        }
        match self.discipline.to_ascii_uppercase().as_str() {
            "M" => vec![MepKind::Duct],
            "P" => vec![MepKind::Pipe],
            _ => Vec::new(),
        }
    }
    /// Whether `trade` is read on this sheet ([`SheetRef::trades`]).
    pub fn reads(&self, trade: MepKind) -> bool {
        self.trades().contains(&trade)
    }
}

/// Whether a print-set level code is a building level elements go on: not empty, not the
/// site datum (`SITE`, `GRADE`).
pub(crate) fn building_level(code: &str) -> bool {
    let c = code.trim();
    !c.is_empty() && !cadaddy_walk3d::levels::is_datum_name(c)
}

/// The spec's level name for a print-set level code: `1` → `Level 1`, `R` → `Roof`.
pub(crate) fn level_name(code: &str) -> String {
    let c = code.trim();
    match c {
        "" => "Level 1".to_string(),
        "R" | "r" => "Roof".to_string(),
        l if l.eq_ignore_ascii_case(cadaddy_walk3d::levels::MEZZANINE_CODE) => "Mezzanine".to_string(),
        l if l.chars().all(|ch| ch.is_ascii_digit()) => format!("Level {l}"),
        l => l.to_string(),
    }
}

/// What one sheet read.
#[derive(Clone, Debug, Default)]
pub(crate) struct SheetRead {
    pub sheet: String,
    pub level: String,
    pub trade: &'static str,
    pub runs: usize,
    pub length_ft: f64,
    pub terminals: usize,
    pub equipment: usize,
    pub warnings: Vec<String>,
    /// Pipe sheets: feet by system, then by size (`4"`).
    pub by_system: BTreeMap<String, BTreeMap<String, f64>>,
    /// Pipe sheets: runs followed on past their tags' reach (Q6181) and their length.
    pub followed_runs: usize,
    pub followed_ft: f64,
    /// Pipe sheets: the plan's marks its pipe reading left out (Q6890).
    pub marks: super::mep::Marks,
    /// Duct sheets: the air device tags naming no drawn device or duct end, none built for
    /// them (Q6871), as `WG7 (10x10, 200 CFM)`.
    pub unbuilt_air_tags: Vec<String>,
    /// Pipe sheets read over a screened background: the self-check's line (its pipe on its pipe
    /// pen, else nothing built from it: [`super::mep::PenCheck`]).
    pub pen_check: Option<String>,
}

impl SheetRead {
    pub fn to_json(&self) -> Value {
        let mut out = json!({
            "sheet": self.sheet, key::LEVEL: self.level, "trade": self.trade, "runs": self.runs,
            "length_ft": r1(self.length_ft), "terminals": self.terminals,
            "equipment": self.equipment, "warnings": self.warnings,
        });
        if !self.unbuilt_air_tags.is_empty() {
            out["unbuilt_air_device_tags"] = json!(self.unbuilt_air_tags);
        }
        if self.trade == "pipe" {
            out["by_system"] = json!(
                self.by_system
                    .iter()
                    .map(|(sy, sizes)| (
                        sy.clone(),
                        sizes.iter().map(|(z, ft)| (z.clone(), json!(r1(*ft)))).collect::<serde_json::Map<_, _>>().into()
                    ))
                    .collect::<serde_json::Map<String, Value>>()
            );
            out["followed_runs"] = json!(self.followed_runs);
            out["followed_ft"] = json!(r1(self.followed_ft));
            let m = &self.marks;
            if m.total_ft() > 0.0 {
                out["marks_ft"] = json!({
                    "curves": r1(m.curves_ft), "rings": m.rings, "rings_ft": r1(m.rings_ft), "leaders": r1(m.leaders_ft),
                    "outlines": r1(m.outlines_ft), "hatching": r1(m.hatch_ft),
                });
            }
            if m.untyped_ft > 0.0 {
                out["untyped_ft"] = json!(r1(m.untyped_ft));
            }
            if let Some(c) = &self.pen_check {
                out["pen_check"] = json!(c);
            }
        }
        out
    }
}

/// A pipe's size as a plan prints it (`4"`, `1-1/2"`, `0.75"`).
pub(crate) fn size_label(inches: f64) -> String {
    let whole = inches.trunc();
    let frac = inches - whole;
    let eighths = (frac * 8.0).round();
    if (frac * 8.0 - eighths).abs() > 1e-6 {
        return format!("{}\"", r1(inches));
    }
    let f = match eighths as u8 {
        0 => String::new(),
        8 => return format!("{}\"", whole + 1.0),
        n => {
            let (mut a, mut b) = (u32::from(n), 8u32);
            while a % 2 == 0 && b > 1 {
                a /= 2;
                b /= 2;
            }
            format!("{a}/{b}")
        }
    };
    match (whole > 0.0, f.is_empty()) {
        (_, true) => format!("{whole}\""),
        (true, false) => format!("{whole}-{f}\""),
        (false, false) => format!("{f}\""),
    }
}

/// What a print set's M and P plans read: the MEP parts, sheet by sheet.
#[derive(Clone, Debug, Default)]
pub(crate) struct SetRead {
    pub mep: Mep,
    pub sheets: Vec<SheetRead>,
    pub warnings: Vec<String>,
}

impl SetRead {
    pub fn length_ft(&self, trade: &str) -> f64 {
        self.sheets.iter().filter(|s| s.trade == trade).map(|s| s.length_ft).sum()
    }
    pub fn runs(&self, trade: &str) -> usize {
        self.sheets.iter().filter(|s| s.trade == trade).map(|s| s.runs).sum()
    }
    /// The plumbing plans' marks their pipe reading left out, all sheets together.
    pub fn marks(&self) -> super::mep::Marks {
        self.sheets.iter().map(|s| s.marks).fold(super::mep::Marks::default(), |a, b| a.plus(&b))
    }
    pub fn to_json(&self) -> Value {
        json!({
            "duct_runs": self.runs("duct"),
            "duct_ft": r1(self.length_ft("duct")),
            "pipe_runs": self.runs("pipe"),
            "pipe_ft": r1(self.length_ft("pipe")),
            "terminals": self.mep.terminals.len(),
            "equipment": self.mep.equipment.len(),
            "sheets": self.sheets.iter().map(SheetRead::to_json).collect::<Vec<_>>(),
            "warnings": self.warnings,
        })
    }
}

/// The objects of one sheet of `d`, as a drawing of their own (tables and blocks kept).
pub(crate) fn sheet_drawing(d: &Drawing, sh: &SheetRef) -> Drawing {
    let mut out = d.clone();
    let mut store = EntityStore::new();
    let [x0, y0, x1, y1] = sh.rect;
    let mine: Vec<cadaddy_doc::Entity> = d
        .model
        .iter()
        .filter(|e| {
            let middle = || {
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                let (cx, cy) = ((b.min.x + b.max.x) / 2.0, (b.min.y + b.max.y) / 2.0);
                (cx.is_finite() && cy.is_finite()).then_some((cx, cy))
            };
            let on_sheet = match sh.span {
                Some((lo, hi)) => e.handle.0 >= lo && e.handle.0 < hi,
                None => middle().is_some_and(|(cx, cy)| cx >= x0 && cx <= x1 && cy >= y0 && cy <= y1),
            };
            // One view of a several-view sheet: its own plan only, never the other level's.
            on_sheet && sh.view.is_none_or(|[vx0, vy0, vx1, vy1]| middle().is_some_and(|(cx, cy)| cx >= vx0 && cx <= vx1 && cy >= vy0 && cy <= vy1))
        })
        .map(|e| (**e).clone())
        .collect();
    store.push_many(mine);
    out.model = store;
    out.building_spec = None.into();
    out.agent = None.into();
    out
}

/// Drawing units per building foot of a sheet left at paper size (its printed scale, else
/// 1/8" = 1'-0"); none when it was imported at its scale.
pub(crate) fn paper_units_per_foot(d: &Drawing, sh: &SheetRef) -> Option<f64> {
    let ext = d.extents(&Space::Model);
    let (w, h) = (ext.max.x - ext.min.x, ext.max.y - ext.min.y);
    let diag = (w * w + h * h).sqrt();
    if !(diag.is_finite() && diag > 1.0 && diag < 100.0) {
        return None;
    }
    let printed = sh.scale_text.as_deref().and_then(cadaddy_mepfix::sheet_reader::parse_scale).filter(|k| k.is_finite() && *k > 0.0 && *k <= 12.0);
    Some(printed.unwrap_or(0.125))
}

/// Where a sheet's reading goes: `to + (p - from) * k`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Placement {
    from: [f64; 2],
    to: [f64; 2],
    k: f64,
}

impl Placement {
    pub(crate) fn apply(&self, p: [f64; 2]) -> [f64; 2] {
        [self.to[0] + (p[0] - self.from[0]) * self.k, self.to[1] + (p[1] - self.from[1]) * self.k]
    }
}

/// Where `sh`'s reading goes: where its sheet draws it, scaled up from paper size by `k` about
/// the sheet's corner. It stays on its own sheet: the build places it onto its level's plan by
/// that sheet's registration (its grids, its tags, else its frame), as it does the sheet's
/// devices and damper tags. Moved onto the architectural sheet here, by the sheets' corners, it
/// would be read as the architectural sheet's and placed by that sheet's frame alone: a plan
/// drawn elsewhere on its sheet than the architectural plan is on its own put its ducts and
/// grilles feet away from its devices.
pub(crate) fn placement(sh: &SheetRef, k: f64) -> Placement {
    let own = sh.view.unwrap_or(sh.rect);
    let from = [own[0], own[1]];
    Placement { from, to: from, k }
}

/// A run's length, feet: along its path, or up a riser from its bottom to its top.
fn run_ft(r: &MepRun, upf: f64) -> f64 {
    match (r.top_ft, r.bottoms_ft.first()) {
        (Some(top), Some(bottom)) if top.is_finite() && bottom.is_finite() => (top - bottom).max(0.0),
        _ => path_ft(&r.points, upf),
    }
}

fn path_ft(points: &[[f64; 2]], upf: f64) -> f64 {
    let mut total = 0.0;
    for w in points.windows(2) {
        if let [a, b] = w {
            let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
            if d.is_finite() {
                total += d;
            }
        }
    }
    total / upf
}

/// What kind of reference sheet `title` names (`detail`), none for a plan's title.
fn reference_title(title: &str) -> Option<&'static str> {
    let up = title.to_ascii_uppercase();
    if let Some(what) = product_title(title) {
        return Some(what);
    }
    if up.contains("PLAN") {
        return None;
    }
    cadaddy_mepfix::wordrules::pairs("sheets.reference_words").iter().find(|(w, _)| up.contains(w)).map(|(_, k)| *k)
}

/// Whether the cut-out sheet `sub` says it is a plan: its title block's title or one of its view
/// titles names a plan (rules data `sheets.plan_view_words`, none of `sheets.not_plan_view_words`).
fn titled_plan(sub: &Drawing) -> bool {
    use cadaddy_mepfix::sheet_facts;
    let texts = sheet_facts::texts(sub);
    sheet_facts::identify_sheet(&texts).is_some_and(|id| sheet_facts::names_a_plan(&id.title))
        || sheet_facts::view_titles(sub, &texts).iter().any(|v| sheet_facts::names_a_plan(&v.title))
}

/// What a title naming a view of one product (`PLAN VIEW - HOOD #4`, `SECTION VIEW - MODEL ...`)
/// says its sheet is: a maker's or shop drawing (`sheets.product_view_titles`), not the building's
/// plan; none for any other title. Whole words (`VIEW`, not `REVIEW`).
fn product_title(title: &str) -> Option<&'static str> {
    let up = title.to_ascii_uppercase();
    let spaced = format!(" {} ", up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    cadaddy_mepfix::wordrules::first_rule("sheets.product_view_titles", |w| spaced.contains(&format!(" {w} "))).map(|r| r.value)
}

/// Whether the cut-out sheet `sub` is a details/schedules/diagrams sheet by its own titles: its
/// title block's title, else (no title read) its view titles when there are several and every
/// one is a reference view's.
fn reference_sheet(sub: &Drawing) -> Option<&'static str> {
    use cadaddy_mepfix::sheet_facts;
    let texts = sheet_facts::texts(sub);
    if let Some(id) = sheet_facts::identify_sheet(&texts)
        && !id.title.trim().is_empty()
    {
        return reference_title(&id.title);
    }
    let views = sheet_facts::view_titles(sub, &texts);
    let kinds: Vec<Option<&'static str>> = views.iter().map(|v| reference_title(&v.title)).collect();
    if kinds.len() < 2 || kinds.iter().any(Option::is_none) {
        return None;
    }
    kinds.into_iter().flatten().next()
}

/// What a plumbing sheet's (or view's) titles say of its piping ([`super::mep::PlanTitle`]): the
/// one system they give all its untagged piping (`SAN` for `PLUMBING LEVEL 1 - SANITARY`; none
/// when they name no system, several, or water, whose cold, hot and return need their tags), and
/// whether it is a waste and vent plan (its dashed lines its vent).
fn plan_title(sub: &Drawing) -> super::mep::PlanTitle {
    use cadaddy_mepfix::sheet_facts;
    let texts = sheet_facts::texts(sub);
    let mut titles: Vec<String> = sheet_facts::view_titles(sub, &texts).into_iter().map(|v| v.title).collect();
    if titles.is_empty()
        && let Some(id) = sheet_facts::identify_sheet(&texts)
    {
        titles.push(id.title);
    }
    let named: Vec<&String> = titles
        .iter()
        .filter(|t| {
            let up = t.to_ascii_uppercase();
            cadaddy_mepfix::wordrules::words("pipes.plan_title_system_words").iter().any(|w| up.contains(w))
        })
        .collect();
    let systems: Vec<Option<&'static str>> = named.iter().map(|t| super::mep::plan_system(t)).collect();
    let system = match systems.first() {
        Some(Some(first)) if systems.iter().all(|n| *n == Some(*first)) => Some(*first),
        _ => None,
    };
    // A waste and vent plan: a title naming the vent beside the waste (`WASTE AND VENT PLAN`).
    let dashed_vent = named.iter().any(|t| {
        let up = t.to_ascii_uppercase();
        let has = |w: &str| up.split(|c: char| !c.is_ascii_alphanumeric()).any(|x| x == w);
        has("VENT") && cadaddy_mepfix::wordrules::words("pipes.sanitary_title_words").iter().any(|w| has(w))
    });
    // The services its titles name, and whether it is below the floor (Q6891).
    let family = super::mep::linetypes::title_family(&titles);
    let below_floor = super::mep::linetypes::below_floor_title(&titles);
    super::mep::PlanTitle { system, dashed_vent, family, below_floor, ..Default::default() }
}

/// The regions of a sheet's riser and isometric diagrams (titled with no scale line,
/// [`cadaddy_mepfix::sheet_facts::diagram_titles`], or titled over a NOT TO SCALE line and named
/// a diagram by `sheets.diagram_view_words`, no plan): their lengths mean nothing, so they are
/// never a source of runs (Q6896). A view whose title names an isometric or a diagram
/// (`sheets.diagram_not_plan_words`) is one over any scale line (`SCALE: NONE`, or a scale
/// printed under an isometric of the piping the plan draws already) and though its title says
/// PLAN as well (Q6945: three `... ISOMETRIC PLAN` views over `SCALE: NONE` were read as 1,500 ft
/// of pipe on their floor).
pub(crate) fn diagram_regions(sub: &Drawing) -> Vec<[f64; 4]> {
    use cadaddy_mepfix::sheet_facts;
    let texts = sheet_facts::texts(sub);
    let words = cadaddy_mepfix::wordrules::words("sheets.diagram_view_words");
    let over_plan = cadaddy_mepfix::wordrules::words("sheets.diagram_not_plan_words");
    let names = |t: &str, w: &[&str]| cadaddy_mepfix::sheet_reader::title_names(t, w);
    let scaled = sheet_facts::view_titles(sub, &texts)
        .into_iter()
        .filter(|v| names(&v.title, words) && ((v.not_to_scale && !sheet_facts::names_a_plan(&v.title)) || names(&v.title, over_plan)));
    scaled
        .chain(sheet_facts::diagram_titles(sub, &texts))
        .filter_map(|v| v.region)
        .filter(|r| r.iter().all(|x| x.is_finite()) && r[2] > r[0] && r[3] > r[1])
        .take(MAX_DIAGRAM_REGIONS)
        .collect()
}

/// Where the schedules a sheet prints are (`[x0, y0, x1, y1]`): each table whose key column is a
/// tag's (`TAG`, `MARK`) or a number's (`FAN NO.`, `UNIT #`).
pub(crate) fn schedule_tables(sub: &Drawing, sheet: &str) -> Vec<[f64; 4]> {
    cadaddy_mepfix::equip_reader::read_tables_placed_keyed(sub, sheet, schedule_key)
        .into_iter()
        .map(|(_, b)| b)
        .filter(|b| b.iter().all(|v| v.is_finite()) && b[2] > b[0] && b[3] > b[1])
        .take(MAX_DIAGRAM_REGIONS)
        .collect()
}

/// A schedule's key column: a tag column ([`cadaddy_mepfix::equip_reader::is_tag_column`]) or a
/// word and its number sign (`FAN NO.`, `UNIT #`, `PUMP NUMBER`).
fn schedule_key(n: &str) -> bool {
    if cadaddy_mepfix::equip_reader::is_tag_column(n) {
        return true;
    }
    let up = n.trim().to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric() && c != '#').filter(|w| !w.is_empty()).collect();
    matches!(words.as_slice(), [w, "NO" | "NUMBER" | "#"] if w.chars().all(|c| c.is_ascii_alphabetic()) && w.len() >= 2)
}

/// Most diagram regions weighed on one sheet (a guard on hostile files).
const MAX_DIAGRAM_REGIONS: usize = 40;

/// A run lies in a diagram when at least this share of its length is inside one.
const IN_DIAGRAM_SHARE: f64 = 0.5;

/// `runs` less those lying in a diagram region ([`IN_DIAGRAM_SHARE`] of their length inside one),
/// and the feet left out (`upf` drawing units per foot).
pub(crate) fn runs_off_diagrams(runs: Vec<MepRun>, diagrams: &[[f64; 4]], upf: f64) -> (Vec<MepRun>, f64) {
    let inside = |p: [f64; 2]| diagrams.iter().any(|r| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3]);
    let (mut kept, mut left) = (Vec::with_capacity(runs.len()), 0.0);
    for r in runs {
        let (mut all, mut within) = (0.0, 0.0);
        for w in r.points.windows(2) {
            if let [a, b] = w {
                let l = (b[0] - a[0]).hypot(b[1] - a[1]);
                if !l.is_finite() {
                    continue;
                }
                all += l;
                if inside([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]) {
                    within += l;
                }
            }
        }
        // A run of one point (a riser's foot): by where it stands.
        let in_diagram = if all > 0.0 { within >= IN_DIAGRAM_SHARE * all } else { r.points.first().is_some_and(|p| inside(*p)) };
        if in_diagram {
            if upf > 0.0 {
                left += all / upf;
            }
        } else {
            kept.push(r);
        }
    }
    (kept, left)
}

/// The most unbuilt air device tags listed for one sheet.
const MAX_UNBUILT_LISTED: usize = 50;

/// An air device tag no device was built for, as listed: `WG7 (10x10, 200 CFM)`.
fn unbuilt_air_tag(t: &cadaddy_mepfix::duct_reader::UnbuiltAirTag) -> String {
    let mut what: Vec<String> = Vec::new();
    if let Some([w, h]) = t.size_in.filter(|s| s.iter().all(|v| v.is_finite())) {
        what.push(if h > 0.0 { format!("{w}x{h}") } else { format!("{w} round") });
    }
    if let Some(c) = t.cfm.filter(|c| c.is_finite()) {
        what.push(format!("{c} CFM"));
    }
    if what.is_empty() { t.mark.clone() } else { format!("{} ({})", t.mark, what.join(", ")) }
}

/// Read one sheet's trade into spec parts in `d`'s units (`upf` per foot).
#[cfg(test)]
fn read_sheet(d: &Drawing, sh: &SheetRef, trade: MepKind, upf: f64) -> (Mep, SheetRead) {
    read_sheet_with(d, sh, trade, upf, &super::linelegend::LineLegend::default(), &[], None)
}

/// [`read_sheet`], with the line-type codes the set's legend gives (Q6872) and the set's piping
/// legend line types (`line_types`): a plumbing plan's lines are typed by them where the plan's
/// own legend and tags leave them untyped (Q6891); a mechanical plan's gas and condensate piping
/// is read with its ducts. `roof_ft` the roof's height over the sheet's floor where its storey is
/// right under the roof (its ducts' turn-up symbols then rise to the roof: [`super::ductrisers`]).
fn read_sheet_with(
    d: &Drawing,
    sh: &SheetRef,
    trade: MepKind,
    upf: f64,
    legend: &super::linelegend::LineLegend,
    line_types: &[super::mep::linetypes::LegendLine],
    roof_ft: Option<f64>,
) -> (Mep, SheetRead) {
    let level = level_name(&sh.level);
    let mut read = SheetRead {
        sheet: sh.number.clone(),
        level: level.clone(),
        trade: if trade == MepKind::Duct { "duct" } else { "pipe" },
        ..SheetRead::default()
    };
    let sub = sheet_drawing(d, sh);
    if sub.model.is_empty() {
        read.warnings.push(format!("{}: no objects imported for this sheet", sh.number));
        return (Mep::default(), read);
    }
    let paper = paper_units_per_foot(&sub, sh);
    let sheet_upf = paper.unwrap_or(upf);
    // No MEP systems: the readers take them from the sheet's layers and tags.
    let spec = BuildingSpec {
        units_per_foot: sheet_upf,
        levels: vec![Level {
            name: level.clone(),
            elevation_ft: 0.0,
            height_ft: 10.0,
            ceiling_ft: 8.0,
            region: None,
            base: None,
            attr: None,
            sheet: None,
        }],
        mep: Mep::default(),
        ..BuildingSpec::default()
    };
    // A notes sheet (DO NOT SCALE, as the per-sheet duct read skips): its schedule tables'
    // parallel lines are not ducts. A plan prints the same general note (DO NOT SCALE, REFER TO
    // ARCHITECTURAL DRAWINGS) in its notes column: a sheet whose title or a view title names a
    // plan is read (Q6698: a mechanical floor plan with general notes read nothing).
    if trade == MepKind::Duct
        && let Some(note) = super::import_check::detect_do_not_scale(&sub)
        && !titled_plan(&sub)
    {
        read.warnings.push(format!("{}: a notes sheet (\"{note}\"): no ducts read", sh.number));
        return (Mep::default(), read);
    }
    // A sheet classify took for a plan (or had no entry for) whose own title block or view
    // titles say details, schedules or diagrams: their linework is no ductwork or piping.
    // Its own titles say so, or the title classify read names a view of one product (a shop
    // drawing whose title block the sheet's own reading misses).
    if let Some(what) = reference_sheet(&sub).or_else(|| product_title(&sh.title)) {
        read.warnings.push(format!("{}: a {what} sheet, not a plan: no {} read", sh.number, if trade == MepKind::Duct { "ducts" } else { "pipes" }));
        return (Mep::default(), read);
    }
    let mut mep = match trade {
        MepKind::Duct => {
            let plain = cadaddy_mepfix::duct_reader::read_ducts(&sub, &cadaddy_mepfix::truth::Sheet::default());
            // A print without a DUCT layer: its ductwork read from any layer at the sheet's own
            // scale (its printed plan scale when left at paper size), so a pair's gap is a duct
            // width its size tag can confirm.
            let net = if plain.runs.is_empty() { cadaddy_mepfix::duct_reader::read_ducts_any_layer_at(&sub, Some(sheet_upf)) } else { plain };
            // The air device tags that name no drawn device or duct end (Q6871): none is built
            // for them, so each is reported.
            read.unbuilt_air_tags = net.unbuilt_tags.iter().take(MAX_UNBUILT_LISTED).map(unbuilt_air_tag).collect();
            let mut m = super::readers::duct_mep(&net, &level, &sh.number, &spec);
            // A tag in a schedule the plan sheet prints (its tag or number column) is that row,
            // never a unit on the plan (Q6897: a fan schedule's `EF-1` cell beside the plan).
            let tables = schedule_tables(&sub, &sh.number);
            if !tables.is_empty() {
                let before = m.equipment.len();
                m.equipment.retain(|e| {
                    let c = [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0];
                    !tables.iter().any(|b| c[0] >= b[0] && c[0] <= b[2] && c[1] >= b[1] && c[1] <= b[3])
                });
                let dropped = before - m.equipment.len();
                if dropped > 0 {
                    read.warnings.push(format!("{}: {dropped} equipment tag(s) in the sheet's own schedules: rows, not units", sh.number));
                }
            }
            // A fuel-burning appliance's vent and combustion-air intake the mechanical plan
            // draws (Q6813): read by the pipe reader, kept as the appliance venting systems (its
            // other piping is left to its own readers).
            let mut t = Session::empty();
            t.open_drawing(sub.clone(), &sh.number, None);
            // (A combined plan's piping is read by the pipe pass, [`SheetRef::trades`].)
            let pipe_read = sh.reads(MepKind::Pipe);
            match super::mep::read_with(
                &t,
                &spec,
                None,
                super::mep::PlanTitle { legend: legend.clone(), line_types: line_types.to_vec(), ..super::mep::PlanTitle::default() },
            ) {
                Ok((systems, runs)) => {
                    // Its gas and condensate piping (Q6891): kept where no plumbing plan of the
                    // level draws that service ([`read_sheets`]).
                    let (piped, runs): (Vec<MepRun>, Vec<MepRun>) = runs.into_iter().partition(|r| {
                        // (Sized by its own tag, or followed on from a sized one: a mark's
                        // letter alone, a grille's `G`, is no gas line.)
                        let sized = r.size_source == "tag" || (r.size_source.starts_with("followed from") && r.size_source.contains('"'));
                        sized
                            && !pipe_read
                            && super::mep::linetypes::mechanical_plan_pipe(&r.system)
                            && systems.iter().any(|s| s.name == r.system && s.kind == MepKind::Pipe)
                    });
                    for sy in systems.iter().filter(|s| s.kind == MepKind::Pipe && piped.iter().any(|r| r.system == s.name)) {
                        if !m.systems.iter().any(|x| x.name == sy.name) {
                            m.systems.push(sy.clone());
                        }
                    }
                    let mut piped = super::runtidy::tidy_runs(piped, sheet_upf);
                    for r in &mut piped {
                        r.source_sheet.clone_from(&sh.number);
                        r.objects.clear();
                    }
                    m.runs.extend(piped);
                    let (vent_systems, mut vents) = super::appvent::mechanical_plan_runs(&systems, runs);
                    for r in &mut vents {
                        r.source_sheet.clone_from(&sh.number);
                        r.objects.clear();
                    }
                    for sy in vent_systems {
                        if !m.systems.iter().any(|x| x.name == sy.name) {
                            m.systems.push(sy);
                        }
                    }
                    m.runs.extend(super::runtidy::tidy_runs(vents, sheet_upf));
                }
                Err(e) => read.warnings.push(format!("{}: the appliance vent reader failed: {e}", sh.number)),
            }
            // The terminations its notes name at its ducts' open ends (Q6918): a keynote or a
            // plan note naming a wall cap, dryer hood or intake hood there (TYP: its like ends).
            m.equipment.extend(duct_end_notes(&sub, &m, &level, &sh.number, sheet_upf));
            // The risers its ducts go up through the roof in (Q6875): where its notes say so, and
            // on the storey under the roof where its turn-up symbols are.
            let whole = sh.view.map(|_| sheet_drawing(d, &SheetRef { view: None, ..sh.clone() }));
            let place = super::ductrisers::Place {
                level: level.clone(),
                sheet: sh.number.clone(),
                roof_ft,
                storey_ft: spec.levels.first().map_or(10.0, |l| l.height_ft),
                duct_bottom_ft: spec.mep.band_bottom_ft("duct").unwrap_or(10.0),
                whole: whole.as_ref(),
            };
            let devices: Vec<[f64; 2]> = m.terminals.iter().map(|t| t.at).collect();
            let (risers, named) = super::ductrisers::risers(&sub, &mut m.runs, &m.systems, &m.equipment, &devices, sheet_upf, &place);
            for name in named {
                if !m.systems.iter().any(|x| x.name == name) {
                    m.systems.push(super::readers::duct_system(&name, [6.0, 0.0]));
                }
            }
            m.runs.extend(risers);
            m
        }
        _ => {
            let title = super::mep::PlanTitle { legend: legend.clone(), line_types: line_types.to_vec(), ..plan_title(&sub) };
            // The inverts the sheet prints (`24" INVERT`): where its drains' depths come from.
            let invert_notes: Vec<InvertNote> = invert_notes(&sub);
            // The manifold bars it draws (fix-manifolds-not-from-plan-symbols): a plan of one
            // drainage or gas system (a sanitary plan) draws none. A view of a sheet sees its plan
            // only: whether the sheet's notes speak of manifolds is read off the whole sheet.
            let bars = if title.system.is_some() {
                Vec::new()
            } else {
                let notes_speak =
                    sh.view.is_some() && super::manifolds::speaks_of_manifolds(&sheet_drawing(d, &SheetRef { view: None, ..sh.clone() }));
                super::manifolds::find(&sub, sheet_upf, notes_speak)
            };
            // A sheet read whole (its plan view not isolated): its riser and isometric diagrams
            // are still no source of runs (Q6896); a sheet read in its plan's view has them cut.
            let diagrams = if sh.view.is_none() { diagram_regions(&sub) } else { Vec::new() };
            // (A plan of drainage alone, a sanitary plan, draws no valves: Q6982.)
            // (Its family by the plan's own titles, else by the job's title for its view.)
            let drains_only =
                |f: &super::mep::linetypes::Family| !f.systems.is_empty() && f.systems.iter().all(|y| super::pictvalves::no_valves_on(y));
            let drainage_plan = title.system.is_some_and(super::pictvalves::no_valves_on)
                || title.family.is_some_and(drains_only)
                || super::mep::linetypes::title_family(std::slice::from_ref(&sh.title)).is_some_and(drains_only);
            let mut t = Session::empty();
            t.open_drawing(sub, &sh.number, None);
            match super::mep::read_with_marks(&t, &spec, None, title) {
                Ok((systems, runs, marks, check)) => {
                    read.marks = marks;
                    if let Some(c) = check {
                        let line = c.line(&sh.number);
                        if !c.kept {
                            read.warnings.push(line.clone());
                        }
                        read.pen_check = Some(line);
                    }
                    let pipes: Vec<String> = systems.iter().filter(|s| s.kind == MepKind::Pipe).map(|s| s.name.clone()).collect();
                    let mut m = Mep {
                        runs: runs.into_iter().filter(|r| pipes.contains(&r.system)).collect(),
                        systems: systems.into_iter().filter(|s| s.kind == MepKind::Pipe).collect(),
                        ..Mep::default()
                    };
                    for r in &mut m.runs {
                        r.source_sheet.clone_from(&sh.number);
                        r.objects.clear();
                    }
                    if !diagrams.is_empty() {
                        let (kept, left_ft) = runs_off_diagrams(std::mem::take(&mut m.runs), &diagrams, sheet_upf);
                        m.runs = kept;
                        if left_ft > 0.0 {
                            read.warnings.push(format!("{}: pipe in a diagram view left out: {} ft", sh.number, r1(left_ft)));
                        }
                    }
                    m.runs = super::runtidy::tidy_runs(std::mem::take(&mut m.runs), sheet_upf);
                    // What was read as drainage too small to be one (Q6872), or as vent (Q6963):
                    // by the rule that retyped it.
                    let mut small: BTreeMap<&str, (f64, &cadaddy_walk3d::RunCorrection)> = BTreeMap::new();
                    for r in &m.runs {
                        if let Some(c) = r.corrections.iter().find(|c| c.key == key::SYSTEM) {
                            small.entry(c.rule.as_str()).or_insert((0.0, c)).0 += path_ft(&r.points, sheet_upf);
                        }
                    }
                    for (ft, c) in small.values() {
                        let kind = if super::plumbing::least_vent().source == c.rule {
                            "vent under the least vent size"
                        } else {
                            "drainage under the least drain size"
                        };
                        read.warnings.push(format!(
                            "{}: {} ft read as {kind} taken for {} ({} -> {}: {})",
                            sh.number,
                            r1(*ft),
                            c.corrected.split_whitespace().next().unwrap_or(""),
                            c.design,
                            c.corrected,
                            c.rule
                        ));
                    }
                    // Each drawn manifold bar and its valve, the pipe feeding it joined to it.
                    m.equipment.extend(super::manifolds::equipment(bars, &mut m.runs, &level, &sh.number, sheet_upf));
                    // The valves a plan that draws its pipe double (to scale: an enlarged plan, a
                    // detail) draws as their bodies across the pipe (Q6982), its size and system
                    // the pipe's. (Never a single-line plan's symbols; none in a diagram.)
                    if marks.double_line
                        && !drainage_plan
                        && let Ok(drawn) = t.doc()
                    {
                        let pictorial: Vec<super::pictvalves::Valve> = super::pictvalves::find(drawn, sheet_upf, &super::mep::pipe_codes())
                            .into_iter()
                            .filter(|v| !diagrams.iter().any(|r| v.at.x >= r[0] && v.at.x <= r[2] && v.at.y >= r[1] && v.at.y <= r[3]))
                            .collect();
                        m.equipment.extend(super::pictvalves::equipment(&pictorial, &m.runs, &level, &sh.number, sheet_upf));
                    }
                    // An invert is a drain's: one by a drainage run (within reach of its text or
                    // of its leader's end) is kept, at its point nearest the drain.
                    let reach = INVERT_REACH_FT * sheet_upf;
                    let drains: Vec<&MepRun> = m.runs.iter().filter(|r| super::ugplan::is_drainage(&r.system)).collect();
                    for note in invert_notes {
                        let nearest = note
                            .points
                            .iter()
                            .filter_map(|p| {
                                let d = drains
                                    .iter()
                                    .flat_map(|r| r.points.windows(2).filter_map(|w| if let [a, b] = w { Some(seg_dist(*p, *a, *b)) } else { None }))
                                    .fold(f64::INFINITY, f64::min);
                                d.is_finite().then_some((d, *p))
                            })
                            .min_by(|a, b| a.0.total_cmp(&b.0));
                        if let Some((d, at)) = nearest
                            && d <= reach
                        {
                            m.inverts.push(cadaddy_walk3d::MepInvert {
                                level: level.clone(),
                                at,
                                depth_ft: note.depth_ft,
                                text: note.text,
                                source_sheet: sh.number.clone(),
                            });
                        }
                    }
                    m
                }
                Err(e) => {
                    read.warnings.push(format!("{}: the pipe reader failed: {e}", sh.number));
                    Mep::default()
                }
            }
        }
    };
    // Into the drawing's units, onto the level's architectural plan.
    let k = if paper.is_some() { upf / sheet_upf } else { 1.0 };
    if paper.is_some() {
        read.warnings.push(format!("{}: at paper size; read at {} drawing units per foot", sh.number, sheet_upf));
    }
    let at = placement(sh, k);
    for r in &mut mep.runs {
        for p in &mut r.points {
            *p = at.apply(*p);
        }
    }
    for t in &mut mep.terminals {
        t.at = at.apply(t.at);
    }
    for v in &mut mep.inverts {
        v.at = at.apply(v.at);
    }
    for e in &mut mep.equipment {
        e.min = at.apply(e.min);
        e.max = at.apply(e.max);
    }
    // A segment drawn again (traced back and forth) is one run: the reading counts it once, as the
    // model does.
    if trade == MepKind::Duct {
        super::runtidy::drop_repeats(&mut mep.runs, upf, &|_| true);
    }
    read.runs = mep.runs.len();
    read.length_ft = mep.runs.iter().map(|r| run_ft(r, upf)).sum();
    read.terminals = mep.terminals.len();
    read.equipment = mep.equipment.len();
    let piped = |sys: &str| trade != MepKind::Duct || mep.systems.iter().any(|x| x.name == sys && x.kind == MepKind::Pipe);
    {
        for r in mep.runs.iter().filter(|r| piped(&r.system)) {
            let ft = run_ft(r, upf);
            *read.by_system.entry(r.system.clone()).or_default().entry(size_label(r.size_in[0])).or_insert(0.0) += ft;
            if r.size_source.starts_with("followed from") {
                read.followed_runs += 1;
                read.followed_ft += ft;
            }
        }
    }
    if read.runs == 0 {
        read.warnings.push(format!(
            "{} ({}): no {} runs read on this {} plan",
            sh.number,
            level,
            read.trade,
            if trade == MepKind::Duct { "mechanical" } else { "plumbing" }
        ));
    }
    (mep, read)
}

/// The terminations a mechanical plan's notes name at the open ends of the ducts read off it
/// (`mep`, sheet units), as [`super::ductcaps::read_notes`] reads them: its keynotes at their
/// markers and its plan notes. None where no note of the sheet names a termination.
pub(crate) fn duct_end_notes(sub: &Drawing, mep: &Mep, level: &str, sheet: &str, upf: f64) -> Vec<cadaddy_walk3d::MepEquipment> {
    let r = super::ductcaps::rules();
    if mep.runs.is_empty() {
        return Vec::new();
    }
    let texts = cadaddy_mepfix::sheet_facts::texts(sub);
    let lists = super::keynotes::lists(&texts);
    let keyed_notes = lists.iter().any(|l| l.notes.iter().any(|n| r.names_termination(&n.text)));
    if !keyed_notes && !texts.iter().any(|t| r.names_termination(&t.value)) {
        return Vec::new();
    }
    let (segs, boxes, rounds) = super::guided::keynote_marker_shapes(sub, &texts);
    let mut keyed: Vec<(String, String, [f64; 2])> = Vec::new();
    for (li, list) in lists.iter().enumerate() {
        if !list.notes.iter().any(|n| r.names_termination(&n.text)) {
            continue;
        }
        for (number, at) in super::keynotes::owned_tags(&texts, &segs, &boxes, &rounds, &lists, li) {
            if let Some(n) = list.notes.iter().find(|n| n.number == number) {
                keyed.push((number, n.text.clone(), at));
            }
        }
    }
    let areas: Vec<[f64; 4]> = lists.iter().map(|l| l.area).collect();
    let notes = super::ductcaps::end_notes(&texts, &segs, &keyed, &areas);
    super::ductcaps::read_notes(&notes, &mep.runs, &mep.systems, level, sheet, upf)
}

/// Read every mechanical plan's ducts and plumbing plan's pipes among `sheets` of `d` (`upf`
/// drawing units per foot); `only`: one trade.
pub(crate) fn read_sheets(d: &Drawing, sheets: &[SheetRef], upf: f64, only: Option<MepKind>) -> SetRead {
    read_sheets_with(d, sheets, upf, only, &super::linelegend::LineLegend::default(), &[], None)
}

/// [`read_sheets`], the pipe plans read with the line-type codes the set's legend gives (Q6872:
/// `—— D —— CONDENSATE LINE (D)`) and the piping legend line types of the set's sheets the
/// drawing doesn't hold (`set_legend`: a legend sheet's, Q6891; the plumbing plans' own legends
/// are read too, and each speaks for the others), for the building `spec` describes (its levels'
/// heights: a duct's riser goes up to its roof).
pub(crate) fn read_sheets_with(
    d: &Drawing,
    sheets: &[SheetRef],
    upf: f64,
    only: Option<MepKind>,
    legend: &super::linelegend::LineLegend,
    set_legend: &[super::mep::linetypes::LegendLine],
    spec: Option<&BuildingSpec>,
) -> SetRead {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let mut out = SetRead::default();
    // Each sheet once per trade it is read for (a combined plan: its ducts, then its pipes).
    let mine: Vec<(&SheetRef, MepKind)> =
        sheets.iter().flat_map(|s| s.trades().into_iter().filter(|t| only.is_none_or(|o| o == *t)).map(move |t| (s, t))).take(MAX_SHEETS).collect();
    // The set's piping legend: the legend sheets', then each plan's read for pipe.
    let mut line_types: Vec<super::mep::linetypes::LegendLine> = set_legend.to_vec();
    for (sh, _) in mine.iter().filter(|(_, t)| *t == MepKind::Pipe) {
        for l in super::mep::linetypes::legend_of(&sheet_drawing(d, sh)) {
            if !line_types.contains(&l) {
                line_types.push(l);
            }
        }
    }
    if !line_types.is_empty() {
        let mut rows: Vec<String> = line_types.iter().map(|l| format!("{} {}", l.code, l.pattern.kind.name())).collect();
        rows.dedup();
        out.warnings.push(format!("piping legend line types: {}", rows.join(", ")));
    }
    // A mechanical plan's gas and condensate, by sheet: kept where no plumbing plan of its level
    // reads that service (each is drawn once, on one of them).
    let mut on_mechanical: Vec<(usize, Vec<MepRun>, Vec<cadaddy_walk3d::MepSystem>)> = Vec::new();
    for (sh, trade) in mine {
        let roof_ft = spec.and_then(|sp| roof_over(sp, &level_name(&sh.level)));
        let (mut mep, mut read) = read_sheet_with(d, sh, trade, upf, legend, &line_types, roof_ft);
        if trade == MepKind::Duct {
            let pipes: Vec<String> = mep.systems.iter().filter(|s| s.kind == MepKind::Pipe).map(|s| s.name.clone()).collect();
            let (piped, rest): (Vec<MepRun>, Vec<MepRun>) = std::mem::take(&mut mep.runs)
                .into_iter()
                .partition(|r| super::mep::linetypes::mechanical_plan_pipe(&r.system) && pipes.contains(&r.system));
            mep.runs = rest;
            let systems: Vec<cadaddy_walk3d::MepSystem> = mep.systems.iter().filter(|s| piped.iter().any(|r| r.system == s.name)).cloned().collect();
            mep.systems.retain(|s| !(s.kind == MepKind::Pipe && super::mep::linetypes::mechanical_plan_pipe(&s.name)));
            if !piped.is_empty() {
                on_mechanical.push((out.sheets.len() + extra_levels_for(sh).len(), piped, systems));
            }
        } else {
            // Its lines typed by the legend's line types.
            let typed: Vec<&MepRun> = mep.runs.iter().filter(|r| r.basis.starts_with(super::mep::LEGEND_BASIS)).collect();
            if !typed.is_empty() {
                let mut by: BTreeMap<&str, f64> = BTreeMap::new();
                for r in &typed {
                    *by.entry(r.system.as_str()).or_default() += path_ft(&r.points, upf);
                }
                let ft: f64 = by.values().sum();
                let each: Vec<String> = by.iter().map(|(s, f)| format!("{s}: {}", r1(*f))).collect();
                read.warnings.push(format!(
                    "{}: pipe typed by the legend's line types: {} runs, {} ft {{{}}}",
                    sh.number,
                    typed.len(),
                    r1(ft),
                    each.join(", ")
                ));
            }
        }
        out.warnings.extend(read.warnings.iter().cloned());
        // Typical-floor replication: if the sheet covers several levels, clone the MEP
        // for each additional level (the first is the primary, already read).
        let extra_levels = extra_levels_for(sh);
        for extra in &extra_levels {
            let extra_name = level_name(extra);
            let cloned = clone_mep_for_level(&mep, &extra_name);
            out.sheets.push(SheetRead {
                sheet: sh.number.clone(),
                level: extra_name,
                trade: read.trade,
                runs: cloned.runs.len(),
                length_ft: read.length_ft,
                terminals: cloned.terminals.len(),
                equipment: cloned.equipment.len(),
                warnings: Vec::new(),
                by_system: read.by_system.clone(),
                followed_runs: read.followed_runs,
                followed_ft: read.followed_ft,
                // (Its marks are counted once, with the level it was read for, as its tags.)
                marks: super::mep::Marks::default(),
                unbuilt_air_tags: Vec::new(),
                pen_check: read.pen_check.clone(),
            });
            let room = MAX_SET_RUNS.saturating_sub(out.mep.runs.len());
            if room == 0 {
                break;
            }
            add(&mut out.mep, cloned, room);
        }
        out.sheets.push(read);
        let room = MAX_SET_RUNS.saturating_sub(out.mep.runs.len());
        if room == 0 {
            out.warnings.push(format!("more than {MAX_SET_RUNS} runs: the rest of the sheets were not read"));
            break;
        }
        add(&mut out.mep, mep, room);
    }
    // The mechanical plans' gas and condensate the plumbing plans don't draw.
    for (si, piped, systems) in on_mechanical {
        let drawn = |r: &MepRun| out.mep.runs.iter().any(|o| o.level == r.level && o.system == r.system);
        let (kept, dropped): (Vec<MepRun>, Vec<MepRun>) = piped.into_iter().partition(|r| !drawn(r));
        if let Some(read) = out.sheets.get_mut(si) {
            for r in &dropped {
                let ft = path_ft(&r.points, upf);
                read.length_ft = (read.length_ft - ft).max(0.0);
                read.runs = read.runs.saturating_sub(1);
                if let Some(z) = read.by_system.get_mut(&r.system).and_then(|m| m.get_mut(&size_label(r.size_in[0]))) {
                    *z = (*z - ft).max(0.0);
                }
            }
            read.by_system.retain(|_, m| {
                m.retain(|_, ft| *ft > 0.0);
                !m.is_empty()
            });
            if !kept.is_empty() {
                let mut by: BTreeMap<&str, f64> = BTreeMap::new();
                for r in &kept {
                    *by.entry(r.system.as_str()).or_default() += path_ft(&r.points, upf);
                }
                let each: Vec<String> = by.iter().map(|(s, f)| format!("{s} {} ft", r1(*f))).collect();
                let w = format!("{}: {} read on the mechanical plan (no plumbing plan of {} draws it)", read.sheet, each.join(", "), read.level);
                read.warnings.push(w.clone());
                out.warnings.push(w);
            }
        }
        let room = MAX_SET_RUNS.saturating_sub(out.mep.runs.len());
        if room > 0 && !kept.is_empty() {
            add(&mut out.mep, Mep { runs: kept, systems, ..Mep::default() }, room);
        }
    }
    out
}

/// The roof's height over `level`'s floor (feet) where the storey is right under the roof: the
/// next level up is the roof, or none is above it (up its own height); none for a storey under
/// another storey, or a level the spec does not have.
fn roof_over(sp: &BuildingSpec, level: &str) -> Option<f64> {
    let me = sp.level(level)?;
    let above = sp
        .levels
        .iter()
        .take(1_000)
        .filter(|l| l.elevation_ft.is_finite() && l.elevation_ft > me.elevation_ft + 0.5)
        .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    match above {
        Some(l) if super::schedequip::is_roof(&l.name) => Some(l.elevation_ft - me.elevation_ft),
        Some(_) => None,
        None => (me.height_ft.is_finite() && me.height_ft > 0.0).then_some(me.height_ft),
    }
}

/// The air devices each mechanical plan of `sheets` draws tagged with a mark of the set's air
/// device schedule (`marks`, as the schedule prints them), in each sheet's own place (Q6698): a
/// mark is an air device's by the schedule that lists it, whatever its letters (`S1`, `R1`), so
/// a symbol the plan tags with it is that device. The plans [`read_sheet`] reads ducts on, by
/// the same rules (a notes, details or schedules sheet draws none); each on its sheet's level
/// (and the other levels a typical plan stands for), `bottom_ft` its bottom. Every device is
/// typed by the plan's tag (its mark, neck size, airflow); [`air_device_duty`] gives its kind
/// from its schedule row.
pub(crate) fn marked_air_devices(d: &Drawing, sheets: &[SheetRef], upf: f64, marks: &[String], bottom_ft: f64) -> Vec<cadaddy_walk3d::MepTerminal> {
    let upf = if upf.is_finite() && upf > 0.0 { upf } else { 12.0 };
    let mut out = Vec::new();
    if marks.is_empty() {
        return out;
    }
    for sh in sheets.iter().filter(|s| s.reads(MepKind::Duct)).take(MAX_SHEETS) {
        let sub = sheet_drawing(d, sh);
        if sub.model.is_empty() || (super::import_check::detect_do_not_scale(&sub).is_some() && !titled_plan(&sub)) || reference_sheet(&sub).is_some()
        {
            continue;
        }
        let sheet_upf = paper_units_per_foot(&sub, sh).unwrap_or(upf);
        let found = cadaddy_mepfix::duct_reader::air_devices_marked(&sub, Some(sheet_upf), marks);
        let mut levels = vec![sh.level.clone()];
        levels.extend(extra_levels_for(sh));
        for code in &levels {
            let level = level_name(code);
            for t in &found {
                if out.len() >= MAX_SET_RUNS {
                    return out;
                }
                let (kind, system) = super::readers::terminal_kind_of(&t.kind, &t.mark);
                out.push(cadaddy_walk3d::MepTerminal {
                    system: system.to_string(),
                    level: level.clone(),
                    at: [t.at.x, t.at.y],
                    size_in: t.size_in.filter(|s| s[0].is_finite() && s[0] > 0.0 && s[1].is_finite()).unwrap_or([12.0, 12.0]),
                    bottom_ft,
                    terminal_kind: kind,
                    objects: Vec::new(),
                    source_sheet: sh.number.clone(),
                    made: Default::default(),
                    basis: String::new(),
                    corrections: Vec::new(),
                    tag: t.mark.clone(),
                    cfm: t.cfm.filter(|c| c.is_finite() && *c > 0.0),
                    concealed: t.concealed,
                });
            }
        }
    }
    out
}

/// What air an air device of the schedule row `row` moves, by the words its row prints (its
/// type or description: `SUPPLY DIFFUSER`, `RETURN GRILLE`; rules data
/// `equipment.air_device_duty_words`): its terminal kind and air system. None when the row names
/// no duty.
pub(crate) fn air_device_duty(row: &cadaddy_walk3d::AirDeviceType) -> Option<(&'static str, &'static str)> {
    let text: String = row.properties.iter().take(64).map(|(k, v)| format!(" {k} {v} ")).collect::<String>().to_ascii_uppercase();
    let sys = cadaddy_mepfix::wordrules::pairs("equipment.air_device_duty_words").iter().find(|(w, _)| text.contains(w)).map(|(_, s)| *s)?;
    let kind = match sys {
        "SA" => "supply_diffuser",
        "RA" => "return_grille",
        "EA" => "exhaust_grille",
        _ => return None,
    };
    Some((kind, sys))
}

/// Additional level codes (beyond the primary) for a multi-level sheet.
pub(crate) fn extra_levels_for(sh: &SheetRef) -> Vec<String> {
    if sh.levels.len() <= 1 {
        return Vec::new();
    }
    // Skip the first level (the primary, already used by read_sheet).
    sh.levels[1..].to_vec()
}

/// Clone a MEP read, changing every run/terminal/equipment level to `target`.
fn clone_mep_for_level(src: &Mep, target: &str) -> Mep {
    let mut out = src.clone();
    for r in &mut out.runs {
        r.level = target.to_string();
    }
    for t in &mut out.terminals {
        t.level = target.to_string();
    }
    for e in &mut out.equipment {
        e.level = target.to_string();
    }
    for v in &mut out.inverts {
        v.level = target.to_string();
    }
    out
}

/// Add `from`'s parts to `to` (at most `room` runs; systems once by name).
fn add(to: &mut Mep, from: Mep, room: usize) {
    for sy in from.systems {
        if !to.systems.iter().any(|s| s.name == sy.name) {
            to.systems.push(sy);
        }
    }
    to.runs.extend(from.runs.into_iter().take(room));
    to.terminals.extend(from.terminals);
    to.equipment.extend(from.equipment);
    to.inverts.extend(from.inverts.into_iter().take(MAX_SET_INVERTS.saturating_sub(to.inverts.len())));
}

/// Put a print set's MEP parts into the spec: what `sheets` read before goes (a re-read
/// replaces it, so it never counts twice), every run gets an id, and every level a run is on
/// exists (above the spec's top level when the plans gave it none).
pub(crate) fn merge_mep(sp: &mut BuildingSpec, mep: Mep, sheets: &[String]) {
    if !sheets.is_empty() {
        let from = |s: &str| sheets.iter().any(|x| x.eq_ignore_ascii_case(s));
        sp.mep.runs.retain(|r| !from(&r.source_sheet));
        sp.mep.equipment.retain(|e| !e.sources.get("sheet").is_some_and(|s| from(s)));
        let levels: Vec<&str> = mep.terminals.iter().map(|t| t.level.as_str()).collect();
        sp.mep.terminals.retain(|t| !levels.iter().any(|l| l.eq_ignore_ascii_case(&t.level)));
        sp.mep.inverts.retain(|v| !from(&v.source_sheet));
    }
    let mut next_id = sp.mep.runs.len();
    for sy in mep.systems {
        if !sp.mep.systems.iter().any(|s| s.name == sy.name) {
            sp.mep.systems.push(sy);
        }
    }
    for mut r in mep.runs.into_iter().take(MAX_SET_RUNS) {
        next_id += 1;
        if r.id.is_empty() {
            r.id = format!("R{next_id}");
        }
        sp.mep.runs.push(r);
    }
    sp.mep.terminals.extend(mep.terminals);
    sp.mep.equipment.extend(mep.equipment);
    for v in mep.inverts {
        if sp.mep.inverts.len() >= MAX_SET_INVERTS {
            break;
        }
        if !sp.mep.inverts.contains(&v) {
            sp.mep.inverts.push(v);
        }
    }
    // Nothing is built on the site datum (a site plan's utilities are no building's MEP).
    sp.mep.runs.retain(|r| r.level.trim().is_empty() || building_level(&r.level));
    sp.mep.terminals.retain(|t| t.level.trim().is_empty() || building_level(&t.level));
    sp.mep.equipment.retain(|e| e.level.trim().is_empty() || building_level(&e.level));
    sp.mep.inverts.retain(|v| v.level.trim().is_empty() || building_level(&v.level));
    ensure_levels(sp);
}

/// A region no sheet reaches (a unit square far off; the job's sheets sit at x, y >= 0): a
/// level only the MEP plans give takes no plan objects, so the architecture stays on the levels
/// its plans built.
const NO_PLAN_REGION: [f64; 4] = [-1.0e9, -1.0e9, -1.0e9 + 1.0, -1.0e9 + 1.0];

/// Every level an MEP run, terminal or piece of equipment is on exists in the spec: a missing
/// one is stacked above the top level, one storey high, with [`NO_PLAN_REGION`].
fn ensure_levels(sp: &mut BuildingSpec) {
    let mut wanted: Vec<String> = Vec::new();
    let names = sp
        .mep
        .runs
        .iter()
        .map(|r: &MepRun| r.level.as_str())
        .chain(sp.mep.terminals.iter().map(|t| t.level.as_str()))
        .chain(sp.mep.equipment.iter().map(|e| e.level.as_str()));
    for n in names {
        // The site is a datum, never a storey stacked on the building.
        if building_level(n) && sp.level(n).is_none() && !wanted.iter().any(|w| w.eq_ignore_ascii_case(n)) {
            wanted.push(n.to_string());
        }
    }
    // Numbered levels in order, the roof last.
    wanted.sort_by_key(|n| (n == "Roof", n.trim_start_matches("Level ").parse::<u32>().unwrap_or(u32::MAX), n.clone()));
    for name in wanted.into_iter().take(200) {
        let (top, height, ceiling) = sp
            .levels
            .iter()
            .map(|l| (l.elevation_ft + l.height_ft, l.height_ft, l.ceiling_ft))
            .filter(|(t, _, _)| t.is_finite())
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((0.0, 10.0, 8.0));
        sp.levels.push(Level {
            name,
            elevation_ft: top,
            height_ft: height,
            ceiling_ft: ceiling,
            region: Some(NO_PLAN_REGION),
            base: None,
            attr: None,
            sheet: None,
        });
    }
}

/// A plan view titled as another level beside a sheet's floor plan is that level's view when its
/// region is at least this share of the floor plan's (Q6892): a roof hatch's plan is a detail.
const OWN_LEVEL_VIEW_SHARE: f64 = 0.25;

/// Most plan sheets looked at for several level views in one drawing (a guard on hostile sets).
const MAX_VIEW_SHEETS: usize = 400;

/// One plan view of a sheet that prints several plans of different levels.
#[derive(Clone, Debug, Default)]
pub(crate) struct SheetViewRead {
    pub title: String,
    /// The view's level code (`3`), and every level it shows when it is a typical plan of
    /// several (else empty).
    pub level: String,
    pub levels: Vec<String>,
    /// Its part of the sheet `[x0, y0, x1, y1]`, inside the sheet's drawing area.
    pub rect: [f64; 4],
}

/// For each sheet of `d` (`Some((rect, drawing area, levels))`; None: not looked at), its plan
/// views when it prints plans of different levels (`3RD FLOOR PLAN` beside `4TH FLOOR PLAN`),
/// lowest level first; empty for a sheet of one view. A sheet of one storey printing its floor plan beside
/// other plans gives that one view, with no level of its own
/// ([`cadaddy_mepfix::sheet_reader::floor_plan_view`]). Read on the imported sheet
/// ([`cadaddy_mepfix::sheet_reader::level_views`]), the drawing gone over once. `levels`: the
/// levels the set says a sheet shows that is no typical plan (else empty); when its views carry
/// no title the readers find, its blocks of linework in the drawing area split it, one per level
/// ([`cadaddy_mepfix::sheet_reader::level_blocks`]).
pub(crate) fn sheet_views(d: &Drawing, sheets: &[Option<([f64; 4], [f64; 4], Vec<String>)>]) -> Vec<Vec<SheetViewRead>> {
    let mut out: Vec<Vec<SheetViewRead>> = vec![Vec::new(); sheets.len()];
    let looked: Vec<(usize, [f64; 4], [f64; 4], &[String])> = sheets
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.as_ref().map(|(r, a, l)| (i, *r, *a, l.as_slice())))
        .filter(|(_, r, a, _)| r.iter().chain(a.iter()).all(|v| v.is_finite()))
        .take(MAX_VIEW_SHEETS)
        .collect();
    if looked.is_empty() {
        return out;
    }
    let inside = |r: &[f64; 4], x: f64, y: f64| x >= r[0].min(r[2]) && x <= r[0].max(r[2]) && y >= r[1].min(r[3]) && y <= r[1].max(r[3]);
    // Each object to the sheet its middle is on.
    let mut per: Vec<Vec<cadaddy_doc::Entity>> = vec![Vec::new(); looked.len()];
    for e in d.model.iter() {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let c = b.center();
        if let Some(k) = looked.iter().position(|(_, r, _, _)| inside(r, c.x, c.y))
            && let Some(v) = per.get_mut(k)
        {
            v.push((**e).clone());
        }
    }
    let mut shell = d.clone();
    shell.model = EntityStore::new();
    let rank = |l: &str| (cadaddy_walk3d::levels::code_rank(l).unwrap_or(i32::MAX - 1), l.to_string());
    for ((i, _, area, levels), ents) in looked.iter().zip(per) {
        if ents.is_empty() {
            continue;
        }
        let a = [area[0].min(area[2]), area[1].min(area[3]), area[0].max(area[2]), area[1].max(area[3])];
        let mut sub = shell.clone();
        sub.model.push_many(ents);
        let mut found = cadaddy_mepfix::sheet_reader::level_views(&sub);
        if found.is_empty()
            && let Some((v, cell)) = cadaddy_mepfix::sheet_reader::floor_plan_view_in(&sub, Some(a))
        {
            // One storey's floor plan beside its other plans: the sheet keeps its level, and is
            // read in that view (no level of the view's own: the caller keeps the sheet's).
            let rect = [cell[0].max(a[0]), cell[1].max(a[1]), cell[2].min(a[2]), cell[3].min(a[3])];
            if rect.iter().all(|x| x.is_finite())
                && rect[2] > rect[0]
                && rect[3] > rect[1]
                && let Some(slot) = out.get_mut(*i)
            {
                let mut read = vec![SheetViewRead { title: v.title.clone(), level: String::new(), levels: Vec::new(), rect }];
                // Its plans titled as a level of their own (a roof plan beside the floor's, Q6892):
                // each on its level, never the sheet's floor.
                // A plan of a few square feet (a roof hatch's, a detail titled as a plan) is no
                // level's view: at least a share of the floor plan's.
                let area = |r: &[f64; 4]| (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0);
                for (o, cell) in cadaddy_mepfix::sheet_reader::own_level_views_in(&sub, Some(a)) {
                    let r = [cell[0].max(a[0]), cell[1].max(a[1]), cell[2].min(a[2]), cell[3].min(a[3])];
                    let Some(level) = o.levels.first().cloned() else { continue };
                    if o.title != v.title
                        && r.iter().all(|x| x.is_finite())
                        && r[2] > r[0]
                        && r[3] > r[1]
                        && area(&r) >= OWN_LEVEL_VIEW_SHARE * area(&rect)
                    {
                        read.push(SheetViewRead { title: o.title, level, levels: if o.levels.len() > 1 { o.levels } else { Vec::new() }, rect: r });
                    }
                }
                *slot = read;
            }
            continue;
        }
        if found.is_empty() && levels.len() > 1 {
            // Untitled views: the blocks of linework in the drawing area (not the title block's).
            let mut area_only = shell.clone();
            area_only.model.push_many(
                sub.model
                    .iter()
                    .filter(|e| {
                        let c = cadaddy_doc::entity_bounds(&sub, e, 0).center();
                        inside(&a, c.x, c.y)
                    })
                    .map(|e| (**e).clone())
                    .collect::<Vec<_>>(),
            );
            found = cadaddy_mepfix::sheet_reader::level_blocks(&area_only, levels);
        }
        let mut views: Vec<SheetViewRead> = found
            .into_iter()
            .filter_map(|(v, cell)| {
                let level = v.levels.first()?.clone();
                // Cells are open at the sheet's edges: a view ends at the sheet's drawing area.
                let rect = [cell[0].max(a[0]), cell[1].max(a[1]), cell[2].min(a[2]), cell[3].min(a[3])];
                (rect.iter().all(|x| x.is_finite()) && rect[2] > rect[0] && rect[3] > rect[1]).then(|| SheetViewRead {
                    title: v.title,
                    level,
                    levels: if v.levels.len() > 1 { v.levels } else { Vec::new() },
                    rect,
                })
            })
            .collect();
        views.sort_by_key(|v| rank(&v.level));
        // One view left (the others fell off the sheet): the sheet is read whole.
        if views.len() > 1
            && let Some(slot) = out.get_mut(*i)
        {
            *slot = views;
        }
    }
    out
}

/// The sheets of a print-set project, imported side by side into a scratch session: the plan
/// sheets of `trade` (both when none). Their regions and handle spans, and the session.
pub(crate) fn load_project_sheets(
    project: &cadaddy_mepfix::printset::PrintSetProject,
    only: Option<MepKind>,
) -> crate::Result<(Session, Vec<SheetRef>)> {
    load_project_plans(project, &|r| r.trades().iter().any(|t| only.is_none_or(|o| o == *t)))
}

/// The sheets of a print-set project `keep` takes, imported side by side into a scratch
/// session: their regions and handle spans, and the session.
pub(crate) fn load_project_plans(
    project: &cadaddy_mepfix::printset::PrintSetProject,
    keep: &dyn Fn(&SheetRef) -> bool,
) -> crate::Result<(Session, Vec<SheetRef>)> {
    let mut wanted: Vec<SheetRef> = Vec::new();
    let mut pages: Vec<super::exchange::PdfPage> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // Sheets titled as typical plans: one plan for every level they show, never split.
    let typicals: std::collections::HashSet<&String> =
        project.sheets.iter().filter(|s| cadaddy_mepfix::sheet_reader::says_typical(&s.title)).map(|s| &s.number).collect();
    for sh in project.sheets.iter().filter(|s| s.superseded_by.is_empty()) {
        let r = SheetRef {
            number: sh.number.clone(),
            level: sh.level.clone(),
            discipline: sh.discipline.clone(),
            kind: sh.sheet_type.clone(),
            rect: [0.0; 4],
            span: None,
            scale_text: sh.scale_text.clone(),
            levels: sh.levels.clone(),
            view: None,
            title: sh.title.clone(),
        };
        if !keep(&r) || sh.file.is_empty() || !seen.insert((sh.file.clone(), sh.page)) || pages.len() >= MAX_SHEETS {
            continue;
        }
        let path = if std::path::Path::new(&sh.file).is_absolute() { sh.file.clone() } else { format!("{}/{}", project.source_dir, sh.file) };
        let plan = matches!(sh.sheet_type.as_str(), "plan" | "enlarged_plan" | "rcp");
        pages.push(super::exchange::PdfPage { path, params: json!({"page": sh.page.max(1), "images": false, "fills": "merge"}), at: None, plan });
        wanted.push(r);
    }
    let mut t = Session::new();
    if pages.is_empty() {
        return Ok((t, Vec::new()));
    }
    let mut spans: Vec<Option<(u64, u64)>> = vec![None; pages.len()];
    let mut last = t.doc().map_or(0, |d| d.handseed);
    let mut on_page = |s: &mut Session, i: usize, r: &super::exchange::PageImport| {
        let seed = s.doc().map_or(0, |d| d.handseed);
        if matches!(r, super::exchange::PageImport::Done(_))
            && seed > last
            && let Some(slot) = spans.get_mut(i)
        {
            *slot = Some((last, seed));
        }
        last = seed;
    };
    let results = super::exchange::import_pdf_pages(&mut t, &pages, true, true, &mut on_page)?;
    let mut out = Vec::new();
    for (i, (r, mut sh)) in results.iter().zip(wanted).enumerate() {
        let super::exchange::PageImport::Done(rep) = r else { continue };
        let rect =
            rep.get("rect").and_then(Value::as_array).and_then(|v| <[f64; 4]>::try_from(v.iter().filter_map(Value::as_f64).collect::<Vec<_>>()).ok());
        let Some(rect) = rect else { continue };
        sh.rect = rect;
        sh.span = spans.get(i).copied().flatten();
        out.push(sh);
    }
    // A sheet printing two levels' plans: one sheet per view, each read on its own level.
    let sheets: Vec<Option<([f64; 4], [f64; 4], Vec<String>)>> =
        out.iter().map(|r| r.is_plan().then(|| (r.rect, r.rect, if typicals.contains(&r.number) { Vec::new() } else { r.levels.clone() }))).collect();
    let views = sheet_views(t.doc()?, &sheets);
    let split = split_sheet_refs(out, views);
    Ok((t, split))
}

/// Each sheet with the views [`sheet_views`] found on it: a sheet printing several levels'
/// plans becomes one sheet per view, named as classify names one (`<number>/<level>`), each on
/// its level; a storey's one plan beside its other views (no level of the view's own) keeps the
/// sheet's number and level and is read in that view only.
fn split_sheet_refs(sheets: Vec<SheetRef>, views: Vec<Vec<SheetViewRead>>) -> Vec<SheetRef> {
    let mut split = Vec::with_capacity(sheets.len());
    for (r, vs) in sheets.into_iter().zip(views) {
        if vs.is_empty() {
            split.push(r);
            continue;
        }
        if let [v] = vs.as_slice()
            && v.level.is_empty()
        {
            split.push(SheetRef { view: Some(v.rect), ..r });
            continue;
        }
        let base = r.number.split('/').next().unwrap_or(&r.number).to_string();
        for v in vs {
            // The storey's own plan beside another level's (a roof plan, Q6892) keeps the sheet's
            // number and level.
            if v.level.is_empty() {
                split.push(SheetRef { view: Some(v.rect), ..r.clone() });
                continue;
            }
            split.push(SheetRef { number: format!("{base}/{}", v.level), level: v.level, levels: v.levels, view: Some(v.rect), ..r.clone() });
        }
    }
    split
}

#[cfg(test)]
mod tests {
    #[test]
    fn pipe_sizes_are_labelled_as_plans_print_them() {
        assert_eq!(super::size_label(4.0), "4\"");
        assert_eq!(super::size_label(1.5), "1-1/2\"");
        assert_eq!(super::size_label(0.75), "3/4\"");
        assert_eq!(super::size_label(2.5), "2-1/2\"");
        assert_eq!(super::size_label(0.3), "0.3\"");
    }

    use super::*;
    use cadaddy_walk3d::MepSystem;

    fn sheet(number: &str, discipline: &str, level: &str, x: f64) -> SheetRef {
        SheetRef {
            number: number.into(),
            level: level.into(),
            discipline: discipline.into(),
            kind: "plan".into(),
            rect: [x, 0.0, x + 100.0, 80.0],
            span: None,
            scale_text: None,
            levels: Vec::new(),
            view: None,
            title: String::new(),
        }
    }

    fn run(sheet: &str, level: &str, points: Vec<[f64; 2]>) -> MepRun {
        MepRun {
            system: "CW".into(),
            level: level.into(),
            points,
            size_in: [1.0, 0.0],
            bottoms_ft: vec![10.0],
            objects: Vec::new(),
            id: String::new(),
            encased: false,
            size_source: "tag".into(),
            height_source: "default".into(),
            reviewed: false,
            edited_by: String::new(),
            top_ft: None,
            source_sheet: sheet.into(),
            slope_in_per_ft: 0.0,
            made: Default::default(),
            basis: String::new(),
            corrections: Vec::new(),
            storey_points: Default::default(),
        }
    }

    /// Q6896: a sheet whose plan view isn't isolated still reads no run off its riser diagram:
    /// a run lying mostly inside a diagram's region is left out (its feet counted for the log), a
    /// plan run that only reaches into one is kept, and so is a run of one point by where it is.
    #[test]
    fn runs_lying_in_a_riser_diagram_are_left_out_of_a_sheet_read_whole() {
        let diagram = [[0.0, 0.0, 100.0, 100.0]];
        let runs = vec![
            run("P1", "1", vec![[10.0, 10.0], [10.0, 70.0], [70.0, 70.0]]),
            run("P1", "1", vec![[90.0, 50.0], [300.0, 50.0]]),
            run("P1", "1", vec![[50.0, 50.0]]),
            run("P1", "1", vec![[400.0, 400.0]]),
            run("P1", "1", vec![[200.0, 200.0], [260.0, 200.0]]),
        ];
        let (kept, left) = runs_off_diagrams(runs, &diagram, 12.0);
        assert_eq!(kept.len(), 3, "{kept:?}");
        assert!(kept.iter().all(|r| r.points.first().is_some_and(|p| p[0] >= 90.0)), "{kept:?}");
        assert!((left - 120.0 / 12.0).abs() < 1e-9, "{left}");
        let (none, zero) = runs_off_diagrams(vec![run("P1", "1", vec![[10.0, 10.0], [20.0, 10.0]])], &[], 12.0);
        assert_eq!((none.len(), zero), (1, 0.0));
    }

    /// Q6897: a fan schedule printed on the plan sheet (ruled cells, its key column `FAN NO.`) is
    /// a schedule area: its `EF-1` cell is that row, never a unit on the plan.
    #[test]
    fn a_plan_sheets_own_schedule_with_a_number_column_is_a_schedule_area() {
        use cadaddy_geom::Vec3;
        let mut d = Drawing::default();
        let add = |d: &mut Drawing, kind: cadaddy_doc::EntityKind| {
            let _ = d.add(&Space::Model, cadaddy_doc::Common { layer: "0".into(), ..Default::default() }, kind);
        };
        let line = |d: &mut Drawing, a: [f64; 2], b: [f64; 2]| {
            add(d, cadaddy_doc::EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
        };
        let text = |d: &mut Drawing, s: &str, x: f64, y: f64| {
            add(
                d,
                cadaddy_doc::EntityKind::Text(cadaddy_doc::Text {
                    insert: Vec3::new(x, y, 0.0),
                    align_pt: None,
                    height: 4.0,
                    value: s.into(),
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: cadaddy_doc::HAlign::Left,
                    valign: cadaddy_doc::VAlign::Baseline,
                }),
            );
        };
        // Three columns, a header row and two rows, 60 x 12 cells.
        for k in 0..=3 {
            line(&mut d, [1000.0, 500.0 - 12.0 * k as f64], [1180.0, 500.0 - 12.0 * k as f64]);
        }
        for k in 0..=3 {
            line(&mut d, [1000.0 + 60.0 * k as f64, 500.0], [1000.0 + 60.0 * k as f64, 464.0]);
        }
        text(&mut d, "FAN SCHEDULE", 1050.0, 505.0);
        for (col, words) in [["FAN NO.", "EF-1", "EF-2"], ["SERVICE", "TOILET EXHAUST", "JANITOR"], ["CFM", "150", "75"]].iter().enumerate() {
            for (row, w) in words.iter().enumerate() {
                text(&mut d, w, 1002.0 + 60.0 * col as f64, 491.0 - 12.0 * row as f64);
            }
        }
        let got = schedule_tables(&d, "M-1");
        assert_eq!(got.len(), 1, "{got:?}");
        let b = got[0];
        assert!(b[0] <= 1002.0 && b[2] >= 1062.0 && b[1] <= 467.0 && b[3] >= 491.0, "{b:?}");
        for key in ["FAN NO.", "UNIT #", "PUMP NUMBER", "TAG", "MARK"] {
            assert!(schedule_key(key), "{key}");
        }
        for not in ["SERVICE", "CFM", "NO.", "1 NO", "ROOM"] {
            assert!(!schedule_key(not), "{not}");
        }
    }

    /// Q6896: a riser diagram titled over a NOT TO SCALE line is a diagram region of the sheet
    /// (its title names a diagram); a plan view titled over its scale is none.
    #[test]
    fn a_riser_diagram_titled_not_to_scale_is_a_diagram_region() {
        use cadaddy_geom::Vec3;
        let mut d = Drawing::default();
        let add = |d: &mut Drawing, kind: cadaddy_doc::EntityKind| {
            let _ = d.add(&Space::Model, cadaddy_doc::Common { layer: "0".into(), ..Default::default() }, kind);
        };
        let line = |d: &mut Drawing, a: [f64; 2], b: [f64; 2]| {
            add(d, cadaddy_doc::EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
        };
        let grid = |d: &mut Drawing, x0: f64, y0: f64, w: f64, h: f64| {
            let mut x = x0;
            while x <= x0 + w {
                line(d, [x, y0], [x, y0 + h]);
                x += 40.0;
            }
            let mut y = y0;
            while y <= y0 + h {
                line(d, [x0, y], [x0 + w, y]);
                y += 40.0;
            }
        };
        let text = |d: &mut Drawing, s: &str, x: f64, y: f64, h: f64| {
            add(
                d,
                cadaddy_doc::EntityKind::Text(cadaddy_doc::Text {
                    insert: Vec3::new(x, y, 0.0),
                    align_pt: None,
                    height: h,
                    value: s.into(),
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: cadaddy_doc::HAlign::Left,
                    valign: cadaddy_doc::VAlign::Baseline,
                }),
            );
        };
        line(&mut d, [0.0, 0.0], [2016.0, 0.0]);
        line(&mut d, [2016.0, 1440.0], [0.0, 1440.0]);
        grid(&mut d, 300.0, 700.0, 1200.0, 600.0);
        text(&mut d, "SANITARY PLAN", 300.0, 660.0, 7.4);
        text(&mut d, "SCALE: 1/4\" = 1'-0\"", 300.0, 650.0, 4.6);
        grid(&mut d, 300.0, 200.0, 400.0, 280.0);
        text(&mut d, "SANITARY RISER DIAGRAM", 300.0, 160.0, 7.4);
        text(&mut d, "SCALE: NOT TO SCALE", 300.0, 150.0, 4.6);
        for k in 0..6 {
            text(&mut d, "GENERAL NOTE TEXT", 1700.0, 1300.0 - 10.0 * k as f64, 4.6);
        }
        let got = diagram_regions(&d);
        assert_eq!(got.len(), 1, "{got:?}");
        let g = got[0];
        assert!(g[0] <= 300.0 && g[2] >= 700.0 && g[1] <= 200.0 && g[3] >= 480.0 && g[3] < 650.0, "{g:?}");
    }

    /// Q6945: isometrics titled `... ISOMETRIC PLAN` over `SCALE: NONE` (and one over a printed
    /// scale) are diagram regions of the sheet, never a plan laid on its floor; the plan beside
    /// them titled over its scale is none.
    #[test]
    fn an_isometric_plan_over_scale_none_is_a_diagram_region() {
        use cadaddy_geom::Vec3;
        let mut d = Drawing::default();
        let add = |d: &mut Drawing, kind: cadaddy_doc::EntityKind| {
            let _ = d.add(&Space::Model, cadaddy_doc::Common { layer: "0".into(), ..Default::default() }, kind);
        };
        let line = |d: &mut Drawing, a: [f64; 2], b: [f64; 2]| {
            add(d, cadaddy_doc::EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(a[0], a[1], 0.0), b: Vec3::new(b[0], b[1], 0.0) }));
        };
        let grid = |d: &mut Drawing, x0: f64, y0: f64, w: f64, h: f64| {
            let mut x = x0;
            while x <= x0 + w {
                line(d, [x, y0], [x, y0 + h]);
                x += 40.0;
            }
            let mut y = y0;
            while y <= y0 + h {
                line(d, [x0, y], [x0 + w, y]);
                y += 40.0;
            }
        };
        let text = |d: &mut Drawing, s: &str, x: f64, y: f64, h: f64| {
            add(
                d,
                cadaddy_doc::EntityKind::Text(cadaddy_doc::Text {
                    insert: Vec3::new(x, y, 0.0),
                    align_pt: None,
                    height: h,
                    value: s.into(),
                    rotation: 0.0,
                    width_factor: 1.0,
                    oblique: 0.0,
                    style: "Standard".into(),
                    halign: cadaddy_doc::HAlign::Left,
                    valign: cadaddy_doc::VAlign::Baseline,
                }),
            );
        };
        line(&mut d, [0.0, 0.0], [2016.0, 0.0]);
        line(&mut d, [2016.0, 1440.0], [0.0, 1440.0]);
        grid(&mut d, 300.0, 700.0, 1200.0, 600.0);
        text(&mut d, "WASTE AND VENT FLOOR PLAN", 300.0, 660.0, 7.4);
        text(&mut d, "SCALE: 1/4\" = 1'-0\"", 300.0, 650.0, 4.6);
        grid(&mut d, 300.0, 200.0, 400.0, 280.0);
        text(&mut d, "SANITARY ISOMETRIC PLAN", 300.0, 160.0, 7.4);
        text(&mut d, "SCALE: NONE", 300.0, 150.0, 4.6);
        grid(&mut d, 1000.0, 200.0, 400.0, 280.0);
        text(&mut d, "DOMESTIC WATER ISOMETRIC", 1000.0, 160.0, 7.4);
        text(&mut d, "SCALE: 1/4\" = 1'-0\"", 1000.0, 150.0, 4.6);
        // A riser room's enlarged plan at its scale stays a plan's.
        grid(&mut d, 1600.0, 200.0, 280.0, 280.0);
        text(&mut d, "ENLARGED WATER RISER ROOM PLAN", 1600.0, 160.0, 7.4);
        text(&mut d, "SCALE: 1/2\" = 1'-0\"", 1600.0, 150.0, 4.6);
        for k in 0..6 {
            text(&mut d, "GENERAL NOTE TEXT", 1700.0, 1300.0 - 10.0 * k as f64, 4.6);
        }
        let got = diagram_regions(&d);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.iter().all(|g| g[2] < 1600.0), "{got:?}");
        assert!(got.iter().any(|g| g[0] <= 300.0 && g[2] >= 700.0 && g[2] < 1000.0 && g[1] <= 200.0 && g[3] >= 480.0 && g[3] < 650.0), "{got:?}");
        assert!(got.iter().any(|g| g[0] <= 1000.0 && g[0] > 700.0 && g[2] >= 1400.0 && g[3] < 650.0), "{got:?}");
        // The plan's pipe is kept; a run drawn on an isometric is left out.
        let (kept, left) = runs_off_diagrams(
            vec![run("P1", "1", vec![[400.0, 800.0], [800.0, 800.0]]), run("P1", "1", vec![[350.0, 300.0], [650.0, 300.0]])],
            &got,
            12.0,
        );
        assert_eq!(kept.len(), 1);
        assert!((left - 25.0).abs() < 1e-9, "{left}");
    }

    fn pipe_system() -> MepSystem {
        MepSystem {
            name: "CW".into(),
            layer: "P-CW".into(),
            kind: MepKind::Pipe,
            size_in: [1.0, 0.0],
            bottom_ft: 10.0,
            show: true,
            duct_type: None,
            color_index: 5,
        }
    }

    #[test]
    fn a_storeys_plan_beside_its_details_keeps_its_sheet_and_level() {
        let view = |title: &str, level: &str, rect: [f64; 4]| SheetViewRead { title: title.into(), level: level.into(), levels: Vec::new(), rect };
        let refs = split_sheet_refs(
            vec![sheet("P-201", "P", "1", 0.0), sheet("P-202", "P", "", 200.0)],
            vec![
                vec![view("SANITARY FLOOR PLAN", "", [5.0, 5.0, 60.0, 50.0])],
                vec![view("1ST FLOOR PLAN", "1", [200.0, 0.0, 300.0, 40.0]), view("2ND FLOOR PLAN", "2", [200.0, 40.0, 300.0, 80.0])],
            ],
        );
        let got: Vec<(&str, &str, Option<[f64; 4]>)> = refs.iter().map(|r| (r.number.as_str(), r.level.as_str(), r.view)).collect();
        assert_eq!(
            got,
            [
                ("P-201", "1", Some([5.0, 5.0, 60.0, 50.0])),
                ("P-202/1", "1", Some([200.0, 0.0, 300.0, 40.0])),
                ("P-202/2", "2", Some([200.0, 40.0, 300.0, 80.0]))
            ],
            "the storey's plan keeps its sheet's number and level (never `P-201/` on no level)"
        );
    }

    #[test]
    fn only_mechanical_and_plumbing_plans_are_read() {
        assert_eq!(sheet("M-101", "M", "1", 0.0).trades(), vec![MepKind::Duct]);
        assert_eq!(sheet("P-101", "P", "1", 0.0).trades(), vec![MepKind::Pipe]);
        for (n, d) in [("E-101", "E"), ("A-101", "A"), ("FP-101", "FP"), ("S-101", "S")] {
            assert!(sheet(n, d, "1", 0.0).trades().is_empty(), "{n}");
        }
        let mut notes = sheet("M-001", "M", "", 0.0);
        notes.kind = "schedule".into();
        assert!(notes.trades().is_empty(), "a schedule sheet is not a plan");
    }

    #[test]
    fn a_combined_mechanical_and_plumbing_plan_is_read_for_both_trades() {
        // Q6947: the discipline classify gives a combined sheet is mechanical (its `ME`
        // letters are a sub-discipline's); its number's letters or its title name both trades.
        let titled = |number: &str, discipline: &str, title: &str| SheetRef { title: title.into(), ..sheet(number, discipline, "R", 0.0) };
        let both = vec![MepKind::Duct, MepKind::Pipe];
        assert_eq!(titled("ME-7", "M", "ROOF PLAN").trades(), both, "letters naming both trades");
        assert_eq!(titled("MP2", "M", "").trades(), both);
        assert_eq!(titled("M-7", "M", "M.E.P. ROOF PLAN").trades(), both, "a title naming both trades");
        assert_eq!(titled("P-7", "P", "MECHANICAL & PLUMBING PLAN").trades(), both);
        assert_eq!(titled("M-7", "M", "ROOF MECHANICAL PLAN").trades(), vec![MepKind::Duct], "one trade's plan");
        assert_eq!(titled("M-7", "M", "MEPHISTO WING PLAN").trades(), vec![MepKind::Duct], "a word's start is no designation");
        let site = SheetRef { title: "MEP SITE PLAN".into(), ..sheet("ME-1", "M", "SITE", 0.0) };
        assert!(site.trades().is_empty(), "the site is a datum");

        // The plan: a duct's two sides with its size tag, and a sized gas line with its tag.
        let mut s = Session::new();
        for (a, b) in [([0.0, 0.0], [600.0, 0.0]), ([0.0, 12.0], [600.0, 12.0])] {
            s.execute("line", &json!({"points": [a, b]})).expect("duct side");
        }
        s.execute("text", &json!({"at": [300, 20], "text": "12x12 SA", "height": 4})).expect("duct tag");
        s.execute("line", &json!({"points": [[0, 300], [600, 300]]})).expect("gas line");
        s.execute("text", &json!({"at": [300, 306], "text": "1-1/2\" G", "height": 4})).expect("gas tag");
        let d = s.doc().expect("doc").clone();
        let sh = SheetRef { rect: [-100.0, -10.0, 700.0, 500.0], ..titled("ME-7", "M", "MEP ROOF PLAN") };
        let read = read_sheets(&d, std::slice::from_ref(&sh), 12.0, None);
        let on = |y: f64| read.mep.runs.iter().filter(move |r| r.points.iter().all(|p| (p[1] - y).abs() < 7.0)).collect::<Vec<_>>();
        let gas = on(300.0);
        assert!(!gas.is_empty(), "the gas line is read: {:?}", read.sheets);
        for r in &gas {
            let sy = read.mep.systems.iter().find(|x| x.name == r.system);
            assert_eq!(sy.map(|x| x.kind), Some(MepKind::Pipe), "a sized gas line is pipe, never duct: {r:?}");
            assert_eq!(r.system, "G", "{r:?}");
            assert!((r.size_in[0] - 1.5).abs() < 1e-6, "its printed size: {r:?}");
        }
        assert!(!on(6.0).is_empty(), "the duct is still read: {:?}", read.sheets);
        assert_eq!(read.sheets.iter().map(|r| r.trade).collect::<Vec<_>>(), ["duct", "pipe"]);
        // One trade asked for: the combined plan is read for it alone.
        let pipe_only = read_sheets(&d, std::slice::from_ref(&sh), 12.0, Some(MepKind::Pipe));
        assert_eq!(pipe_only.sheets.iter().map(|r| r.trade).collect::<Vec<_>>(), ["pipe"]);
    }

    #[test]
    fn a_plan_of_no_level_or_on_the_site_reads_nothing() {
        assert!(sheet("P-201", "P", "", 0.0).trades().is_empty(), "level not known yet: a reference sheet");
        assert!(sheet("P-001", "P", "SITE", 0.0).trades().is_empty(), "the site is a datum");
        assert!(!sheet("E-001", "E", "SITE", 0.0).builds());
        assert!(sheet("E-101", "E", "1", 0.0).builds());
    }

    #[test]
    fn nothing_read_on_the_site_becomes_a_storey() {
        let lvl = |name: &str, e: f64| Level {
            name: name.into(),
            elevation_ft: e,
            height_ft: 12.0,
            ceiling_ft: 9.0,
            region: None,
            base: None,
            attr: None,
            sheet: None,
        };
        let mut sp = BuildingSpec { levels: vec![lvl("Level 1", 0.0), lvl("Level 2", 12.0)], ..BuildingSpec::default() };
        let mep = Mep {
            systems: vec![pipe_system()],
            runs: vec![run("P-001", "SITE", vec![[0.0, 0.0], [120.0, 0.0]]), run("P-102", "Level 2", vec![[0.0, 0.0], [240.0, 0.0]])],
            ..Mep::default()
        };
        merge_mep(&mut sp, mep, &["P-001".into(), "P-102".into()]);
        assert_eq!(sp.levels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Level 1", "Level 2"], "no SITE storey");
        assert_eq!(sp.mep.runs.iter().map(|r| r.level.as_str()).collect::<Vec<_>>(), ["Level 2"], "the site's run is no building's");
    }

    #[test]
    fn level_codes_name_the_spec_levels() {
        assert_eq!(level_name("2"), "Level 2");
        assert_eq!(level_name("R"), "Roof");
        assert_eq!(level_name(""), "Level 1");
        assert_eq!(level_name("Mezzanine"), "Mezzanine");
        // The print set's mezzanine code names the level the job drafts (guided `level_name`).
        assert_eq!(level_name("M"), "Mezzanine");
    }

    #[test]
    fn a_sheets_reading_stays_on_its_own_sheet_for_the_build_to_place_by_its_registration() {
        // A plumbing plan the size of its level's architectural plan (A-102): its reading is not moved
        // onto that sheet by the sheets' corners (the build places it by its own sheet's grids,
        // tags or frame, as it does the sheet's devices).
        let plumbing = sheet("P-102", "P", "2", 600.0);
        assert_eq!(placement(&plumbing, 1.0).apply([610.0, 5.0]), [610.0, 5.0]);
        // Scaled up from paper size about the sheet's corner.
        let mut paper = sheet("P-104", "P", "3", 900.0);
        paper.rect = [900.0, 0.0, 901.0, 0.8];
        assert_eq!(placement(&paper, 96.0).apply([900.5, 0.5]), [948.0, 48.0]);
    }

    #[test]
    fn a_reread_replaces_what_the_sheet_read_and_levels_are_added() {
        let mut sp = BuildingSpec {
            levels: vec![Level {
                name: "Level 1".into(),
                elevation_ft: 0.0,
                height_ft: 12.0,
                ceiling_ft: 9.0,
                region: None,
                base: None,
                attr: None,
                sheet: None,
            }],
            mep: Mep::default(),
            ..BuildingSpec::default()
        };
        let read = || Mep {
            systems: vec![pipe_system()],
            runs: vec![run("P-101", "Level 1", vec![[0.0, 0.0], [120.0, 0.0]]), run("P-102", "Level 2", vec![[0.0, 0.0], [240.0, 0.0]])],
            ..Mep::default()
        };
        merge_mep(&mut sp, read(), &["P-101".into(), "P-102".into()]);
        merge_mep(&mut sp, read(), &["P-101".into(), "P-102".into()]);
        assert_eq!(sp.mep.runs.len(), 2, "read twice, counted once");
        assert_eq!(sp.mep.systems.len(), 1);
        assert!(sp.mep.runs.iter().all(|r| !r.id.is_empty()));
        let two = sp.level("Level 2").expect("the plumbing plan's level is added");
        assert_eq!(two.elevation_ft, 12.0, "stacked on the top level");
        assert_eq!(two.region, Some(NO_PLAN_REGION), "it takes no plan objects");
        assert!(sp.check().iter().all(|i| !(i.error && i.path.contains("region"))), "{:?}", sp.check());
    }

    #[test]
    fn a_sheets_objects_are_cut_out_by_their_handles() {
        let mut d = Drawing::default();
        for i in 0..6 {
            let x = f64::from(i) * 10.0;
            let line = cadaddy_doc::Line { a: cadaddy_geom::Vec3::new(x, 0.0, 0.0), b: cadaddy_geom::Vec3::new(x + 5.0, 0.0, 0.0) };
            d.add(&Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::Line(line)).expect("add");
        }
        let hs: Vec<u64> = d.model.iter().map(|e| e.handle.0).collect();
        let (Some(&lo), Some(&mid)) = (hs.first(), hs.get(3)) else { panic!("handles") };
        let mut sh = sheet("M-101", "M", "1", 0.0);
        sh.span = Some((lo, mid));
        assert_eq!(sheet_drawing(&d, &sh).model.len(), 3);
        // No handles: what lies in the rectangle.
        sh.span = None;
        sh.rect = [0.0, -1.0, 26.0, 1.0];
        assert_eq!(sheet_drawing(&d, &sh).model.len(), 3);
    }

    /// A grille drawn as a symbol the import folded (`PDF-SYM-n`), its tag kept as its attribute.
    fn tagged_grille(d: &mut Drawing, at: [f64; 2], mark: &str) {
        use cadaddy_doc::{Entity, EntityKind};
        use cadaddy_geom::{Vec2, Vec3};
        let name = "PDF-SYM-3";
        if !d.blocks.contains_key(name) {
            let mut b = cadaddy_doc::Block::new(name);
            let h = 12.0;
            let vertices = [[-h, -h], [h, -h], [h, h], [-h, h]].iter().map(|p| cadaddy_geom::PolyVertex::new(Vec2::new(p[0], p[1]))).collect();
            let kind = EntityKind::LwPolyline(cadaddy_doc::LwPolyline { vertices, closed: true, const_width: 0.0, elevation: 0.0, plinegen: false });
            b.entities.push(Entity { handle: d.new_handle(), common: cadaddy_doc::Common::default(), kind });
            for k in [-0.5, 0.0, 0.5] {
                let kind = EntityKind::Line(cadaddy_doc::Line { a: Vec3::new(-h, k * h, 0.0), b: Vec3::new(h, k * h, 0.0) });
                b.entities.push(Entity { handle: d.new_handle(), common: cadaddy_doc::Common::default(), kind });
            }
            d.blocks.insert(name.into(), std::sync::Arc::new(b));
        }
        let attrib = cadaddy_doc::Attrib {
            tag: "TAG".into(),
            text: cadaddy_doc::Text {
                insert: Vec3::new(at[0] + 16.0, at[1] + 4.0, 0.0),
                align_pt: None,
                height: 4.0,
                value: mark.into(),
                rotation: 0.0,
                width_factor: 1.0,
                oblique: 0.0,
                style: "Standard".into(),
                halign: cadaddy_doc::HAlign::Left,
                valign: cadaddy_doc::VAlign::Baseline,
            },
            invisible: false,
            constant: false,
            prompt: String::new(),
            props: cadaddy_doc::AttribProps::default(),
            multiline: None,
            modes: cadaddy_doc::AttribModes::default(),
        };
        let ins = cadaddy_doc::Insert {
            block: name.into(),
            insert: Vec3::new(at[0], at[1], 0.0),
            scale: Vec3::new(1.0, 1.0, 1.0),
            rotation: 0.0,
            attribs: vec![attrib],
            cols: 1,
            rows: 1,
            col_spacing: 0.0,
            row_spacing: 0.0,
            clip: None,
        };
        let common = cadaddy_doc::Common { layer: "PDF-GEOMETRY".into(), ..Default::default() };
        d.add(&Space::Model, common, EntityKind::Insert(ins)).expect("insert");
    }

    /// Q6698: a mechanical plan's grilles tagged `S1` and `R1` (no rule's air device letters) are
    /// the air devices of the set's air device schedule that lists those marks: each on the
    /// sheet's level, with its mark; one tagged with no mark of the schedule (`K4`) is none. A
    /// notes sheet draws none.
    #[test]
    fn a_plans_symbols_tagged_with_the_air_device_schedules_marks_are_its_air_devices() {
        let mut d = Drawing::default();
        tagged_grille(&mut d, [100.0, 100.0], "S1");
        tagged_grille(&mut d, [400.0, 100.0], "R1");
        tagged_grille(&mut d, [700.0, 100.0], "K4");
        let sh = SheetRef { rect: [0.0, 0.0, 1000.0, 600.0], ..sheet("M-101", "M", "1", 0.0) };
        let marks = vec!["S1".to_string(), "R-1".to_string()];
        let got = marked_air_devices(&d, std::slice::from_ref(&sh), 12.0, &marks, 8.5);
        let mut tags: Vec<(String, String, [f64; 2])> =
            got.iter().map(|t| (t.tag.clone(), t.source_sheet.clone(), [t.at[0].round(), t.at[1].round()])).collect();
        tags.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(tags, vec![("R1".into(), "M-101".into(), [400.0, 100.0]), ("S1".into(), "M-101".into(), [100.0, 100.0])]);
        assert!(got.iter().all(|t| t.level == level_name("1") && (t.bottom_ft - 8.5).abs() < 1e-9));
        // An electrical plan and a schedule with no marks read none.
        assert!(marked_air_devices(&d, &[SheetRef { discipline: "E".into(), ..sh.clone() }], 12.0, &marks, 8.5).is_empty());
        assert!(marked_air_devices(&d, std::slice::from_ref(&sh), 12.0, &[], 8.5).is_empty());
        // A notes sheet (its general note, no plan title) draws none.
        let note = cadaddy_doc::Text {
            insert: cadaddy_geom::Vec3::new(800.0, 500.0, 0.0),
            align_pt: None,
            height: 4.0,
            value: "DO NOT SCALE DRAWINGS".into(),
            rotation: 0.0,
            width_factor: 1.0,
            oblique: 0.0,
            style: "Standard".into(),
            halign: cadaddy_doc::HAlign::Left,
            valign: cadaddy_doc::VAlign::Baseline,
        };
        d.add(&Space::Model, cadaddy_doc::Common::default(), cadaddy_doc::EntityKind::Text(note)).expect("note");
        assert!(marked_air_devices(&d, std::slice::from_ref(&sh), 12.0, &marks, 8.5).is_empty());
        // The schedule row's words give the device's duty.
        let row = |k: &str, v: &str| cadaddy_walk3d::AirDeviceType {
            tag: "R1".into(),
            properties: [(k.to_string(), v.to_string())].into_iter().collect(),
            source: "M-601".into(),
        };
        assert_eq!(air_device_duty(&row("DESCRIPTION", "RETURN GRILLE")), Some(("return_grille", "RA")));
        assert_eq!(air_device_duty(&row("TYPE", "SUPPLY DIFFUSER")), Some(("supply_diffuser", "SA")));
        assert_eq!(air_device_duty(&row("SERVICE", "EXHAUST")), Some(("exhaust_grille", "EA")));
        assert_eq!(air_device_duty(&row("MODEL", "XYZ-200")), None);
    }

    #[test]
    fn a_notes_sheet_reads_no_ducts() {
        let mut s = Session::new();
        // A duct's two sides with its size tag, on a sheet that says DO NOT SCALE.
        for (a, b) in [([0.0, 0.0], [600.0, 0.0]), ([0.0, 12.0], [600.0, 12.0])] {
            s.execute("line", &json!({"points": [a, b]})).expect("line");
        }
        s.execute("text", &json!({"at": [300, 20], "text": "12x12 SA", "height": 4})).expect("tag");
        let d = s.doc().expect("doc").clone();
        let sh = SheetRef { rect: [-10.0, -10.0, 700.0, 100.0], ..sheet("M-001", "M", "1", 0.0) };
        let (_, plain) = read_sheet(&d, &sh, MepKind::Duct, 12.0);
        s.execute("text", &json!({"at": [300, 80], "text": "DO NOT SCALE DRAWINGS", "height": 4})).expect("note");
        let d = s.doc().expect("doc").clone();
        let (mep, notes) = read_sheet(&d, &sh, MepKind::Duct, 12.0);
        assert!(plain.runs > 0, "the same sheet without the note reads its duct: {plain:?}");
        assert!(mep.runs.is_empty(), "{notes:?}");
        assert!(notes.warnings.iter().any(|w| w.contains("notes sheet")), "{notes:?}");
        // The same note in a plan's notes column: the plan's view title says it is one, so its
        // duct is read (Q6698).
        s.execute("text", &json!({"at": [20, 60], "text": "SECOND FLOOR HVAC PLAN", "height": 4})).expect("title");
        s.execute("text", &json!({"at": [20, 52], "text": "SCALE: 1/4\" = 1'-0\"", "height": 2})).expect("scale");
        let d = s.doc().expect("doc").clone();
        let (mep, titled) = read_sheet(&d, &sh, MepKind::Duct, 12.0);
        assert!(titled_plan(&sheet_drawing(&d, &sh)), "{titled:?}");
        assert!(!mep.runs.is_empty(), "{titled:?}");
        assert!(!titled.warnings.iter().any(|w| w.contains("notes sheet")), "{titled:?}");
    }

    #[test]
    fn a_plumbing_plans_invert_notes_by_its_drains_are_read_and_merged_once() {
        let mut s = Session::new();
        // A sanitary line tagged with the legend's letter, an invert by its end, one far off a
        // drain, and the legend's row naming the abbreviation.
        s.execute("line", &json!({"points": [[0, 0], [600, 0]]})).expect("line");
        s.execute("text", &json!({"at": [300, 6], "text": "6\" S", "height": 4})).expect("tag");
        s.execute("text", &json!({"at": [12, 20], "text": "24\" INVERT", "height": 4})).expect("invert");
        s.execute("text", &json!({"at": [300, 400], "text": "48\" INVERT", "height": 4})).expect("far");
        s.execute("text", &json!({"at": [500, 300], "text": "IE INVERT ELEVATION", "height": 4})).expect("legend");
        // A note whose insertion point (its left end) is past reach but whose text ends by the
        // drain; one that reaches its drain by a leader line only.
        s.execute("text", &json!({"at": [-90, 10], "text": "36\" INVERT", "height": 4})).expect("long");
        s.execute("text", &json!({"at": [400, 100], "text": "30\" INVERT", "height": 4})).expect("leadered");
        s.execute("line", &json!({"points": [[398, 100], [410, 60]]})).expect("leader");
        let d = s.doc().expect("doc").clone();
        let sh = SheetRef { rect: [-100.0, -10.0, 700.0, 500.0], ..sheet("P-101", "P", "1", 0.0) };
        let (mep, read) = read_sheet(&d, &sh, MepKind::Pipe, 12.0);
        assert!(mep.runs.iter().any(|r| r.system == "SAN"), "{read:?}");
        let got: Vec<(f64, &str)> = mep.inverts.iter().map(|v| (v.depth_ft, v.text.as_str())).collect();
        assert_eq!(got, vec![(2.0, "24\" INVERT"), (3.0, "36\" INVERT"), (2.5, "30\" INVERT")], "{:?}", mep.inverts);
        let v = &mep.inverts[0];
        assert_eq!((v.source_sheet.as_str(), v.level.as_str()), ("P-101", mep.runs[0].level.as_str()));
        // The leadered note marks its leader's end.
        assert!((mep.inverts[2].at[0] - 410.0).abs() < 1e-6 && (mep.inverts[2].at[1] - 60.0).abs() < 1e-6, "{:?}", mep.inverts[2].at);
        // A leader drawn in pieces (a short shoulder off the note, then the leader proper, as
        // separate lines; or one polyline with a bend) reaches its drain at its last piece's end.
        let mut t = Session::new();
        t.execute("line", &json!({"points": [[0, 0], [600, 0]]})).expect("line");
        t.execute("text", &json!({"at": [300, 6], "text": "6\" S", "height": 4})).expect("tag");
        t.execute("text", &json!({"at": [200, 100], "text": "18\" INVERT", "height": 6})).expect("shouldered");
        t.execute("line", &json!({"points": [[198, 100], [192, 100]]})).expect("shoulder");
        t.execute("line", &json!({"points": [[192, 100], [160, 50]]})).expect("leader");
        t.execute("text", &json!({"at": [500, 100], "text": "42\" INVERT", "height": 6})).expect("bent");
        t.execute("pline", &json!({"vertices": [[498, 100], [492, 100], [470, 50]]})).expect("bent leader");
        let d2 = t.doc().expect("doc").clone();
        let (pieces, read) = read_sheet(&d2, &sh, MepKind::Pipe, 12.0);
        let got: Vec<(f64, [f64; 2])> = pieces.inverts.iter().map(|v| (v.depth_ft, v.at)).collect();
        assert_eq!(got.len(), 2, "{read:?} {got:?}");
        assert!(got.iter().any(|(d, at)| *d == 1.5 && (at[0] - 160.0).abs() < 1e-6 && (at[1] - 50.0).abs() < 1e-6), "{got:?}");
        assert!(got.iter().any(|(d, at)| *d == 3.5 && (at[0] - 470.0).abs() < 1e-6 && (at[1] - 50.0).abs() < 1e-6), "{got:?}");
        // Into the spec once; a re-read of the sheet replaces its inverts.
        let mut sp = BuildingSpec { units_per_foot: 12.0, ..BuildingSpec::default() };
        merge_mep(&mut sp, mep.clone(), &["P-101".to_string()]);
        merge_mep(&mut sp, mep.clone(), &["P-101".to_string()]);
        assert_eq!(sp.mep.inverts.len(), 3);
        // A duct read takes none.
        let (ducts, _) = read_sheet(&d, &sh, MepKind::Duct, 12.0);
        assert!(ducts.inverts.is_empty());
    }

    /// A drawing of its pipe double (to scale, inches): a round body across a 3" pipe broken
    /// round it at two flanges, and the same pipe unbroken with a circle drawn over it; both
    /// pipes tagged `tag`.
    fn double_line_bodies(tag: &str) -> Drawing {
        let mut s = Session::new();
        for (y, broken) in [(100.0, true), (160.0, false)] {
            let (lo, hi) = (y - 1.75, y + 1.75);
            let spans: Vec<(f64, f64)> = if broken { vec![(0.0, 96.0), (104.0, 200.0)] } else { vec![(0.0, 200.0)] };
            for (a, b) in spans {
                s.execute("line", &json!({"points": [[a, lo], [b, lo]]})).expect("edge");
                s.execute("line", &json!({"points": [[a, hi], [b, hi]]})).expect("edge");
            }
            if broken {
                for x in [96.0, 103.6] {
                    s.execute("pline", &json!({"vertices": [[x, y - 2.6], [x + 0.4, y - 2.6], [x + 0.4, y + 2.6], [x, y + 2.6]], "closed": true}))
                        .expect("flange");
                }
            }
            s.execute("circle", &json!({"center": [100.0, y], "radius": 2.5})).expect("body");
            s.execute("text", &json!({"at": [30.0, y + 2.5], "text": tag, "height": 2})).expect("tag");
            s.execute("text", &json!({"at": [150.0, y + 2.5], "text": tag, "height": 2})).expect("tag");
        }
        s.doc().expect("doc").clone()
    }

    /// Q6982: the same drawn as drainage (a sanitary plan's pipe drawn double): its round bodies
    /// are the drain's fittings, never valves.
    #[test]
    fn a_body_on_a_double_line_drain_is_no_valve() {
        let d = double_line_bodies("4\" SAN");
        let sh = SheetRef { rect: [-20.0, 50.0, 220.0, 220.0], ..sheet("P-501", "P", "1", 0.0) };
        let (mep, read) = read_sheet(&d, &sh, MepKind::Pipe, 12.0);
        assert!(mep.runs.iter().any(|r| r.system == "SAN"), "{read:?} {:#?}", mep.runs);
        let valves = mep.equipment.iter().filter(|e| e.properties.get("READ_BY").is_some_and(|v| v == super::super::pictvalves::READ_BY)).count();
        assert_eq!(valves, 0, "{:#?}", mep.equipment);
    }

    /// Q6982: a view the job titles a drainage plan (`... - SANITARY`) draws no valves, whatever
    /// its pipe's tags.
    #[test]
    fn a_view_titled_sanitary_draws_no_valves() {
        let d = double_line_bodies("3\" HW");
        let sh = SheetRef { rect: [-20.0, 50.0, 220.0, 220.0], title: "PLUMBING 2ND FLOOR - SANITARY".into(), ..sheet("P-501", "P", "1", 0.0) };
        let (mep, _) = read_sheet(&d, &sh, MepKind::Pipe, 12.0);
        let valves = mep.equipment.iter().filter(|e| e.properties.get("READ_BY").is_some_and(|v| v == super::super::pictvalves::READ_BY)).count();
        assert_eq!(valves, 0, "{:#?}", mep.equipment);
    }

    /// Q6982: a detail drawing its pipe double (to scale, inches) with a valve drawn as its round
    /// body across a 3" hot water pipe, the pipe's edges broken round it at two flanges; and the
    /// same pipe unbroken with a circle drawn over it (no valve).
    #[test]
    fn a_valve_drawn_on_a_double_line_pipe_is_built_in_that_pipe_of_its_size() {
        let d = double_line_bodies("3\" HW");
        let sh = SheetRef { rect: [-20.0, 50.0, 220.0, 220.0], ..sheet("P-501", "P", "1", 0.0) };
        let (mep, read) = read_sheet(&d, &sh, MepKind::Pipe, 12.0);
        let valves: Vec<&cadaddy_walk3d::MepEquipment> =
            mep.equipment.iter().filter(|e| e.properties.get("READ_BY").is_some_and(|v| v == super::super::pictvalves::READ_BY)).collect();
        assert!(read.marks.double_line, "{read:?}");
        assert_eq!(valves.len(), 1, "{read:?} {:#?} {:#?}", mep.equipment, mep.runs);
        let v = valves[0];
        assert!(((v.min[0] + v.max[0]) / 2.0 - 100.0).abs() < 1e-6 && ((v.min[1] + v.max[1]) / 2.0 - 100.0).abs() < 1e-6, "{v:#?}");
        assert_eq!(v.properties.get("SYSTEM").map(String::as_str), Some("HW"), "{v:#?} {:#?}", mep.runs);
        assert_eq!(v.properties.get("SIZE_IN").map(String::as_str), Some("3"));
        assert_eq!((v.kind.as_str(), v.properties.get("PROVENANCE").map(String::as_str)), ("valve", Some("inferred")));
        assert_eq!(v.properties.get("NAME").map(String::as_str), Some("valve (kind not shown)"));
    }

    /// Q6982: a floor plan drawing its pipe as single lines draws no valve bodies: a round
    /// fixture body between a chase's two wall lines (broken round it, as alike as a pipe's
    /// edges) is no valve there.
    #[test]
    fn a_single_line_plan_builds_no_pictorial_valve_between_two_wall_lines() {
        let mut s = Session::new();
        s.execute("line", &json!({"points": [[0.0, 300.0], [200.0, 300.0]]})).expect("pipe");
        s.execute("text", &json!({"at": [30.0, 301.0], "text": "1\" CW", "height": 2})).expect("tag");
        s.execute("text", &json!({"at": [150.0, 301.0], "text": "1\" CW", "height": 2})).expect("tag");
        for (a, b) in [(0.0, 96.0), (104.0, 200.0)] {
            s.execute("line", &json!({"points": [[a, 258.25], [b, 258.25]]})).expect("wall");
            s.execute("line", &json!({"points": [[a, 261.75], [b, 261.75]]})).expect("wall");
        }
        s.execute("circle", &json!({"center": [100.0, 260.0], "radius": 2.5})).expect("fixture");
        let d = s.doc().expect("doc").clone();
        let sh = SheetRef { rect: [-20.0, 200.0, 220.0, 340.0], ..sheet("P-101", "P", "1", 0.0) };
        let (mep, read) = read_sheet(&d, &sh, MepKind::Pipe, 12.0);
        assert!(mep.runs.iter().any(|r| r.system == "CW"), "{read:?} {:#?}", mep.runs);
        assert!(!read.marks.double_line, "{read:?}");
        let valves = mep.equipment.iter().filter(|e| e.properties.get("READ_BY").is_some_and(|v| v == super::super::pictvalves::READ_BY)).count();
        assert_eq!(valves, 0, "{:#?}", mep.equipment);
    }

    /// Two manifold stations on a water plan (fix-manifolds-not-from-plan-symbols): each an HW bar
    /// and a CW bar, tagged `MAN-HW` / `MAN-CW`, and a short untagged extension bar on the CW
    /// bar's line; a valve drawn at each, and a tagged branch feeding the HW and the CW bar.
    fn manifold_stations(s: &mut Session, stations: &[f64]) {
        let mut bar = |x: f64, len: f64, outlets: usize| {
            for k in 0..3 {
                let (a, b) = (x + len * f64::from(k) / 3.0, x + len * f64::from(k + 1) / 3.0);
                s.execute("line", &json!({"points": [[a, 200.0], [b, 200.0]]})).expect("side");
                s.execute("line", &json!({"points": [[a, 201.0], [b, 201.0]]})).expect("side");
            }
            s.execute("line", &json!({"points": [[x, 200.0], [x, 201.0]]})).expect("end");
            s.execute("line", &json!({"points": [[x + len, 200.0], [x + len, 201.0]]})).expect("end");
            for i in 0..outlets {
                let ox = x + len * (i as f64 + 0.5) / outlets as f64;
                s.execute("line", &json!({"points": [[ox, 201.0], [ox, 202.0]]})).expect("outlet");
            }
        };
        for x0 in stations {
            bar(*x0, 13.4, 8);
            bar(x0 + 20.0, 13.4, 8);
            bar(x0 + 37.0, 4.5, 3);
        }
        for x0 in stations {
            // A valve (a bowtie) on each bar's feed.
            for cx in [x0 + 6.7, x0 + 26.7, x0 + 39.25] {
                s.execute(
                    "pline",
                    &json!({"vertices": [[cx - 1.0, 195.4], [cx + 1.0, 196.6], [cx + 1.0, 195.4], [cx - 1.0, 196.6]], "closed": true}),
                )
                .expect("valve");
            }
            s.execute("text", &json!({"at": [*x0, 205.0], "text": "MAN-HW", "height": 2})).expect("tag");
            s.execute("text", &json!({"at": [x0 + 20.0, 205.0], "text": "MAN-CW", "height": 2})).expect("tag");
            s.execute("pline", &json!({"vertices": [[x0 - 40.0, 175.0], [x0 + 6.7, 175.0], [x0 + 6.7, 199.0]]})).expect("hw feed");
            s.execute("text", &json!({"at": [x0 - 30.0, 176.5], "text": "1\" HW", "height": 2})).expect("hw tag");
            s.execute("pline", &json!({"vertices": [[x0 - 40.0, 190.0], [x0 + 26.7, 190.0], [x0 + 26.7, 199.0]]})).expect("cw feed");
            s.execute("text", &json!({"at": [x0 - 30.0, 191.5], "text": "1\" CW", "height": 2})).expect("cw tag");
        }
    }

    #[test]
    fn a_water_plans_manifolds_are_built_from_their_drawn_bars() {
        let mut s = Session::new();
        let stations = [100.0, 300.0];
        manifold_stations(&mut s, &stations);
        let d = s.doc().expect("doc").clone();
        let sh = SheetRef { rect: [0.0, 100.0, 500.0, 300.0], ..sheet("P-101", "P", "1", 0.0) };
        let (mep, read) = read_sheet(&d, &sh, MepKind::Pipe, 12.0);
        let kind = super::super::manifolds::rules().kind.clone();
        let bars: Vec<&cadaddy_walk3d::MepEquipment> = mep.equipment.iter().filter(|e| e.kind == kind).collect();
        // Every drawn bar is built (3 a station), at its drawn place and length.
        assert_eq!(bars.len(), 6, "{read:?} {:#?}", mep.equipment);
        for x0 in stations {
            for (x, len, system) in [(x0, 13.4, "HW"), (x0 + 20.0, 13.4, "CW"), (x0 + 37.0, 4.5, "CW")] {
                let mid = [x + len / 2.0, 200.5];
                let b = bars
                    .iter()
                    .find(|e| ((e.min[0] + e.max[0]) / 2.0 - mid[0]).abs() <= 1.0 && ((e.min[1] + e.max[1]) / 2.0 - mid[1]).abs() <= 1.0)
                    .unwrap_or_else(|| panic!("no manifold at {mid:?}: {bars:#?}"));
                let got: f64 = b.properties.get("LENGTH_IN").and_then(|v| v.parse().ok()).unwrap_or(0.0);
                assert!((got - len).abs() <= 0.1, "length {got} for {len}: {b:#?}");
                assert_eq!(b.systems, vec![system.to_string()], "{b:#?}");
                assert_eq!(b.properties.get("VALVE").map(String::as_str), Some("drawn"), "{b:#?}");
                assert_eq!(b.level, "Level 1");
            }
        }
        // Each with its own valve.
        let valves = mep.equipment.iter().filter(|e| e.kind == super::super::manifolds::rules().valve_kind).count();
        assert_eq!(valves, 6, "{:#?}", mep.equipment);
        // The HW and CW branches end on the bars they feed.
        for x0 in stations {
            for (sys, x) in [("HW", x0 + 6.7), ("CW", x0 + 26.7)] {
                let joined = mep.runs.iter().any(|r| {
                    r.system == sys
                        && [r.points.first(), r.points.last()].into_iter().flatten().any(|p| (p[0] - x).abs() < 0.5 && (p[1] - 200.0).abs() < 0.05)
                });
                assert!(joined, "{sys} at {x}: {:#?}", mep.runs);
            }
        }
    }

    /// Q6891 (a combined MEP plan): a combined MEP sheet's piping is read as a plumbing plan's;
    /// a mechanical plan's gas is read where no plumbing plan of its level draws the gas, and
    /// only there (once).
    #[test]
    fn a_combined_mep_plan_is_read_for_pipe_and_a_mechanical_plans_gas_once() {
        assert!(sheet("ME7", "ME", "R", 0.0).reads(MepKind::Pipe));
        assert!(sheet("X7", "ME", "R", 0.0).reads(MepKind::Pipe), "by its discipline");
        assert!(sheet("E1", "E", "1", 0.0).trades().is_empty());
        let gas = |s: &mut Session, x: f64| {
            s.execute("line", &json!({"points": [[x, 0], [x + 600.0, 0]]})).expect("line");
            s.execute("text", &json!({"at": [x + 300.0, 6], "text": "1\" G", "height": 4})).expect("tag");
        };
        let mut s = Session::new();
        gas(&mut s, 0.0);
        let d = s.doc().expect("doc").clone();
        let m = SheetRef { rect: [-100.0, -10.0, 700.0, 500.0], ..sheet("M-101", "M", "1", 0.0) };
        let read = read_sheets(&d, std::slice::from_ref(&m), 12.0, None);
        let g: f64 = read.mep.runs.iter().filter(|r| r.system == "G").map(|r| path_ft(&r.points, 12.0)).sum();
        assert!((g - 50.0).abs() < 1.0, "{g} {:?}", read.warnings);
        assert!(read.warnings.iter().any(|w| w.contains("read on the mechanical plan")), "{:?}", read.warnings);
        // A combined plan (Q6947's rule) draws it: read once, as a plumbing plan's, not again by
        // its duct pass as a mechanical plan's.
        let me = SheetRef { rect: [-100.0, -10.0, 700.0, 500.0], ..sheet("ME-101", "M", "1", 0.0) };
        let read = read_sheets(&d, std::slice::from_ref(&me), 12.0, None);
        let g: f64 = read.mep.runs.iter().filter(|r| r.system == "G").map(|r| path_ft(&r.points, 12.0)).sum();
        assert!((g - 50.0).abs() < 1.0, "once: {g} {:?}", read.warnings);
        assert!(!read.warnings.iter().any(|w| w.contains("read on the mechanical plan")), "{:?}", read.warnings);
        // A plumbing plan of the level draws the gas too: it is read there only.
        let mut t = Session::new();
        gas(&mut t, 0.0);
        gas(&mut t, 1000.0);
        let d = t.doc().expect("doc").clone();
        let p = SheetRef { rect: [900.0, -10.0, 1700.0, 500.0], ..sheet("P-101", "P", "1", 900.0) };
        let read = read_sheets(&d, &[m, p], 12.0, None);
        let g: Vec<&MepRun> = read.mep.runs.iter().filter(|r| r.system == "G").collect();
        assert!(!g.is_empty() && g.iter().all(|r| r.source_sheet == "P-101"), "{g:?}");
        let m_read = read.sheets.iter().find(|r| r.sheet == "M-101").expect("the mechanical plan");
        assert!(!m_read.by_system.contains_key("G"), "{m_read:?}");
    }

    #[test]
    fn a_sanitary_plan_reads_no_manifolds() {
        // The same stations under a sanitary plan's title: a drainage plan draws no water
        // manifolds, whatever its symbols look like.
        let mut s = Session::new();
        manifold_stations(&mut s, &[100.0]);
        s.execute("text", &json!({"at": [100.0, 120.0], "text": "PLUMBING 2ND FLOOR - SANITARY", "height": 6})).expect("title");
        s.execute("text", &json!({"at": [100.0, 112.0], "text": "SCALE: 1/8\" = 1'-0\"", "height": 3})).expect("scale");
        let d = s.doc().expect("doc").clone();
        assert_eq!(plan_title(&d).system, Some("SAN"));
        let sh = SheetRef { rect: [0.0, 100.0, 500.0, 300.0], ..sheet("P-102", "P", "2", 0.0) };
        let (mep, _) = read_sheet(&d, &sh, MepKind::Pipe, 12.0);
        let kind = super::super::manifolds::rules().kind.clone();
        assert!(!mep.equipment.iter().any(|e| e.kind == kind), "{:#?}", mep.equipment);
    }

    #[test]
    fn a_waste_plans_printed_drain_sizes_size_the_drains_they_label() {
        // Q6716: a corridor drain labelled with the print's inch mark (`6” S`) and the building
        // drain labelled with its system written out (`8" SANITARY MAIN`), lettered along each.
        let mut s = Session::new();
        s.execute("line", &json!({"points": [[0, 0], [600, 0]]})).expect("drain");
        s.execute("text", &json!({"at": [300, 6], "text": "6\u{201D} S", "height": 4})).expect("tag");
        s.execute("line", &json!({"points": [[0, 300], [600, 300]]})).expect("main");
        s.execute("text", &json!({"at": [250, 306], "text": "8\" SANITARY MAIN", "height": 4})).expect("main tag");
        let d = s.doc().expect("doc").clone();
        let sh = SheetRef { rect: [-100.0, -10.0, 700.0, 500.0], ..sheet("P-101", "P", "1", 0.0) };
        let (mep, read) = read_sheet(&d, &sh, MepKind::Pipe, 12.0);
        let sized = |y: f64| {
            mep.runs
                .iter()
                .find(|r| r.points.iter().all(|p| (p[1] - y).abs() < 1e-6))
                .map(|r| (r.system.as_str(), r.size_in[0], r.size_source.as_str()))
        };
        assert_eq!(sized(0.0), Some(("SAN", 6.0, "tag")), "{read:?} {:?}", mep.runs);
        assert_eq!(sized(300.0), Some(("SAN", 8.0, "tag")), "{read:?} {:?}", mep.runs);
    }

    /// A duct's two sides with its size tag, and a title block titled `title`.
    fn titled_sheet(title: &str) -> Drawing {
        let mut s = Session::new();
        for (a, b) in [([0.0, 0.0], [600.0, 0.0]), ([0.0, 12.0], [600.0, 12.0])] {
            s.execute("line", &json!({"points": [a, b]})).expect("line");
        }
        s.execute("text", &json!({"at": [300, 20], "text": "12x12 SA", "height": 4})).expect("tag");
        s.execute("text", &json!({"at": [620, 80], "text": "DRAWING TITLE", "height": 3})).expect("label");
        s.execute("text", &json!({"at": [620, 75], "text": title, "height": 3})).expect("title");
        s.execute("text", &json!({"at": [620, 60], "text": "M-5", "height": 6})).expect("number");
        s.doc().expect("doc").clone()
    }

    #[test]
    fn a_details_sheet_taken_for_a_plan_reads_no_ducts() {
        // Classify had no entry for the sheet (so it counts as a plan on level 1), but its
        // own title block says details and schedules.
        let sh = SheetRef { rect: [-10.0, -10.0, 700.0, 100.0], ..sheet("M-5", "M", "1", 0.0) };
        let (mep, read) = read_sheet(&titled_sheet("MECHANICAL DETAILS AND SCHEDULES"), &sh, MepKind::Duct, 12.0);
        assert!(mep.runs.is_empty(), "{read:?}");
        assert!(read.warnings.iter().any(|w| w.contains("schedule sheet, not a plan")), "{read:?}");
        let (mep, read) = read_sheet(&titled_sheet("MECHANICAL PLAN - LEVEL 1"), &sh, MepKind::Duct, 12.0);
        assert!(!mep.runs.is_empty(), "a plan's title reads its ducts: {read:?}");
        let (_, read) = read_sheet(&titled_sheet("PLUMBING RISER DIAGRAMS"), &sh, MepKind::Pipe, 12.0);
        assert!(read.warnings.iter().any(|w| w.contains("diagram sheet") && w.contains("no pipes")), "{read:?}");
    }

    #[test]
    fn reference_titles() {
        assert_eq!(reference_title("MECHANICAL DETAILS"), Some("detail"));
        assert_eq!(reference_title("HVAC SCHEDULES"), Some("schedule"));
        assert_eq!(reference_title("ENLARGED MECHANICAL PLANS AND DETAILS"), None);
        assert_eq!(reference_title("SECOND FLOOR HVAC"), None);
        // A maker's drawing of one product, its views named by side and product.
        assert_eq!(reference_title("PLAN VIEW - HOOD #4 (KH-4) 9' LONG"), Some("product drawing"));
        assert_eq!(reference_title("TOP VIEW - MODEL AB-12"), Some("product drawing"));
        assert_eq!(reference_title("ENLARGED PLAN VIEW - KITCHEN"), None, "a view of the building");
        assert_eq!(reference_title("PLAN REVIEW - HOOD EXHAUST PLAN"), None, "REVIEW is no VIEW");
    }

    #[test]
    fn a_products_plan_view_reads_no_ducts() {
        // A hood maker's shop drawing in the mechanical set (fix-phantom-duct-from-non-duct-lines):
        // the hood's outline and its collars' sizes looked like ductwork. Before: 1 run read.
        let sh = SheetRef { rect: [-10.0, -10.0, 700.0, 100.0], ..sheet("M-9", "M", "1", 0.0) };
        let (mep, read) = read_sheet(&titled_sheet("PLAN VIEW - HOOD #3 (KH-3) 6' LONG"), &sh, MepKind::Duct, 12.0);
        assert!(mep.runs.is_empty(), "{read:?}");
        assert!(read.warnings.iter().any(|w| w.contains("product drawing sheet, not a plan")), "{read:?}");
        // Its title block read as another title (a trade's sheet title), the title classify read
        // off the sheet names the product's view: no ducts either. A plan so titled still reads.
        let titled = |title: &str| SheetRef { title: title.into(), ..sh.clone() };
        let (mep, read) = read_sheet(&titled_sheet("KITCHEN EQUIPMENT"), &titled("PLAN VIEW - HOOD #3 (KH-3) 6' LONG"), MepKind::Duct, 12.0);
        assert!(mep.runs.is_empty(), "{read:?}");
        let (mep, read) = read_sheet(&titled_sheet("KITCHEN EQUIPMENT"), &titled("MECHANICAL PLAN"), MepKind::Duct, 12.0);
        assert!(!mep.runs.is_empty(), "{read:?}");
    }
}
