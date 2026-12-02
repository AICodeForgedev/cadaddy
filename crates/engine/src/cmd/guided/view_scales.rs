//! Scales and view rectangles: each sheet's scale, views and their regions.

use super::*;
use cadaddy_mepfix::key;

/// The handles one sheet's import created: `lo..hi`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SheetSpan {
    /// The sheet's number (`E-4`), or its file when it has none.
    pub sheet: String,
    pub lo: u64,
    pub hi: u64,
}

/// How an imported sheet's scale was read (the PDF import's scale and its source).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetScale {
    pub sheet: String,
    /// The sheet's type (`plan`, `enlarged_plan`, `rcp` …).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Drawing inches per sheet inch (1: paper size).
    pub scale: f64,
    /// What the import says the scale came from.
    pub source: String,
    /// The scale its plan views print (sheet inches per foot), when the import read it from a
    /// sheet of several scales: with `scale`, how many drawing units a foot of its plans is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_scale: Option<f64>,
    /// The sheet's paper size (inches, width × height), when the import reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<[f64; 2]>,
}

impl SheetScale {
    /// How the scale was read: `given`, `note`, `lettering` (a note drawn as shapes),
    /// `dimensions`, `same floor` (another plan of its floor that prints its scale, Q6360),
    /// `peers` (the plans of its trade and paper size, Q6518), `do not scale` or `none`.
    pub fn how(&self) -> &'static str {
        let src = self.source.as_str();
        if src.starts_with(super::planscale::SAME_FLOOR_SOURCE) {
            "same floor"
        } else if src.starts_with(super::planscale::PEERS_SOURCE) {
            "peers"
        } else if src == "option" {
            "given"
        } else if src.contains("DO NOT SCALE") {
            "do not scale"
        } else if src.starts_with("scale note") && src.contains("lettering") {
            "lettering"
        } else if src.starts_with("scale note") {
            "note"
        } else if src.starts_with("dimension strings") {
            "dimensions"
        } else if src.starts_with(cadaddy_mepfix::printset::DRAWING_SHEET_SOURCE) {
            // A DWG/DXF sheet is drawn full size: measured whatever its plot scale (Q6382).
            "drawing"
        } else {
            "none"
        }
    }
    /// A floor, ceiling or enlarged plan imported at paper size with no scale read: nothing on it
    /// can be measured. A DO NOT SCALE plan left at sheet size (no note detected on it, or only a
    /// detail's) is one too: it is scaled from a plan of its floor or its peers, or asked for its
    /// scale, never left at 1x with a log line (Q6518).
    pub fn plan_at_paper_size(&self) -> bool {
        matches!(self.kind.as_str(), "plan" | "enlarged_plan" | "rcp") && matches!(self.how(), "none" | "do not scale") && self.scale <= 1.0
    }
}

/// A plan read at another scale than the set's other plans of its paper size (Q6395).
#[derive(Clone, Debug, PartialEq)]
pub struct OffSetScale {
    pub sheet: String,
    /// The scale it was read at, and how.
    pub scale: f64,
    pub how: &'static str,
    /// The scale the set's other plans of its paper size share, and how many do.
    pub set_scale: f64,
    pub set_sheets: usize,
}

/// How closely (relative) two sheets' scales, or paper sizes, must agree to be the same.
pub(super) const SET_SCALE_AGREE: f64 = 0.01;

/// The floor plans read at another scale than the set's other floor plans of the same paper
/// size: a set draws its floor plans at one scale, so a plan that comes in at another (a scale
/// note misread, two dimension strings taken for one) is a different size from the rest. Only
/// where at least two other plans agree on one scale and it is the most common; a scale the job
/// was given is the user's, and a sheet whose own plan views print the scale it came in at is
/// drawn at another scale, not misread (a 1/8" roof plan in a set of 1/4" floor plans, Q6396):
/// it is never reported, but it still counts among the others' peers (Q6441).
pub fn plans_off_set_scale(scales: &[SheetScale]) -> Vec<OffSetScale> {
    let same = |a: f64, b: f64| (a / b - 1.0).abs() <= SET_SCALE_AGREE;
    let plans: Vec<(&SheetScale, [f64; 2])> = scales
        .iter()
        // A plan left at paper size is no evidence of the set's scale (Q6360: five plans read at
        // their notes were called off "the set's 1x" of three paper-size ones).
        .filter(|sc| sc.kind == "plan" && sc.how() != "given" && !sc.plan_at_paper_size() && sc.scale.is_finite() && sc.scale > 0.0)
        .filter_map(|sc| {
            let [w, h] = sc.paper?;
            (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some((sc, [w.max(h), w.min(h)]))
        })
        .collect();
    let mut out = Vec::new();
    // A sheet whose own plan views confirm its scale is exempt from being reported, but it still
    // votes: it is the surest evidence of the set's scale (Q6441).
    for (sc, paper) in plans.iter().filter(|(sc, _)| !sc.plan_scale.is_some_and(|v| same(sc.scale * v, 12.0))) {
        let peers: Vec<&SheetScale> =
            plans.iter().filter(|(o, p)| !std::ptr::eq(*o, *sc) && same(p[0], paper[0]) && same(p[1], paper[1])).map(|(o, _)| *o).collect();
        // the peers' most common scale
        let Some((set_scale, n)) = peers
            .iter()
            .map(|a| (a.scale, peers.iter().filter(|b| same(b.scale, a.scale)).count()))
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.total_cmp(&a.0)))
        else {
            continue;
        };
        let with_it = peers.iter().filter(|b| same(b.scale, sc.scale)).count() + 1;
        if n >= 2 && !same(sc.scale, set_scale) && n > with_it {
            out.push(OffSetScale { sheet: sc.sheet.clone(), scale: sc.scale, how: sc.how(), set_scale, set_sheets: n });
        }
    }
    out
}

/// `P-3 at 25x (note) against 96x on 2 other plans`, for a finding or a warning.
pub(super) fn off_set_scale_list(off: &[OffSetScale]) -> String {
    off.iter()
        .take(MAX_QUESTIONS_PER_STAGE)
        .map(|o| format!("{} at {}x ({}) against {}x on {} other plan(s) of its paper size", o.sheet, o.scale, o.how, o.set_scale, o.set_sheets))
        .collect::<Vec<_>>()
        .join("; ")
}

/// The report's sheet scales: how many sheets' scales were read each way, and the plans left at
/// paper size.
pub(super) fn sheet_scales_report(job: &GuidedJob) -> Value {
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for sc in &job.sheet_scales {
        *by.entry(sc.how()).or_default() += 1;
    }
    let paper: Vec<&str> = job.sheet_scales.iter().filter(|sc| sc.plan_at_paper_size()).map(|sc| sc.sheet.as_str()).collect();
    let at_scale = job.sheet_scales.iter().filter(|sc| sc.scale > 1.0).count();
    let off: Vec<Value> = plans_off_set_scale(&job.sheet_scales)
        .iter()
        .map(|o| json!({"sheet": o.sheet, "scale": o.scale, "how": o.how, "set_scale": o.set_scale, "set_sheets": o.set_sheets}))
        .collect();
    // Each plan's scale and where it came from (Q6518): a note, a fit, its peers, paper size.
    let plans: Vec<Value> = job
        .sheet_scales
        .iter()
        .filter(|sc| matches!(sc.kind.as_str(), "plan" | "enlarged_plan" | "rcp"))
        .take(MAX_REPORTED_PLAN_SCALES)
        .map(|sc| json!({"sheet": sc.sheet, "scale": (sc.scale * 1000.0).round() / 1000.0, "how": sc.how(), "source": sc.source.chars().take(160).collect::<String>()}))
        .collect();
    json!({"sheets": job.sheet_scales.len(), "at_real_scale": at_scale, "by": by, "plans_at_paper_size": paper, "plans_off_set_scale": off, "plans": plans})
}

/// Plans whose scale and source the report lists, at most.
pub(super) const MAX_REPORTED_PLAN_SCALES: usize = 400;

/// An imported sheet's rectangle in the job's drawing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SheetRegion {
    pub number: String,
    pub level: String,
    /// The sheet's discipline letter (`A`, `E`, `M`…) and type (`plan`, `enlarged_plan`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub discipline: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// `[x0, y0, x1, y1]`, drawing units.
    pub rect: [f64; 4],
    /// Where the sheet's views are: inside its border, off its title block (the whole `rect`
    /// when no frame was found). Nothing outside it is building.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<[f64; 4]>,
    /// The title-block strip, when one was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_block: Option<[f64; 4]>,
    /// Why the sheet is never built into a building level (`site/civil`, `no level`); empty
    /// for a sheet of a storey.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub not_built: String,
    /// Every level this sheet covers (a typical-floor plan covers several).  Empty means
    /// only `level`.  When non-empty, `level` equals `levels[0]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub levels: Vec<String>,
    /// For a sheet printing several plans of different levels (`3RD FLOOR PLAN` beside `4TH
    /// FLOOR PLAN`): the one view this region is, so its level takes only what lies in it. The
    /// sheet is then one region per view, all with the same `rect`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<SheetView>,
}

impl SheetRegion {
    /// Every level this sheet covers. Falls back to `[level]` when `levels` is empty.
    pub fn all_levels(&self) -> Vec<String> {
        if self.levels.is_empty() { if self.level.is_empty() { Vec::new() } else { vec![self.level.clone()] } } else { self.levels.clone() }
    }

    /// Whether `at` is in the sheet's drawing area (off its border and title block).
    pub fn in_area(&self, at: [f64; 2]) -> bool {
        let r = self.area.unwrap_or(self.rect);
        at[0] >= r[0].min(r[2]) && at[0] <= r[0].max(r[2]) && at[1] >= r[1].min(r[3]) && at[1] <= r[1].max(r[3])
    }

    /// Whether `at` is in this region's view (the whole sheet for a sheet of one view).
    pub fn in_view(&self, at: [f64; 2]) -> bool {
        self.view.as_ref().is_none_or(|v| in_rect(&v.rect, at))
    }

    /// Where the level's plan is: its view, else the sheet's drawing area, else the sheet.
    pub fn plan_rect(&self) -> [f64; 4] {
        self.view.as_ref().map_or_else(|| self.area.unwrap_or(self.rect), |v| v.rect)
    }
}

/// A sheet of the site (`site/civil`, or a trade's plan of the site built as site work).
pub(super) fn is_site_reason(why: &str) -> bool {
    why == "site/civil" || why == super::sitework::SITE_WORK
}

/// Why a life safety, occupancy load or code plan is never built (Q6559): it is a reference
/// sheet drawn over the floor plans for review; its symbols (pull stations, extinguishers, exit
/// lights, card readers) are the trades' own plans' to place.
pub const REFERENCE_SHEET: &str = "reference sheet (life safety, occupancy or code plan)";

/// Whether sheet `number` titled `title` is a reference sheet ([`REFERENCE_SHEET`]), by the part
/// of its title that types it ([`cadaddy_mepfix::printset::reference_title`]): `EQUIPMENT/ LIFE
/// SAFETY` is the floor's equipment plan, which also prints its life safety.
pub(crate) fn reference_sheet(number: &str, title: &str) -> bool {
    cadaddy_mepfix::printset::reference_title(number, title)
}

/// A loaded sheet's region levels: its level, the levels it covers and why it is never built
/// ([`not_built_reason`]). A trade's plan of the site reads on the site datum: no storey's stage
/// takes its objects (the site work step builds them). A life safety or code plan is a reference
/// sheet ([`REFERENCE_SHEET`]): no storey of its own, even when its views are titled by floor.
pub(crate) fn region_levels(
    number: &str,
    discipline: &str,
    title: &str,
    level: String,
    levels: Vec<String>,
    level_source: &str,
) -> (String, Vec<String>, &'static str) {
    let not_built = not_built_reason(discipline, title, &level, level_source);
    if not_built == super::sitework::SITE_WORK {
        (super::sitework::SITE_LEVEL.to_string(), levels, not_built)
    } else if !is_site_reason(not_built) && reference_sheet(number, title) {
        (String::new(), Vec::new(), REFERENCE_SHEET)
    } else {
        (level, levels, not_built)
    }
}

pub(super) fn in_rect(r: &[f64; 4], at: [f64; 2]) -> bool {
    at[0] >= r[0].min(r[2]) && at[0] <= r[0].max(r[2]) && at[1] >= r[1].min(r[3]) && at[1] <= r[1].max(r[3])
}

/// Why a sheet is never built into a building level: a civil, landscape or site sheet, or a
/// plan whose title and number name no level (it was only given the lowest, to confirm). A
/// trade's plan of the site (its discipline or its title a trade's: `SITE PLAN - MEP`) is built
/// as site work ([`super::sitework`]), not on a storey.
pub fn not_built_reason(discipline: &str, title: &str, level: &str, level_source: &str) -> &'static str {
    if cadaddy_walk3d::levels::is_datum_name(level) || cadaddy_mepfix::sheet_facts::is_site_sheet(discipline, title) {
        if super::sitework::trade_site_sheet(discipline, title) { super::sitework::SITE_WORK } else { "site/civil" }
    } else if level.trim().is_empty() || level_source == "default" {
        "no level"
    } else {
        ""
    }
}

/// The job's plan sheets that print several plans of different levels (`3RD FLOOR PLAN` beside
/// `4TH FLOOR PLAN`), each split into one region per view: the view's level, its title and its
/// part of the sheet ([`super::printmep::sheet_views`]). A sheet of one view keeps its region, a
/// typical-floor plan its several levels: it is the one case where one view feeds several levels.
/// `typical[i]`: region `i`'s sheet is titled as a typical plan. Any other sheet that shows
/// several levels is split even when its views carry no title the readers find (by its blocks
/// of linework), so no floor-specific plan feeds two levels.
pub(crate) fn split_view_regions(d: &cadaddy_doc::Drawing, regions: Vec<SheetRegion>, typical: &[bool]) -> Vec<SheetRegion> {
    // A reference sheet stays whole and off every storey: its views titled by floor (`LIFE
    // SAFETY PLAN - LEVEL 1`) don't make it that floor's plan (Q6559).
    let candidate = |r: &SheetRegion| matches!(r.kind.as_str(), "plan" | "enlarged_plan") && r.view.is_none() && r.not_built != REFERENCE_SHEET;
    let sheets: Vec<Option<([f64; 4], [f64; 4], Vec<String>)>> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let levels = if typical.get(i).copied().unwrap_or(false) { Vec::new() } else { r.levels.clone() };
            candidate(r).then(|| (r.rect, r.area.unwrap_or(r.rect), levels))
        })
        .collect();
    let mut views = super::printmep::sheet_views(d, &sheets);
    let mut out = Vec::with_capacity(regions.len());
    for (i, r) in regions.into_iter().enumerate() {
        let found = views.get_mut(i).map(std::mem::take).unwrap_or_default();
        // A floor plan beside the storey's other plans comes with no level of its own: it stays
        // the sheet's, and only a floor plan sheet is narrowed to it (an enlarged plan sheet's
        // views are read by their room types).
        let own_storey = found.first().is_some_and(|v| v.level.is_empty());
        if found.is_empty() || (own_storey && (r.kind != "plan" || typical.get(i).copied().unwrap_or(false))) {
            out.push(r);
            continue;
        }
        if own_storey {
            let mut found = found.into_iter();
            let view = found.next().map(|v| SheetView { title: v.title, rect: v.rect });
            out.push(SheetRegion { view, ..r.clone() });
            // A trade sheet's plans titled as a level of their own (a mechanical roof plan beside
            // the mechanical plan, Q6892): each a region of that level, never the sheet's floor.
            // An architectural sheet's stay out of it: a level's plan is its own sheet's, and a
            // roof plan beside the floor plan is no more than the floor plan's neighbour.
            let trade = !r.discipline.eq_ignore_ascii_case("A");
            for v in found.filter(|v| trade && !v.level.is_empty()) {
                let view = Some(SheetView { title: v.title, rect: v.rect });
                out.push(SheetRegion { level: v.level, levels: v.levels, view, ..r.clone() });
            }
            continue;
        }
        for v in found {
            // A view that is itself a life safety or code plan (beside the floor's plans) is
            // reference: on no storey.
            let reference = !is_site_reason(&r.not_built) && cadaddy_mepfix::sheet_facts::is_reference_sheet(&v.title);
            let not_built = if is_site_reason(&r.not_built) {
                r.not_built.clone()
            } else if reference {
                REFERENCE_SHEET.to_string()
            } else {
                String::new()
            };
            let (level, levels) = if reference { (String::new(), Vec::new()) } else { (v.level, v.levels) };
            out.push(SheetRegion { level, levels, not_built, view: Some(SheetView { title: v.title, rect: v.rect }), ..r.clone() });
        }
    }
    out
}

/// A block of linework is one of a sheet's views when it is at least this share of its largest
/// block (cells): smaller ones are keys, legends' boxes, stamps.
pub(super) const VIEW_BLOCK_SHARE: f64 = 0.4;
/// Most plan sheets weighed for a plan view the readers could not tell (a guard on hostile sets).
pub(super) const MAX_UNCLEAR_SHEETS: usize = 400;

/// The plan sheets read in one view ([`split_view_regions`]): sheet, level, the view's title and
/// rectangle, and the sheet's scale (the note under its plan's title, when it prints several).
/// And the plan sheets of one storey read whole that print several big blocks of linework (views)
/// none of which the readers could tell for the plan: sheet, its middle and the blocks.
pub(super) fn plan_view_report(
    d: &cadaddy_doc::Drawing,
    regions: &[SheetRegion],
    typical: &BTreeSet<String>,
    scales: &[SheetScale],
) -> (Vec<Value>, Vec<(String, [f64; 2], Vec<[f64; 4]>)>) {
    use cadaddy_doc::EntityKind;
    let scale_of = |sheet: &str| {
        scales.iter().find(|sc| sc.sheet.eq_ignore_ascii_case(sheet)).map_or_else(
            || Value::Null,
            |sc| json!({"scale": (sc.scale * 1000.0).round() / 1000.0, "plan_scale": sc.plan_scale, "source": sc.source.chars().take(160).collect::<String>()}),
        )
    };
    let views: Vec<Value> = regions
        .iter()
        .filter_map(|r| {
            let v = r.view.as_ref()?;
            Some(json!({"sheet": r.number, key::LEVEL: r.level, "plan_view": v.title, "rect": v.rect.map(|x| x.round()), "scale": scale_of(&r.number)}))
        })
        .collect();
    let looked: Vec<(usize, [f64; 4])> = regions
        .iter()
        .enumerate()
        .filter(|(_, r)| r.view.is_none() && r.kind == "plan" && r.not_built.is_empty() && r.all_levels().len() <= 1 && !typical.contains(&r.number))
        .map(|(i, r)| (i, r.area.unwrap_or(r.rect)))
        .filter(|(_, a)| a.iter().all(|v| v.is_finite()))
        .take(MAX_UNCLEAR_SHEETS)
        .collect();
    let mut unclear = Vec::new();
    if looked.is_empty() {
        return (views, unclear);
    }
    // The linework of each sheet looked at (the only kinds the blocks are made of), one pass.
    let mut per: Vec<Vec<cadaddy_doc::Entity>> = vec![Vec::new(); looked.len()];
    for e in d.model.iter() {
        if !matches!(e.kind, EntityKind::Line(_) | EntityKind::LwPolyline(_) | EntityKind::Circle(_) | EntityKind::Arc(_)) {
            continue;
        }
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let c = b.center();
        if let Some(k) = looked.iter().position(|(_, a)| in_rect(a, [c.x, c.y]))
            && let Some(v) = per.get_mut(k)
        {
            v.push((**e).clone());
        }
    }
    let mut shell = d.clone();
    shell.model = cadaddy_doc::EntityStore::new();
    for ((i, a), ents) in looked.iter().zip(per) {
        if ents.is_empty() {
            continue;
        }
        let mut sub = shell.clone();
        sub.model.push_many(ents);
        let blocks = cadaddy_mepfix::sheet_facts::view_regions(&sub);
        let largest = blocks.iter().map(|b| b.1).max().unwrap_or(0) as f64;
        let big: Vec<[f64; 4]> = blocks.iter().filter(|b| b.1 as f64 >= VIEW_BLOCK_SHARE * largest).map(|b| b.0).collect();
        if big.len() >= 2
            && let Some(r) = regions.get(*i)
        {
            unclear.push((r.number.clone(), [(a[0] + a[2]) / 2.0, (a[1] + a[3]) / 2.0], big.into_iter().take(16).collect()));
        }
    }
    (views, unclear)
}

/// A page read on its own (a sheet the job didn't load) as a sheet region: its extents, and the
/// border and title block its frame lines show. `None` for a page of no extents.
pub(crate) fn page_region(page: &cadaddy_doc::Drawing, number: &str, discipline: &str) -> Option<SheetRegion> {
    let b = page.extents(&cadaddy_doc::Space::Model);
    if b.is_empty() || !(b.min.x.is_finite() && b.min.y.is_finite() && b.max.x.is_finite() && b.max.y.is_finite()) {
        return None;
    }
    let rect = [b.min.x, b.min.y, b.max.x, b.max.y];
    let frame = sheet_frames(page, &[rect]).into_iter().next()?;
    Some(SheetRegion {
        number: number.to_string(),
        level: String::new(),
        discipline: discipline.to_string(),
        kind: String::new(),
        rect,
        area: frame.border.then_some(frame.area).or(frame.title_block.map(|_| frame.area)),
        title_block: frame.title_block,
        not_built: String::new(),
        levels: Vec::new(),
        view: None,
    })
}

/// Straight lines longer than this share of a sheet's shorter side are measured for its frame.
pub(super) const FRAME_RULE_SHARE: f64 = 0.25;

/// Each sheet's frame ([`cadaddy_mepfix::sheet_facts::sheet_frame`]): its long straight lines
/// (one pass over the drawing), then its border and title block.
pub(crate) fn sheet_frames(d: &cadaddy_doc::Drawing, rects: &[[f64; 4]]) -> Vec<cadaddy_mepfix::sheet_facts::SheetFrame> {
    use cadaddy_doc::EntityKind;
    use cadaddy_geom::Vec2;
    let shortest =
        rects.iter().map(|r| (r[2] - r[0]).abs().min((r[3] - r[1]).abs())).filter(|v| v.is_finite() && *v > 0.0).fold(f64::INFINITY, f64::min);
    let mut per: Vec<Vec<(Vec2, Vec2)>> = vec![Vec::new(); rects.len()];
    if shortest.is_finite() {
        let min_len = FRAME_RULE_SHARE * shortest;
        let mut put = |a: Vec2, b: Vec2| {
            if !(a.is_finite() && b.is_finite()) || a.dist(b) < min_len {
                return;
            }
            let m = (a + b) * 0.5;
            let inside = |r: &[f64; 4]| m.x >= r[0].min(r[2]) && m.x <= r[0].max(r[2]) && m.y >= r[1].min(r[3]) && m.y <= r[1].max(r[3]);
            if let Some(i) = rects.iter().position(inside)
                && let Some(v) = per.get_mut(i)
            {
                v.push((a, b));
            }
        };
        for e in d.model.iter() {
            match &e.kind {
                EntityKind::Line(l) => put(l.a.xy(), l.b.xy()),
                EntityKind::LwPolyline(p) => {
                    for w in p.vertices.windows(2) {
                        if let [a, b] = w {
                            put(a.p, b.p);
                        }
                    }
                    if p.closed
                        && let (Some(a), Some(b)) = (p.vertices.last(), p.vertices.first())
                    {
                        put(a.p, b.p);
                    }
                }
                _ => {}
            }
        }
    }
    let mut frames: Vec<cadaddy_mepfix::sheet_facts::SheetFrame> =
        rects.iter().zip(&per).map(|(r, segs)| cadaddy_mepfix::sheet_facts::sheet_frame(segs, *r)).collect();
    title_blocks_by_repeated_text(d, rects, &mut frames);
    frames
}

/// A text is the sheets' furniture when the same words stand at the same place (in the sheet's
/// width and height) on at least this share of the sheets...
pub(super) const REPEATED_TEXT_SHARE: f64 = 0.5;
/// ...and on at least this many.
pub(super) const REPEATED_TEXT_SHEETS: usize = 3;
/// The same place: within this share of the sheet's width and height.
pub(super) const REPEATED_TEXT_NEAR: f64 = 0.004;
/// A title-block strip is within this share of the sheet's right edge (or of its bottom edge,
/// [`TITLE_STRIP_BOTTOM`])...
pub(super) const TITLE_STRIP_RIGHT: f64 = 0.25;
pub(super) const TITLE_STRIP_BOTTOM: f64 = 0.2;
/// ...and holds at least this many of its repeated texts.
pub(super) const TITLE_STRIP_TEXTS: usize = 3;
/// The most texts of one wording compared place by place.
pub(super) const MAX_REPEATED_TEXTS: usize = 4_000;

/// The title block of a sheet that rules none (no strip drawn from edge to edge): the
/// strip along its right (else bottom) edge where the texts every sheet of the set prints at the
/// same place stand (the project's name and address, the firm, the stamp). Nothing there is
/// building: without it, a stamp's name was read as a room and its boxes as walls.
pub(super) fn title_blocks_by_repeated_text(d: &cadaddy_doc::Drawing, rects: &[[f64; 4]], frames: &mut [cadaddy_mepfix::sheet_facts::SheetFrame]) {
    if rects.len() < REPEATED_TEXT_SHEETS || frames.iter().all(|f| f.title_block.is_some()) {
        return;
    }
    let norm = |r: &[f64; 4]| (r[0].min(r[2]), r[1].min(r[3]), (r[2] - r[0]).abs(), (r[3] - r[1]).abs());
    // Each text by its words: its sheet, its place on the sheet (0..1 across and up), its height.
    let mut by_words: BTreeMap<String, Vec<(usize, [f64; 2], f64, f64)>> = BTreeMap::new();
    for t in cadaddy_mepfix::sheet_facts::texts(d) {
        let Some(i) = rects.iter().position(|r| in_rect(r, [t.at.x, t.at.y])) else { continue };
        let Some(r) = rects.get(i) else { continue };
        let (x0, y0, w, h) = norm(r);
        if !(w > 0.0 && h > 0.0) {
            continue;
        }
        let list = by_words.entry(t.value.trim().to_ascii_uppercase()).or_default();
        if list.len() < MAX_REPEATED_TEXTS {
            list.push((i, [(t.at.x - x0) / w, (t.at.y - y0) / h], t.at.x, t.at.y + t.height));
        }
    }
    let need = REPEATED_TEXT_SHEETS.max((REPEATED_TEXT_SHARE * rects.len() as f64).ceil() as usize);
    // Per sheet: the repeated texts' left edges in its right band, their tops in its bottom band.
    let mut right: Vec<Vec<f64>> = vec![Vec::new(); rects.len()];
    let mut bottom: Vec<Vec<f64>> = vec![Vec::new(); rects.len()];
    for list in by_words.values() {
        let sheets: BTreeSet<usize> = list.iter().map(|x| x.0).collect();
        if sheets.len() < need {
            continue;
        }
        for (i, p, x, top) in list {
            let near = |q: &[f64; 2]| (q[0] - p[0]).abs() <= REPEATED_TEXT_NEAR && (q[1] - p[1]).abs() <= REPEATED_TEXT_NEAR;
            let same_place: BTreeSet<usize> = list.iter().filter(|o| near(&o.1)).map(|o| o.0).collect();
            if same_place.len() < need {
                continue;
            }
            if p[0] >= 1.0 - TITLE_STRIP_RIGHT
                && let Some(v) = right.get_mut(*i)
            {
                v.push(*x);
            } else if p[1] <= TITLE_STRIP_BOTTOM
                && let Some(v) = bottom.get_mut(*i)
            {
                v.push(*top);
            }
        }
    }
    for (i, f) in frames.iter_mut().enumerate() {
        // (A sheet whose title block was found by its rules keeps it.)
        let (Some(r), None) = (rects.get(i), f.title_block) else { continue };
        let (x0, y0, w, h) = norm(r);
        let pad = 0.005 * w.min(h);
        let (xs, tops) = (right.get(i).map_or(&[][..], Vec::as_slice), bottom.get(i).map_or(&[][..], Vec::as_slice));
        if xs.len() >= TITLE_STRIP_TEXTS {
            let edge = xs.iter().copied().fold(f64::INFINITY, f64::min) - pad;
            if edge > f.area[0] && edge < f.area[2] {
                f.title_block = Some([edge, y0, x0 + w, y0 + h]);
                f.area[2] = edge;
            }
        } else if tops.len() >= TITLE_STRIP_TEXTS {
            let edge = tops.iter().copied().fold(f64::NEG_INFINITY, f64::max) + pad;
            if edge > f.area[1] && edge < f.area[3] {
                f.title_block = Some([x0, y0, x0 + w, edge]);
                f.area[1] = edge;
            }
        }
    }
}

/// The always-asked questions of a plan's scale (Q6360): each built plan left at paper size
/// (`paper`: its sheet names) asks for its scale, or that it is no plan; then each level whose
/// architectural floor plan covers less than the rules data's minimum (a scale misread, a sheet
/// at its own units) is a high finding and asks for its plan's scale, or that it really is that
/// small. Neither is ever taken by default, in auto mode too.
///
/// Q6582: a plan left at paper size that is no storey's floor plan (a cover, general, civil or
/// structural sheet, a framing or truss plan, a sheet whose stroke-lettered number and title read
/// unsure, a "title" that is an address: [`super::planscale::not_a_storey_plan`]) is not asked:
/// it is left out of the building (`not_built`) and the sheets are one finding, so an auto job
/// is never stopped by them.
pub(super) fn scale_questions(job: &mut GuidedJob, stage: StageName, regions: &mut [SheetRegion], paper: &[String], sheets: &[&Value], k_in: f64) {
    use super::planscale as ps;
    let base = |n: &str| n.split('/').next().unwrap_or(n).trim().to_string();
    let entry = |n: &str| -> Option<Value> {
        sheets
            .iter()
            .find(|sh| sh.get("number").and_then(Value::as_str).is_some_and(|x| base(x).eq_ignore_ascii_case(&base(n))))
            .map(|sh| (*sh).clone())
    };
    let title = |n: &str| entry(n).and_then(|sh| sh.get("title").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
    let at_paper = |n: &str| paper.iter().any(|p| base(p).eq_ignore_ascii_case(&base(n)));
    let mut left_out: BTreeMap<String, String> = BTreeMap::new();
    for r in regions.iter_mut() {
        if !at_paper(&r.number) || !matches!(r.kind.as_str(), "plan" | "enlarged_plan") || !r.not_built.is_empty() || r.all_levels().is_empty() {
            continue;
        }
        let t = title(&r.number);
        if let Some(why) = no_storey_plan_why(job, sheets, r) {
            r.not_built = format!("{}: {why}", ps::NOT_STOREY_PLAN);
            left_out.entry(r.number.to_ascii_uppercase()).or_insert_with(|| {
                let t: String = t.trim().chars().take(80).collect();
                if t.is_empty() { format!("{}: {why}", r.number) } else { format!("{} \"{t}\": {why}", r.number) }
            });
        }
    }
    if !left_out.is_empty() {
        let list: Vec<String> = left_out.values().take(MAX_QUESTIONS_PER_STAGE).cloned().collect();
        let more = left_out.len().saturating_sub(list.len());
        progress_line(&format!("  sheets: {} plan sheet(s) with no scale left out, no storey's floor plan: {}", left_out.len(), list.join("; ")));
        job.add_finding(
            stage,
            &format!(
                "{} plan sheet(s) with no scale left out of the building, not asked: no storey's floor plan ({}{})",
                left_out.len(),
                list.join("; "),
                if more > 0 { format!("; and {more} more") } else { String::new() }
            ),
            "No scale reads on them and no plan of their floor gives one; a cover, general, civil or structural sheet (a framing or truss plan is drawn over a floor plan), or a sheet whose number and title the stroke OCR read unsure, is not the plan a storey is built from, so the job goes on without it instead of stopping to ask its scale",
            3,
            vec!["Leave them out".into(), "Give the sheet's scale, level and type (job.sheets.set) to build it".into()],
            None,
            false,
        );
        job.audit("plan_sheets_left_out_no_scale", "pipeline", None, Some(stage), Some(json!(left_out)));
    }
    // Q6638: in an unattended job, a plan at paper size whose every level has its floor plan read
    // at a scale on another sheet is not the plan its storey is built from: it is left out by
    // default (`Not a plan`) and listed for review, so the job goes on instead of stopping. Asked
    // (with that default) when someone answers.
    let mut by_default: BTreeMap<String, String> = BTreeMap::new();
    let mut defaults: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for i in 0..regions.len() {
        let Some(r) = regions.get(i) else { continue };
        if !at_paper(&r.number) || !matches!(r.kind.as_str(), "plan" | "enlarged_plan") || !r.not_built.is_empty() {
            continue;
        }
        let Some(plans) = ps::storey_plans_elsewhere(r, regions, &at_paper) else { continue };
        let number = base(&r.number);
        if job.auto {
            let t: String = title(&number).trim().chars().take(80).collect();
            let what = if t.is_empty() { number.clone() } else { format!("{number} \"{t}\"") };
            by_default.entry(number.to_ascii_uppercase()).or_insert_with(|| format!("{what}: its storey's floor plan is {}", plans.join(", ")));
            if let Some(r) = regions.get_mut(i) {
                r.not_built = format!(
                    "{}: its storey's floor plan is {}, read at a scale; left out by default (unattended)",
                    ps::NOT_STOREY_PLAN,
                    plans.join(", ")
                );
            }
        } else {
            defaults.insert(number.to_ascii_uppercase(), plans);
        }
    }
    if !by_default.is_empty() {
        let list: Vec<String> = by_default.values().take(MAX_QUESTIONS_PER_STAGE).cloned().collect();
        let more = by_default.len().saturating_sub(list.len());
        progress_line(&format!("  sheets: {} plan sheet(s) with no scale left out by default, for review: {}", by_default.len(), list.join("; ")));
        job.add_finding(
            stage,
            &format!(
                "{} plan sheet(s) with no scale left out of the building by default, for review: not the plan their storey is built from ({}{})",
                by_default.len(),
                list.join("; "),
                if more > 0 { format!("; and {more} more") } else { String::new() }
            ),
            "No scale reads on them and no plan of their floor gives one, and each of their levels is built from an architectural floor plan read at a scale, so an unattended job takes the default (Not a plan: leave it out) instead of stopping to ask; what they draw is missing until their scale is given",
            3,
            vec![ps::LEAVE_OUT.into(), "Give the sheet's scale (job.sheets.set) to build it".into()],
            None,
            false,
        );
        job.audit("plan_sheets_left_out_by_default", "pipeline", None, Some(stage), Some(json!(by_default)));
    }
    let regions: &[SheetRegion] = regions;
    let built = |n: &str| {
        regions.iter().any(|r| {
            r.number.eq_ignore_ascii_case(&base(n))
                && matches!(r.kind.as_str(), "plan" | "enlarged_plan")
                && r.not_built.is_empty()
                && !r.all_levels().is_empty()
        })
    };
    let printed = ps::printed_scale_choices(&job.sheet_scales);
    let mut asked: BTreeSet<String> = BTreeSet::new();
    for sheet in paper.iter().filter(|n| built(n)).take(MAX_QUESTIONS_PER_STAGE) {
        let number = base(sheet);
        let mut choices = printed.clone();
        choices.push(ps::LEAVE_OUT.into());
        let why = "No scale note or lettering reads on it, its dimension strings don't agree on one, and no plan of its floor that prints its scale has its outline: built at the sheet's own size its level would be a few square feet. Give its scale as printed (1/8\" = 1'-0\", or drawing units a sheet inch), or say it is no plan";
        match defaults.get(&number.to_ascii_uppercase()) {
            // Not the plan its storey is built from (Q6638): leaving it out is the default.
            Some(plans) => ps::ask(
                job,
                stage,
                ps::no_scale_question(&number, &title(&number)),
                format!("{why}. Its storey is built from {}, read at a scale: leaving it out is the default", plans.join(", ")),
                &number,
                choices,
                json!({"scale": "paper size", "printed_in_set": printed, "storey_plans": plans}),
                Some(ps::LEAVE_OUT.into()),
            ),
            None => ps::ask_always(
                job,
                stage,
                ps::no_scale_question(&number, &title(&number)),
                why.into(),
                &number,
                choices,
                json!({"scale": "paper size", "printed_in_set": printed}),
            ),
        }
        asked.insert(number.to_ascii_uppercase());
    }
    let min = ps::rules().min_level_footprint_sq_ft;
    for (level, sheet, sq_ft) in ps::small_levels(regions, k_in) {
        if asked.contains(&sheet.to_ascii_uppercase()) {
            continue;
        }
        let what = format!(
            "{} {level}: its floor plan {sheet} covers {sq_ft:.1} sq ft, under the {min} sq ft of the smallest building",
            ps::SMALL_LEVEL_QUESTION
        );
        job.add_finding(
            stage,
            &what,
            "A level that small is a plan at the wrong scale (paper size, or a note misread), not a building: its walls, rooms and devices would be built a fraction of their size",
            4,
            vec!["Give the plan's scale as printed".into(), ps::KEEP.into()],
            None,
            false,
        );
        let mut choices = printed.clone();
        choices.push(ps::KEEP.into());
        ps::ask_always(
            job,
            stage,
            format!("{what}: what scale is {sheet} drawn at?"),
            "Checked before the build against the rules data's smallest building: give the plan's scale as printed, or keep it if the building really is that small".into(),
            &sheet,
            choices,
            json!({key::LEVEL: level, "sq_ft": (sq_ft * 10.0).round() / 10.0, "min_sq_ft": min, "printed_in_set": printed}),
        );
    }
}

/// What the job does without the plan sheets its import couldn't read (the default).
pub(super) const UNREAD_GO_ON: &str = "Go on without them";

/// The sheet regions with what the sheet-index answers say (Q6517): a sheet's `plan_view` (sheet
/// inches) is its one view on its level, a `not_built` sheet is kept out, and the architectural
/// plans of a level with no floor plan are not built (never a level built from a finish plan).
pub(crate) fn answered_regions(job: &GuidedJob, regions: Vec<SheetRegion>, sheets: &[&Value], scales: &[SheetScale]) -> Vec<SheetRegion> {
    let field = |number: &str, k: &str| -> Option<Value> {
        sheets
            .iter()
            .find(|sh| sh.get("number").and_then(Value::as_str).is_some_and(|n| n.split('/').next().unwrap_or(n).eq_ignore_ascii_case(number)))
            .and_then(|sh| sh.get(k).cloned())
    };
    let no_floor: Vec<String> = super::sheetcheck::levels_without_floor_plan(job).into_iter().map(|(l, _)| l).collect();
    let mut out: Vec<SheetRegion> = Vec::with_capacity(regions.len());
    let mut viewed: BTreeSet<String> = BTreeSet::new();
    for mut r in regions {
        if field(&r.number, "not_built").and_then(|v| v.as_bool()).unwrap_or(false) {
            r.not_built = super::sheetcheck::NOT_BUILT_ANSWER.to_string();
        }
        if r.not_built.is_empty()
            && r.discipline.eq_ignore_ascii_case("A")
            && matches!(r.kind.as_str(), "plan" | "enlarged_plan")
            && r.all_levels().iter().any(|l| no_floor.iter().any(|n| n.eq_ignore_ascii_case(l)))
        {
            r.not_built = super::sheetcheck::NO_FLOOR_PLAN.to_string();
        }
        let pv = field(&r.number, "plan_view").and_then(|v| {
            let a: Vec<f64> = v.as_array()?.iter().filter_map(Value::as_f64).collect();
            <[f64; 4]>::try_from(a).ok()
        });
        // The plan views an answer's `views` named (Q6836): one region of the sheet each, on its
        // own level (the sheet's when the view names none).
        let given: Vec<([f64; 4], Option<String>, String)> = field(&r.number, "plan_views")
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|v| {
                let a: Vec<f64> = v.get("rect")?.as_array()?.iter().filter_map(Value::as_f64).collect();
                let rect = <[f64; 4]>::try_from(a).ok()?;
                let level = v.get(key::LEVEL).and_then(Value::as_str).filter(|l| !l.is_empty()).map(str::to_string);
                let title = v.get("title").and_then(Value::as_str).unwrap_or("plan view (answer)").to_string();
                Some((rect, level, title))
            })
            .collect();
        if !given.is_empty() {
            if !viewed.insert(r.number.to_ascii_uppercase()) {
                continue;
            }
            let paper =
                scales.iter().find(|sc| sc.sheet.split('/').next().unwrap_or(&sc.sheet).eq_ignore_ascii_case(&r.number)).and_then(|sc| sc.paper);
            let k = match paper {
                Some([w, _]) if w > 0.0 => (r.rect[2] - r.rect[0]).abs() / w,
                _ => scales.iter().find(|sc| sc.sheet.eq_ignore_ascii_case(&r.number)).map_or(1.0, |sc| sc.scale),
            };
            let (x0, y0) = (r.rect[0].min(r.rect[2]), r.rect[1].min(r.rect[3]));
            // (a plan_view given beside them is one more)
            let mut views = given.clone();
            views.extend(pv.map(|p| (p, None, "plan view (answer)".to_string())));
            views.truncate(MAX_ANSWERED_VIEWS);
            for (pv, level, title) in &views {
                let mut one = r.clone();
                one.view = Some(SheetView { title: title.clone(), rect: [x0 + pv[0] * k, y0 + pv[1] * k, x0 + pv[2] * k, y0 + pv[3] * k] });
                if let Some(l) = level {
                    one.level = l.clone();
                    one.levels.clear();
                }
                out.push(one);
            }
            continue;
        }
        if let Some(pv) = pv {
            // One region of the sheet: its plan's rectangle, on the drawing.
            if !viewed.insert(r.number.to_ascii_uppercase()) {
                continue;
            }
            let paper =
                scales.iter().find(|sc| sc.sheet.split('/').next().unwrap_or(&sc.sheet).eq_ignore_ascii_case(&r.number)).and_then(|sc| sc.paper);
            let k = match paper {
                Some([w, _]) if w > 0.0 => (r.rect[2] - r.rect[0]).abs() / w,
                _ => scales.iter().find(|sc| sc.sheet.eq_ignore_ascii_case(&r.number)).map_or(1.0, |sc| sc.scale),
            };
            let (x0, y0) = (r.rect[0].min(r.rect[2]), r.rect[1].min(r.rect[3]));
            let rect = [x0 + pv[0] * k, y0 + pv[1] * k, x0 + pv[2] * k, y0 + pv[3] * k];
            if r.view.is_some() {
                // a several-view sheet: the sheet's own level (the answer's) for its one plan
                if let Some(l) = field(&r.number, key::LEVEL).and_then(|v| v.as_str().map(str::to_string)).filter(|l| !l.is_empty()) {
                    r.level = l;
                    r.levels.clear();
                }
            }
            r.view = Some(SheetView { title: "plan view (answer)".into(), rect });
        }
        out.push(r);
    }
    out
}

/// A plan's scale as its view title prints it (`SCALE: 1/16" = 1'-0"`), normalized.
pub(super) fn plan_scale(texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> Option<String> {
    let clean = |v: &str| v.to_ascii_uppercase().replace(['\u{201d}', '\u{2033}'], "\"").replace(['\u{2019}', '\u{2032}'], "'");
    // The last word of a text that is a fraction or a whole number of inches (`1/16"`, `SCALE: 3/32"`).
    let last = |v: &str| {
        v.rsplit(|c: char| c.is_whitespace() || c == ':' || c == '=').find(|w| !w.is_empty()).unwrap_or_default().trim_end_matches('"').to_string()
    };
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for t in texts.iter().take(200_000) {
        let v = clean(&t.value);
        let Some(i) = v.find("1'-0\"") else { continue };
        let head = v.get(..i).unwrap_or_default().replace('=', " ");
        let mut frac = last(head.trim());
        // Printed in pieces (`1/16"` `=` `1'-0"`): the texts just left of it on its line.
        if frac.is_empty() && t.height.is_finite() && t.height > 0.0 {
            let h = t.height;
            let mut left: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
                texts.iter().filter(|o| (o.at.y - t.at.y).abs() < 0.5 * h && o.at.x < t.at.x && t.at.x - o.at.x < 12.0 * h).collect();
            left.sort_by(|a, b| b.at.x.total_cmp(&a.at.x));
            frac = left.iter().map(|o| last(clean(&o.value).trim())).find(|w| !w.is_empty()).unwrap_or_default();
        }
        if !frac.is_empty() && frac.chars().all(|c| c.is_ascii_digit() || c == '/') && frac.chars().any(|c| c.is_ascii_digit()) {
            *counts.entry(format!("{frac}\" = 1'-0\"")).or_default() += 1;
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(k, _)| k)
}

/// Buried work (Q6148). Every sheet's notes, keynotes and legend line types are read for work
/// below the slab or in the ground, by trade, and the set is checked for an underground plan of
/// each trade. The work CADaddy can locate is built (`E-UG`, `P-UG-…`: the services from the
/// pad, the telecom conduits to their room, the EV charger's feed, the stacks' bases), each with
/// its callout; each feed whose ends are on the slab level is weighed under the slab against
/// overhead (reasons, alternative, an RFI to confirm); and a trade with buried work and no plan
/// gets its generated sheet, registered to the slab level.
/// Site loads listed at most in the site work's report.
pub(super) const MAX_SITE_RFIS: usize = 20;
/// Civil sheets read for their site lines and services, at most.
pub(super) const MAX_CIVIL_SHEETS_READ: usize = 24;

/// A sheet's views as read off the sheet alone: each view's title and region.
pub(super) type ViewsOfSheet = std::sync::Arc<Vec<(String, [f64; 4])>>;

/// Each sheet's views ([`cadaddy_mepfix::sheet_facts::view_titles`], the sheet read on its own),
/// kept for a build (Q6442): every level plan of a placer, and every placer the build makes over
/// the same drawing, reads a sheet's views once, and the sheets not read yet are read in one walk
/// of the model. A drawing changed since (its model or its blocks no longer the copy read) is
/// read afresh.
#[derive(Default)]
pub(crate) struct SheetViews {
    pub(super) memo: std::sync::Mutex<SheetViewsMemo>,
}

#[derive(Default)]
pub(super) struct SheetViewsMemo {
    /// The drawing the views were read off: its model and blocks (shared, so the copy costs a
    /// pointer per chunk and tells a changed drawing by pointers).
    pub(super) read: Option<(cadaddy_doc::EntityStore, cadaddy_doc::shared::Shared<BTreeMap<String, std::sync::Arc<cadaddy_doc::Block>>>)>,
    /// Each sheet's views by its rectangle (to the bit).
    pub(super) by_rect: std::collections::HashMap<[u64; 4], ViewsOfSheet>,
}

/// Sheets whose views a build keeps at most (a set has a few hundred).
pub(super) const MAX_SHEET_VIEWS_KEPT: usize = 4_096;

impl SheetViews {
    /// The views of each of the sheets `rects`, in their order; those not read yet are read in
    /// one walk of the model.
    pub(super) fn of(&self, d: &cadaddy_doc::Drawing, rects: &[[f64; 4]]) -> Vec<ViewsOfSheet> {
        let key = |r: &[f64; 4]| r.map(f64::to_bits);
        let Ok(mut m) = self.memo.lock() else {
            return read_sheet_views(d, rects).into_iter().map(std::sync::Arc::new).collect();
        };
        let same = m.read.as_ref().is_some_and(|(model, blocks)| d.model.unchanged_from(model) && d.blocks.same(blocks));
        if !same || m.by_rect.len() > MAX_SHEET_VIEWS_KEPT {
            m.by_rect.clear();
            m.read = Some((d.model.clone(), d.blocks.clone()));
        }
        let mut missing: Vec<[f64; 4]> = Vec::new();
        for r in rects {
            if !m.by_rect.contains_key(&key(r)) && !missing.iter().any(|q| key(q) == key(r)) {
                missing.push(*r);
            }
        }
        if !missing.is_empty() {
            for (r, v) in missing.iter().zip(read_sheet_views(d, &missing)) {
                m.by_rect.insert(key(r), std::sync::Arc::new(v));
            }
        }
        rects.iter().map(|r| m.by_rect.get(&key(r)).cloned().unwrap_or_default()).collect()
    }
}

/// The views (title, region) on each of the sheets `rects`, each sheet read on its own: one walk
/// of the model puts each object on every sheet its middle falls in (shared, not copied), then
/// each sheet's objects are read as a drawing of their own.
pub(super) fn read_sheet_views(d: &cadaddy_doc::Drawing, rects: &[[f64; 4]]) -> Vec<Vec<(String, [f64; 4])>> {
    #[cfg(test)]
    SHEET_VIEW_WALKS.with(|c| c.set(c.get() + 1));
    let inside = |r: &[f64; 4], x: f64, y: f64| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3];
    let mut on: Vec<Vec<std::sync::Arc<cadaddy_doc::Entity>>> = vec![Vec::new(); rects.len()];
    if !rects.is_empty() {
        for e in d.model.iter() {
            let b = cadaddy_doc::entity_bounds(d, e, 0);
            if b.is_empty() {
                continue;
            }
            let c = b.center();
            for (r, mine) in rects.iter().zip(on.iter_mut()) {
                if inside(r, c.x, c.y) {
                    mine.push(e.clone());
                }
            }
        }
    }
    // The drawing's tables and blocks once, its model left out: each sheet's objects go into a
    // copy of it.
    let mut bare = d.clone();
    bare.model = cadaddy_doc::EntityStore::new();
    on.into_iter()
        .map(|mine| {
            if mine.is_empty() {
                return Vec::new();
            }
            let mut sub = bare.clone();
            let mut store = cadaddy_doc::EntityStore::new();
            for e in mine {
                store.push_shared(e);
            }
            sub.model = store;
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts).into_iter().filter_map(|v| Some((v.title, v.region?))).collect()
        })
        .collect()
}

/// The regions of sheet `rect`'s plan views and of its other views (elevations, sections,
/// details, risers, diagrams, schedules: [`cadaddy_mepfix::sheet_reader::names_no_plan`]), the
/// sheet read on its own ([`SheetViews`]); each plan view with its title.
pub(super) fn own_views_titled(views: &SheetViews, d: &cadaddy_doc::Drawing, rect: &[f64; 4]) -> (Vec<([f64; 4], String)>, Vec<[f64; 4]>) {
    let (mut plans, mut others) = (Vec::new(), Vec::new());
    for v in views.of(d, std::slice::from_ref(rect)) {
        for (title, r) in v.iter() {
            if cadaddy_mepfix::sheet_reader::names_no_plan(title) { others.push(*r) } else { plans.push((*r, title.clone())) }
        }
    }
    (plans, others)
}

/// A sheet's plan views with their titles, and its other views ([`own_views_titled`]).
pub(super) type TitledViews = (Vec<([f64; 4], String)>, Vec<[f64; 4]>);

/// The ruled tables (schedules with a tag column: [`cadaddy_mepfix::equip_reader::read_tables_placed`])
/// and the blocks of linework ([`cadaddy_mepfix::sheet_facts::view_regions`], what a view title's
/// region is one of) each of the sheets `rects` draws, each sheet read on its own in one walk of
/// the model. A view is bounded by the tables (Q6892): a mechanical plan under its air device and
/// equipment schedules is the plan, never the plan and the schedules; and grown by the blocks
/// beside its title's ([`grown_views`]).
pub(super) fn sheet_tables(d: &cadaddy_doc::Drawing, rects: &[[f64; 4]]) -> Vec<(Vec<[f64; 4]>, Vec<[f64; 4]>)> {
    let inside = |r: &[f64; 4], x: f64, y: f64| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3];
    let mut on: Vec<Vec<std::sync::Arc<cadaddy_doc::Entity>>> = vec![Vec::new(); rects.len()];
    if rects.is_empty() {
        return Vec::new();
    }
    for e in d.model.iter() {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let c = b.center();
        if let Some(k) = rects.iter().position(|r| inside(r, c.x, c.y))
            && let Some(mine) = on.get_mut(k)
        {
            mine.push(e.clone());
        }
    }
    let mut bare = d.clone();
    bare.model = cadaddy_doc::EntityStore::new();
    on.into_iter()
        .map(|mine| {
            if mine.is_empty() {
                return (Vec::new(), Vec::new());
            }
            let mut sub = bare.clone();
            let mut store = cadaddy_doc::EntityStore::new();
            for e in mine {
                store.push_shared(e);
            }
            sub.model = store;
            let ok = |r: &[f64; 4]| r.iter().all(|v| v.is_finite()) && r[2] > r[0] && r[3] > r[1];
            let tables =
                cadaddy_mepfix::equip_reader::read_tables_placed(&sub, "").into_iter().map(|(_, r)| r).filter(ok).take(MAX_SHEET_TABLES).collect();
            let blocks = cadaddy_mepfix::sheet_facts::view_regions(&sub).into_iter().map(|(r, _)| r).filter(ok).take(MAX_SHEET_BLOCKS).collect();
            (tables, blocks)
        })
        .collect()
}

/// Blocks of linework a sheet's views are grown by, at most (a guard on hostile sheets).
pub(super) const MAX_SHEET_BLOCKS: usize = 2_000;

/// Each titled plan view's region of `plans` grown by the sheet's blocks of linework (`blocks`)
/// standing within `reach` of it (Q6892, Q6640: a title's region can be a row of rooms the
/// corridor parts from the next row), as long as the grown region takes in no other view's or
/// table's (`others`): the notes, legends and schedules beyond stay out. Nor does it grow into
/// a region `keeps` refuses (Q6934: one taking in most of its sheet is no view, [`sheet_cut`]; a
/// lighting plan's schedules 4' beside it, read as no table, made the plan the whole sheet and
/// it was never fitted). The blocks beside a view it stopped at are returned: they bound it as
/// a table does.
pub(super) fn grown_views(
    plans: &mut [([f64; 4], String)],
    others: &[[f64; 4]],
    blocks: &[[f64; 4]],
    reach: f64,
    keeps: &dyn Fn(&[f64; 4]) -> bool,
) -> Vec<[f64; 4]> {
    let overlap = |a: &[f64; 4], b: &[f64; 4]| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3];
    let gap = |a: &[f64; 4], b: &[f64; 4]| (a[0] - b[2]).max(b[0] - a[2]).max(0.0).hypot((a[1] - b[3]).max(b[1] - a[3]).max(0.0));
    let seeds: Vec<[f64; 4]> = plans.iter().map(|(r, _)| *r).collect();
    let mut stopped: Vec<[f64; 4]> = Vec::new();
    for (k, (rect, _)) in plans.iter_mut().enumerate() {
        let claimed: Vec<[f64; 4]> = seeds.iter().enumerate().filter(|(j, _)| *j != k).map(|(_, r)| *r).chain(others.iter().copied()).collect();
        for _ in 0..blocks.len().min(MAX_SHEET_BLOCKS) {
            let mut grew = false;
            for b in blocks {
                let joined = [rect[0].min(b[0]), rect[1].min(b[1]), rect[2].max(b[2]), rect[3].max(b[3])];
                if joined == *rect || gap(b, rect) > reach || claimed.iter().any(|c| overlap(c, &joined)) {
                    continue;
                }
                if keeps(&joined) {
                    *rect = joined;
                    grew = true;
                } else if !overlap(b, rect) && !stopped.contains(b) {
                    stopped.push(*b);
                }
            }
            if !grew {
                break;
            }
        }
    }
    // A block one view stopped at that another grew over is that view's.
    stopped.retain(|b| !plans.iter().any(|(r, _)| overlap(b, r)));
    stopped
}

/// Tables a sheet's views are bounded by, at most (a guard on hostile sheets).
pub(super) const MAX_SHEET_TABLES: usize = 64;

/// The tables of `tables` that bound a sheet's views (Q6892): those whose rectangle lies mostly
/// off every plan view's region (`plans`). A table drawn inside a plan's region (a room's
/// equipment list in a corner of the plan) is the plan's, its lines left to it.
pub(super) fn bounding_tables(plans: &[([f64; 4], String)], tables: &[[f64; 4]]) -> Vec<[f64; 4]> {
    let area = |r: &[f64; 4]| (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0);
    let common = |a: &[f64; 4], b: &[f64; 4]| area(&[a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]);
    tables.iter().filter(|t| area(t) > 0.0 && plans.iter().all(|(p, _)| common(t, p) < TABLE_IN_VIEW_SHARE * area(t))).copied().collect()
}

/// A table with at least this share of its area in a plan view's region is the view's own.
pub(super) const TABLE_IN_VIEW_SHARE: f64 = 0.5;

/// One view of a trade sheet cut into its views for fitting view by view (Q6640): the region it
/// grew from (its title's, or its block of linework), its title, whether it is a plan view, the
/// sheet's linework it holds, and whether that is most of the sheet's.
pub(super) struct SheetCut {
    pub(super) seed: [f64; 4],
    pub(super) title: Option<String>,
    pub(super) plan: bool,
    pub(super) pts: Vec<cadaddy_geom::Vec2>,
    pub(super) whole: bool,
    /// The extent of its linework (`pts`; its seed with none): where the view is drawn.
    pub(super) drawn: [f64; 4],
}

/// Sheet `i`'s views ([`SheetCut`]): each titled view (`views`: plan views with titles, and the
/// other views) holds the sheet's linework nearer its region than any other's; a title whose
/// region takes in most of the sheet is no view (it says nothing of where its view is). With no
/// titled view left, the sheet's blocks of linework, each its own points.
pub(super) fn sheet_cut(lines: &super::sheetreg::SheetLines, i: usize, views: &TitledViews) -> Vec<SheetCut> {
    let all = lines.points(i, None);
    let most = |n: usize| n as f64 >= VIEW_OF_ITS_SHEET * all.len() as f64;
    let mut seeds: Vec<([f64; 4], Option<String>, bool)> = views
        .0
        .iter()
        .map(|(r, t)| (*r, Some(t.clone()), true))
        .chain(views.1.iter().map(|r| (*r, None, false)))
        .filter(|(r, _, _)| !most(lines.count(i, Some(r))))
        .take(MAX_SHEET_CUT_VIEWS)
        .collect();
    if !seeds.iter().any(|s| s.2) {
        seeds = lines.view_blocks(i).into_iter().take(MAX_SHEET_CUT_VIEWS).map(|r| (r, None, true)).collect();
    }
    let far = |r: &[f64; 4], p: &cadaddy_geom::Vec2| (r[0] - p.x).max(p.x - r[2]).max(0.0).hypot((r[1] - p.y).max(p.y - r[3]).max(0.0));
    // A titled view's region is the linework its title's region holds (Q6892), and what stands
    // a little past it (a wing of rooms the corridor parts from the rest, its dimension
    // strings): never the notes, legends or schedules a sheet prints beyond, though they touch.
    let titled = seeds.iter().any(|s| s.1.is_some());
    let reach = VIEW_REACH_CELLS * lines.block_cell();
    // Nor what lies in the sheet's other views past its region (Q6934: a schedule beside the plan
    // it bounds, though the schedule is most of the sheet and no view to fit itself).
    let in_other = |s: &([f64; 4], Option<String>, bool), p: &cadaddy_geom::Vec2| {
        s.1.is_some() && far(&s.0, p) > 0.0 && views.1.iter().any(|r| far(r, p) <= 0.0)
    };
    let mut pts: Vec<Vec<cadaddy_geom::Vec2>> = vec![Vec::new(); seeds.len()];
    for p in &all {
        if let Some(k) = (0..seeds.len()).min_by(|a, b| far(&seeds[*a].0, p).total_cmp(&far(&seeds[*b].0, p)))
            && let Some(v) = pts.get_mut(k)
            && (!titled || seeds.get(k).is_some_and(|s| far(&s.0, p) <= reach && !in_other(s, p)))
        {
            v.push(*p);
        }
    }
    // A titled view that took most of the sheet only because nothing else on it is titled (Q6887:
    // a lighting plan whose schedules fill the rest of the sheet, the plan the one view titled,
    // took the schedules too, so it was the whole sheet and never fitted on its own) is fitted on
    // its own extent: the linework in its region's columns (schedules stand beside a plan), else
    // in its rows. Never the region alone: a title's region can be a part of its view (the row of
    // rooms over the title, a corridor apart from the next).
    let reach = VIEW_REACH_FT * 12.0 * lines.k_in();
    seeds
        .into_iter()
        .zip(pts)
        .map(|((seed, title, plan), pts)| {
            let pts = if title.is_some() && most(pts.len()) {
                let band = |lo: f64, hi: f64, v: fn(&cadaddy_geom::Vec2) -> f64| -> Vec<cadaddy_geom::Vec2> {
                    pts.iter().copied().filter(|p| v(p) >= lo - reach && v(p) <= hi + reach).collect()
                };
                let fits = |b: &Vec<cadaddy_geom::Vec2>| b.len() >= super::sheetreg::MIN_POINTS && !most(b.len());
                let columns = band(seed[0], seed[2], |p| p.x);
                if fits(&columns) {
                    columns
                } else {
                    let rows = band(seed[1], seed[3], |p| p.y);
                    if fits(&rows) { rows } else { pts }
                }
            } else {
                pts
            };
            let whole = most(pts.len());
            let b = cadaddy_geom::Bounds2::from_points(pts.iter().copied());
            let drawn = if b.is_empty() { seed } else { [b.min.x, b.min.y, b.max.x, b.max.y] };
            SheetCut { seed, title, plan, pts, whole, drawn }
        })
        .collect()
}

/// How far past its title's region's columns or rows a view's own extent reaches ([`sheet_cut`],
/// Q6887): the region is the linework over the title (each line of it whole), so a foot past it
/// is margin enough, never the schedule a few feet beside it.
pub(super) const VIEW_REACH_FT: f64 = 1.0;

/// How far past a view's linework a mark is still the view's when the view alone places it
/// (Q6887): a wall pack or a receptacle on the outside face of the plan's outer wall is, a
/// legend's list of tags or a schedule a few feet beside the plan is not.
pub(super) const VIEW_MARK_REACH_FT: f64 = 3.0;

/// Views a trade sheet is cut into at most for fitting view by view (Q6640).
pub(super) const MAX_SHEET_CUT_VIEWS: usize = 24;

/// The level codes (`1`, `M`, `R`, `B1`: [`cadaddy_mepfix::sheet_reader::detect_levels`]) a
/// level's name gives (`Level 1`, `Mezzanine`, `Roof`, or the code itself), to compare with the
/// levels a view's title names (Q6887). None for a name of no known level (`Penthouse`).
pub(super) fn level_codes(level: &str) -> BTreeSet<String> {
    let detect = cadaddy_mepfix::sheet_reader::detect_levels;
    let mut out: BTreeSet<String> = detect(level).into_iter().collect();
    out.extend(detect(&format!("{level} PLAN")));
    out.extend(detect(&format!("LEVEL {level}")));
    out.remove(TYPICAL_CODE);
    out
}

/// The levels a view's title names, its typical-floor mark left out (a typical floor is any of
/// several: it names no one level).
pub(super) fn title_levels(title: &str) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = cadaddy_mepfix::sheet_reader::detect_levels(title).into_iter().collect();
    out.remove(TYPICAL_CODE);
    out
}

/// Whether a view's title is words: a word of at least three letters (`KITCHEN EQUIPMENT PLAN`),
/// not an OCR reading of a few strokes (`1.""`, `J'-`).
fn titled_in_words(title: &str) -> bool {
    title.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w.len() >= 3)
}

/// [`cadaddy_mepfix::sheet_reader::detect_levels`]'s mark for a typical floor.
const TYPICAL_CODE: &str = "T";

/// What a trade sheet's titled plan views say of placing one of its points onto a level (Q6887).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewLevel {
    /// Nothing: every way of placing it is tried.
    Free,
    /// By the view holding it alone ([`sheet_cut`]'s view, fitted on its own extent): the sheet
    /// also draws another level's plan, so a fit of the whole sheet (its tags, frame, linework,
    /// siblings) is no fit of this level's view.
    ViewOnly,
    /// Never onto this level: it lies in a view titled for another level, or on a sheet of this
    /// level's view and another level's plan, outside this level's view.
    Never,
}

/// The view of `cut` ([`sheet_cut`]) holding `p`, by its index in `cut`: the smallest of those
/// drawn round it (each view's share of the sheet's linework; a title's region can be a part of
/// its view: a row of rooms a corridor parts from the next), else the one whose region is nearest
/// (as the linework is shared out).
pub(super) fn view_at(cut: &[SheetCut], p: [f64; 2]) -> Option<usize> {
    let far = |r: &[f64; 4]| (r[0] - p[0]).max(p[0] - r[2]).max(0.0).hypot((r[1] - p[1]).max(p[1] - r[3]).max(0.0));
    let area = |r: &[f64; 4]| ((r[2] - r[0]) * (r[3] - r[1])).abs();
    let drawn_round =
        cut.iter().enumerate().filter(|(_, v)| far(&v.drawn) <= 0.0).min_by(|a, b| area(&a.1.drawn).total_cmp(&area(&b.1.drawn))).map(|(k, _)| k);
    drawn_round.or_else(|| {
        cut.iter()
            .enumerate()
            .min_by(|a, b| far(&a.1.seed).total_cmp(&far(&b.1.seed)).then(area(&a.1.seed).total_cmp(&area(&b.1.seed))))
            .map(|(k, _)| k)
    })
}

/// [`ViewLevel`] of a point of a sheet cut into `cut` ([`sheet_cut`]) lying in its view `at`
/// ([`view_at`]; `None`: none) placed onto a level whose codes are `codes`
/// ([`level_codes`]) and whose plan's linework is `plan`. A view whose title names levels, none
/// of them this one, is another level's (a sheet may only register onto the level its title
/// names). A sheet holding a view titled for this level beside another level's plan (titled for
/// another level, or titled for none and the size of a whole floor plan, not a part of this
/// one: a kitchen equipment plan of the floor below beside the mezzanine's equipment plan) is
/// placed onto this level by that view alone, and nothing else on it is. A level of no known
/// code, or a sheet with no such views, is free.
pub(super) fn view_level(cut: &[SheetCut], at: Option<usize>, codes: &BTreeSet<String>, plan: &[cadaddy_geom::Vec2]) -> ViewLevel {
    if codes.is_empty() {
        return ViewLevel::Free;
    }
    let titled: Vec<(usize, BTreeSet<String>)> =
        cut.iter().enumerate().filter(|(_, v)| v.plan).filter_map(|(k, v)| Some((k, title_levels(v.title.as_deref()?)))).collect();
    let here = |names: &BTreeSet<String>| !names.is_disjoint(codes);
    let at = at.and_then(|k| titled.iter().find(|(j, _)| *j == k));
    if at.is_some_and(|(_, names)| !names.is_empty() && !here(names)) {
        return ViewLevel::Never;
    }
    let named_here: Vec<usize> = titled.iter().filter(|(k, n)| here(n) && cut.get(*k).is_some_and(|v| !v.whole)).map(|(k, _)| *k).collect();
    if named_here.is_empty() {
        return ViewLevel::Free;
    }
    let another_levels = titled.iter().any(|(k, names)| {
        let Some(v) = cut.get(*k) else { return false };
        if names.is_empty() {
            // Titled in words (an OCR reading of a few strokes is no title), drawn a whole floor's size.
            v.title.as_deref().is_some_and(titled_in_words) && v.pts.len() >= super::sheetreg::MIN_POINTS && !part_of_plan(&v.pts, plan)
        } else {
            !here(names)
        }
    });
    match (another_levels, at) {
        (false, _) => ViewLevel::Free,
        (true, Some((k, _))) if named_here.contains(k) => ViewLevel::ViewOnly,
        (true, _) => ViewLevel::Never,
    }
}
/// A titled view takes in the linework this many 4' cells past its region at most (8'): its
/// wings and dimension strings, never the sheet's notes and schedules beyond (Q6892).
pub(super) const VIEW_REACH_CELLS: f64 = 2.0;

/// The regions of the plan views (not elevations, sections, details, risers, diagrams,
/// schedules) on each of the sheets `rects`, each sheet read on its own ([`SheetViews`]); a sheet
/// listed twice is read once.
pub(super) fn sheet_plan_views(views: &SheetViews, d: &cadaddy_doc::Drawing, rects: &[[f64; 4]]) -> Vec<[f64; 4]> {
    let not_plan = |t: &str| {
        let u = t.to_ascii_uppercase();
        !u.contains("PLAN") && ["ELEVATION", "SECTION", "DETAIL", "RISER", "DIAGRAM", "SCHEDULE", "ISOMETRIC"].iter().any(|w| u.contains(w))
    };
    let mut seen: BTreeSet<[u64; 4]> = BTreeSet::new();
    let mut out = Vec::new();
    for (v, r) in views.of(d, rects).iter().zip(rects) {
        if seen.insert(r.map(f64::to_bits)) {
            out.extend(v.iter().filter(|(t, _)| !not_plan(t)).map(|(_, r)| *r));
        }
    }
    out
}

/// Whether linework `view` is a part of a floor next to `plan` (an enlarged view of a few
/// rooms): its longer side under half the plan's.
pub(super) fn part_of_plan(view: &[cadaddy_geom::Vec2], plan: &[cadaddy_geom::Vec2]) -> bool {
    let (v, p) = (cadaddy_geom::Bounds2::from_points(view.iter().copied()), cadaddy_geom::Bounds2::from_points(plan.iter().copied()));
    !v.is_empty() && !p.is_empty() && v.width().max(v.height()) < 0.5 * p.width().max(p.height())
}
