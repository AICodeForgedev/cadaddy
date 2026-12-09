//! BIM build: the plumbing stacks the plans letter, as risers through the storeys.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;

/// The fixtures read from tags [`rows_by_tag_prefix`] named a piece of equipment (a water heater:
/// `plumbing.equipment_fixture_words`), one per tag and level: a numbered equipment mark names one
/// unit, lettered again on each plan that shows it (the water, gas and waste plans), never one unit
/// per plan (Q6878). The first plan's are kept (that plan lettering the mark twice is two units); each
/// one left out (its handle, the kept one's, why).
pub(super) fn one_unit_per_mark(fixtures: &mut Vec<super::readers::ReadDevice>, rows: &TagPrefixRows) -> Vec<(String, String, String)> {
    let words = cadaddy_mepfix::wordrules::words("plumbing.equipment_fixture_words");
    let units: BTreeSet<&str> = rows
        .rows
        .iter()
        .filter(|r| {
            let f = r.fixture.to_ascii_uppercase();
            words.iter().any(|w| f.contains(w))
        })
        .map(|r| r.tag.as_str())
        .collect();
    if units.is_empty() {
        return Vec::new();
    }
    let mut first: BTreeMap<(String, String), (String, String)> = BTreeMap::new();
    let mut gone: Vec<(String, String, String)> = Vec::new();
    fixtures.retain(|f| {
        if !units.contains(f.tag.as_str()) {
            return true;
        }
        match first.get(&(f.tag.clone(), f.level.clone())) {
            None => {
                first.insert((f.tag.clone(), f.level.clone()), (f.handle.clone(), f.sheet.clone()));
                true
            }
            // The same plan lettering it again (two units of one mark, a tag with two leaders): kept.
            Some((_, sheet)) if sheet_key(sheet) == sheet_key(&f.sheet) => true,
            Some((kept, sheet)) => {
                gone.push((
                    f.handle.clone(),
                    kept.clone(),
                    format!("one unit with the {} tag on {sheet}: a numbered equipment mark lettered again on {}", f.tag, f.sheet),
                ));
                false
            }
        }
    });
    gone
}

/// Tags one RFI lists by name, at most.
pub(super) const MAX_RFI_TAGS: usize = 60;

/// The one RFI asking for the schedule rows of the plan tags [`rows_by_tag_prefix`] named by
/// their letters (an earlier build's is brought up to date): its id, `None` with no such tags or
/// no room in the list.
pub(super) fn prefix_rows_rfi(sp: &mut cadaddy_walk3d::BuildingSpec, rows: &TagPrefixRows) -> Option<String> {
    if rows.rows.is_empty() {
        return None;
    }
    let id = "RFI-PFX-TAGS".to_string();
    let listed: Vec<String> = rows.rows.iter().take(MAX_RFI_TAGS).map(|r| format!("{} ({})", r.tag, r.fixture.to_ascii_lowercase())).collect();
    let more = rows.rows.len().saturating_sub(MAX_RFI_TAGS);
    let sheets: BTreeSet<String> = rows.sheets.values().flatten().cloned().collect();
    let kind = cadaddy_walk3d::RfiKind::Requirement;
    let rfi = cadaddy_walk3d::Rfi {
        id: id.clone(),
        kind: Some(kind),
        severity: kind.severity(),
        sheets: sheets.iter().take(20).cloned().collect(),
        about: "plumbing fixture tags with no schedule row".to_string(),
        issue: format!(
            "The plumbing plans tag {} fixture mark(s) that no plumbing fixture schedule row was read for: {}{}.",
            rows.rows.len(),
            listed.join(", "),
            if more > 0 { format!(" and {more} more") } else { String::new() }
        ),
        assumed: format!(
            "Each tag is built as the fixture its letters name by the trade's usual abbreviations (or the plan's own note), marked inferred ({TAG_PREFIX_BASIS}); its maker, model and connection sizes come from the code's defaults until a schedule gives them."
        ),
        proposed: Some("Send the plumbing fixture schedule (or confirm each tag's fixture)".to_string()),
        topic: "plumbing fixtures: tags with no schedule row".to_string(),
        ..cadaddy_walk3d::Rfi::default()
    };
    let room = sp.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS;
    match sp.rfis.iter_mut().find(|r| r.id == id) {
        Some(old) => {
            old.issue = rfi.issue;
            old.assumed = rfi.assumed;
            old.sheets = rfi.sheets;
        }
        None if room => sp.rfis.push(rfi),
        None => return None,
    }
    Some(id)
}

/// Different marks in one column a table's key column has, at least: a plan tags a row of
/// fixtures with one mark again and again, a table lists each mark once.
pub(super) const TABLE_COLUMN_MARKS: usize = 4;

/// The fixture tags of `found` (their indexes) that are a table's key column, not tags on the
/// plan (Q6893: a rough-in table's MARK | CW | HW | WASTE | VENT printed on each plumbing plan):
/// [`TABLE_COLUMN_MARKS`] different marks or more lettered one under another on one sheet, as
/// tall as one another, their middles in line within half a letter, each within a few lines of
/// the next (a row the plans tag no fixture with leaves a gap), never one mark twice.
pub(super) fn table_key_columns(found: &[FixtureTag]) -> BTreeSet<usize> {
    let mut out: BTreeSet<usize> = BTreeSet::new();
    let middle = |f: &FixtureTag| super::fixturetags::middle(cadaddy_geom::Vec2::new(f.1[0], f.1[1]), f.2, &f.0);
    // By sheet, top to bottom.
    let mut by_sheet: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, f) in found.iter().enumerate().filter(|(_, f)| f.2.is_finite() && f.2 > 0.0 && f.1.iter().all(|v| v.is_finite())) {
        by_sheet.entry(sheet_key(&f.3)).or_default().push(i);
    }
    for list in by_sheet.values() {
        let mut used: BTreeSet<usize> = BTreeSet::new();
        for &start in list {
            if used.contains(&start) {
                continue;
            }
            let Some(first) = found.get(start) else { continue };
            let h = first.2;
            let x = middle(first).x;
            // The column down from this tag: the nearest tag below in line each time.
            let mut chain: Vec<usize> = vec![start];
            let mut at = first.1[1];
            loop {
                let next = list
                    .iter()
                    .filter_map(|&j| Some((j, found.get(j)?)))
                    .filter(|(j, f)| {
                        !chain.contains(j)
                            && (f.2 - h).abs() <= 0.15 * h
                            && (middle(f).x - x).abs() <= 0.5 * h
                            && f.1[1] < at - 0.5 * h
                            && at - f.1[1] <= 7.0 * h
                    })
                    .max_by(|a, b| a.1.1[1].total_cmp(&b.1.1[1]));
                let Some((j, f)) = next else { break };
                chain.push(j);
                at = f.1[1];
                if chain.len() > MAX_TAGS_PER_SHEET {
                    break;
                }
            }
            used.extend(chain.iter().copied());
            let marks: BTreeSet<&str> = chain.iter().filter_map(|j| found.get(*j)).map(|f| f.0.as_str()).collect();
            if chain.len() >= TABLE_COLUMN_MARKS && marks.len() == chain.len() {
                out.extend(chain);
            }
        }
    }
    out
}

/// The fixture tags of `found` with the bare marks (a number, a letter) not drawn in the legend's
/// fixture tag (`tag`: its kind of outline, about its size) left out into `left`, each with why:
/// a number in a hexagon is a plan note's, in a circle a detail's, lettered with no outline a
/// table's or a dimension's (Q6893).
pub(super) fn in_legend_tags(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    tag: &super::fixturetags::LegendTag,
    found: Vec<FixtureTag>,
    left: &mut Vec<(String, String)>,
) -> Vec<FixtureTag> {
    use super::fixturetags as ft;
    // Each sheet's pieces once, for so many sheets at most (not so many tags).
    let sheets: BTreeSet<String> = found
        .iter()
        .filter(|f| ft::is_bare_mark(&f.0))
        .map(|f| sheet_key(&f.3))
        .collect::<BTreeSet<String>>()
        .into_iter()
        .take(MAX_LEGEND_SHEETS)
        .collect();
    if sheets.is_empty() {
        return found;
    }
    let mut pieces: BTreeMap<String, ft::Pieces> = BTreeMap::new();
    for r in job_sheet_refs(job).iter().filter(|r| sheets.contains(&sheet_key(&r.number))) {
        if pieces.contains_key(&sheet_key(&r.number)) {
            continue;
        }
        let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        pieces.insert(sheet_key(&r.number), ft::Pieces::of(&sub, r.rect));
    }
    found
        .into_iter()
        .filter(|(mark, at, h, sheet, handle)| {
            if !ft::is_bare_mark(mark) {
                return true;
            }
            let Some(p) = pieces.get(&sheet_key(sheet)) else { return true };
            let o = ft::outline(ft::middle(cadaddy_geom::Vec2::new(at[0], at[1]), *h, mark), *h, p);
            if tag.takes(o.as_ref(), mark.trim().chars().count()) {
                return true;
            }
            let drawn = match &o {
                Some(o) => format!("in a {} {:.1} x {:.1} letters high", o.kind.name(), o.w, o.h),
                None => "lettered with no outline round it".to_string(),
            };
            left.push((
                handle.hex(),
                format!(
                    "the {mark} on {sheet} is {drawn}, not in the legend's plumbing fixture tag ({}): another symbol's number, not a fixture's mark",
                    tag.said()
                ),
            ));
            false
        })
        .collect()
}

/// A plumbing fixture tag as [`plumbing_fixtures_in`] finds it: its mark, where it is lettered,
/// its height, its sheet and the object it was read from.
pub(super) type FixtureTag = (String, [f64; 2], f64, String, cadaddy_doc::Handle);

/// Plumbing sheets whose objects are opened for fixture tags' leaders, at most.
pub(super) const MAX_LEADER_SHEETS: usize = 400;

/// The fixture tags with every tag drawn with leaders to two fixtures or more made one fixture
/// of its mark at each leader's end (Q6761: a `P-8` tag between two washer boxes, a leader to
/// each, is two washers). It is the drafting convention, not one set's: a tag names what its
/// leaders point at, each leader one fixture. A tag with one leader, or none, stays where it is
/// lettered: the fit carries it onto the drawn fixture beside it. Leaders are followed as
/// [`super::labelspot::Leaders`] follows a device tag's (slanted, not a wall's face, not ending on
/// other lettering), a symbol block the import made round the tag opened for its leader pieces.
pub(super) fn fixtures_on_leaders(d: &cadaddy_doc::Drawing, spans: &[(&str, u64, u64)], found: Vec<FixtureTag>) -> Vec<FixtureTag> {
    use cadaddy_mepfix::sheet_facts::TextItem;
    let sheets: BTreeSet<&str> = found.iter().map(|f| f.3.as_str()).take(MAX_LEADER_SHEETS).collect();
    if sheets.is_empty() {
        return found;
    }
    let drawn = super::labelspot::drawn_copies(d);
    // Each sheet's leader pieces and lettering, in one pass over the model.
    let mut pieces: BTreeMap<&str, Vec<cadaddy_doc::EntityKind>> = BTreeMap::new();
    let mut lettering: BTreeMap<&str, Vec<TextItem>> = BTreeMap::new();
    for e in d.model.iter() {
        let Some((sheet, _, _)) = spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&e.handle.0)) else { continue };
        if !sheets.contains(sheet) {
            continue;
        }
        let item = match &e.kind {
            cadaddy_doc::EntityKind::Text(t) => Some((t.value.clone(), t.insert, t.height, t.rotation)),
            cadaddy_doc::EntityKind::MText(t) => Some((t.contents.clone(), t.insert, t.height, t.rotation)),
            _ => None,
        };
        match item {
            Some((value, at, height, rotation)) => {
                if !value.trim().is_empty() && at.is_finite() && height.is_finite() && height > 0.0 {
                    let rotation = if rotation.is_finite() { rotation } else { 0.0 };
                    lettering.entry(sheet).or_default().push(TextItem { value, at: at.xy(), height, rotation });
                }
            }
            None => super::labelspot::leader_pieces(d, e, &drawn, pieces.entry(sheet).or_default()),
        }
    }
    let mut out: Vec<FixtureTag> = Vec::with_capacity(found.len());
    let mut leaders: BTreeMap<&str, super::labelspot::Leaders> = BTreeMap::new();
    for f in &found {
        let (tag, at, h, sheet, _) = f;
        let label = TextItem { value: tag.clone(), at: cadaddy_geom::Vec2::new(at[0], at[1]), height: *h, rotation: 0.0 };
        let ls = leaders.entry(sheet.as_str()).or_insert_with(|| {
            let page: Vec<&TextItem> = lettering.get(sheet.as_str()).into_iter().flatten().collect();
            super::labelspot::Leaders::of(pieces.get(sheet.as_str()).into_iter().flatten(), 4.0 * h.max(1e-6)).with_lettering(&page)
        });
        let ends = ls.leader_ends(&label, &[]);
        if ends.len() < 2 || out.len().saturating_add(ends.len()) > MAX_FIXTURES {
            out.push(f.clone());
            continue;
        }
        out.extend(ends.into_iter().map(|p| (tag.clone(), [p.x, p.y], *h, sheet.clone(), f.4)));
    }
    out
}

/// The plumbing fixtures of `devices` tagged with a bare number (a numbered schedule's) that the
/// fit left at their tags (`fits`: no fixture of their row's family drawn within reach) on a
/// level where the fit did put others onto drawn fixtures, so the plans there draw them: a bare
/// number with no fixture beside it is a note's number (a keynote's, a detail's), never a
/// fixture's tag (Q6705). Their indexes in `devices`, each with why.
pub(super) fn numbered_marks_off_fixtures(
    devices: &[super::readers::ReadDevice],
    fits: &[super::fixturefit::Fit],
    reach_ft: f64,
) -> Vec<(usize, String)> {
    let drawn_levels: BTreeSet<&str> = fits.iter().filter(|f| f.provenance == "drawn").map(|f| f.level.as_str()).collect();
    let near = |a: &[f64; 2], b: &[f64; 2]| (a[0] - b[0]).abs() <= 1e-6 && (a[1] - b[1]).abs() <= 1e-6;
    devices
        .iter()
        .enumerate()
        .filter(|(_, dv)| dv.kind == Kind::PlumbingFixtureWords && cadaddy_mepfix::fixture_schedule::is_numbered_tag(&dv.tag))
        .filter_map(|(i, dv)| {
            let fit = fits.iter().find(|f| f.handle.eq_ignore_ascii_case(&dv.handle) && near(&f.at, &dv.at))?;
            (fit.provenance != "drawn" && drawn_levels.contains(fit.level.as_str())).then(|| {
                (
                    i,
                    format!(
                        "the bare number {} on {} has no {} drawn within {reach_ft} ft where the plans of its level draw the fixtures: a note's number, not a fixture's tag",
                        dv.tag, dv.sheet, fit.family
                    ),
                )
            })
        })
        .collect()
}

/// The stacks and risers the plumbing plans letter (`3" WASTE` over `STACK VENT`, `2" VENT
/// STACK`, `4" SAN UP`, `2" CW UP`: [`super::plumbing::stack_tag`]): each where its leader ends,
/// as an item of kind `plumbing stack` (tag: its size and words, leg: its system), placed and laid
/// into the rooms like the fixtures.
pub(super) fn plumbing_stacks(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<super::readers::ReadDevice> {
    let plumbing = plumbing_sheets(job);
    let spans: Vec<(&str, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| plumbing.contains(&sheet_key(&sp.sheet))).map(|sp| (sp.sheet.as_str(), sp.lo, sp.hi)).collect();
    let sheet_of = |h: u64| spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&h)).map(|(s, _, _)| *s);
    let mut texts: Vec<(String, cadaddy_geom::Vec2, f64, &str)> = Vec::new();
    let mut segs: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2, &str)> = Vec::new();
    // For the keynoted risers: each sheet's lettering as the keynote lists are read off it, its
    // small round shapes (a riser's symbol, a keynote's bubble: middle, radius), the ends of its
    // open lines (a leader's) and every point drawn (what touches a riser's symbol).
    let mut items: BTreeMap<&str, Vec<cadaddy_mepfix::sheet_facts::TextItem>> = BTreeMap::new();
    let mut rounds: Vec<(cadaddy_geom::Vec2, f64, &str, u64)> = Vec::new();
    let mut open_ends: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2, &str)> = Vec::new();
    let mut drawn: Vec<(cadaddy_geom::Vec2, &str, u64)> = Vec::new();
    for e in d.model.iter() {
        let Some(sheet) = sheet_of(e.handle.0) else { continue };
        match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if t.height.is_finite() && t.height > 0.0 && t.insert.is_finite() && texts.len() < MAX_FIXTURES => {
                texts.push((t.value.trim().to_ascii_uppercase(), t.insert.xy(), t.height, sheet));
                items.entry(sheet).or_default().push(cadaddy_mepfix::sheet_facts::TextItem {
                    value: t.value.trim().to_string(),
                    at: t.insert.xy(),
                    height: t.height,
                    rotation: if t.rotation.is_finite() { t.rotation } else { 0.0 },
                });
            }
            cadaddy_doc::EntityKind::Line(l) if segs.len() < MAX_LEADER_PIECES => {
                segs.push((l.a.xy(), l.b.xy(), sheet));
                open_ends.push((l.a.xy(), l.b.xy(), sheet));
                drawn.extend([(l.a.xy(), sheet, e.handle.0), (l.b.xy(), sheet, e.handle.0)]);
            }
            cadaddy_doc::EntityKind::LwPolyline(pl) if segs.len() < MAX_LEADER_PIECES => {
                if !pl.closed && pl.vertices.len() <= 8 {
                    segs.extend(pl.vertices.windows(2).filter_map(|w| Some((w.first()?.p, w.get(1)?.p, sheet))));
                    if let (Some(a), Some(b)) = (pl.vertices.first(), pl.vertices.last()) {
                        open_ends.push((a.p, b.p, sheet));
                    }
                }
                let pts: Vec<cadaddy_geom::Vec2> = pl.vertices.iter().take(MAX_ROUND_VERTICES).map(|v| v.p).collect();
                if pl.closed
                    && let Some((c, r)) = round_shape(&pts)
                {
                    rounds.push((c, r, sheet, e.handle.0));
                }
                drawn.extend(pts.into_iter().map(|p| (p, sheet, e.handle.0)));
            }
            cadaddy_doc::EntityKind::Circle(c) if c.radius.is_finite() && c.radius > 0.0 && c.center.is_finite() => {
                rounds.push((c.center.xy(), c.radius, sheet, e.handle.0));
            }
            _ => {}
        }
    }
    // The plumbing keynote lists (`PLUMBING KEY NOTES`): a riser's note's words are lettered
    // there, not where the riser is, and no label of the plan reads them as one.
    let lists: BTreeMap<&str, Vec<super::keynotes::List>> = items
        .iter()
        .map(|(sheet, t)| (*sheet, super::keynotes::lists_under(t, super::keynotes::keynote_heading)))
        .filter(|(_, l)| !l.is_empty())
        .collect();
    let in_list = |sheet: &str, p: cadaddy_geom::Vec2| {
        lists.get(sheet).is_some_and(|ls| ls.iter().any(|l| p.x >= l.area[0] && p.x <= l.area[2] && p.y >= l.area[1] && p.y <= l.area[3]))
    };
    texts.retain(|(_, at, _, sheet)| !in_list(sheet, *at));
    // `3"`, `1 1/2"`, `4"` at the start: the pipe size.
    let size_of = |t: &str| -> Option<f64> {
        let (num, _) = t.split_once('"')?;
        let num = num.trim().replace('-', " ");
        let mut total = 0.0;
        for part in num.split_whitespace().take(2) {
            total += match part.split_once('/') {
                Some((a, b)) => a.parse::<f64>().ok()? / b.parse::<f64>().ok().filter(|b| *b > 0.0)?,
                None => part.parse::<f64>().ok()?,
            };
        }
        (total > 0.0 && total <= 12.0).then_some(total)
    };
    let mut out = Vec::new();
    for (value, at, h, sheet) in &texts {
        let Some(size) = size_of(value) else { continue };
        // Its second line (`STACK VENT` under `3" WASTE`).
        let under = texts.iter().find(|(v, p, _, s2)| {
            s2 == sheet && v.starts_with("STACK") && (p.x - at.x).abs() <= 2.0 * h && at.y - p.y > 0.0 && at.y - p.y <= 2.2 * h
        });
        let label = match under {
            Some((v, ..)) => format!("{value} {v}"),
            None => value.clone(),
        };
        // A size, its line and its direction (`3" WASTE` over `STACK VENT`, `4" SAN UP`, `2" CW UP`).
        let Some(tag) = super::plumbing::stack_tag(&label) else { continue };
        let width = 0.8 * h * label.chars().count().min(24) as f64;
        let lo = cadaddy_geom::Vec2::new(at.x - 1.5 * h, under.map_or(at.y, |u| u.1.y) - 1.5 * h);
        let hi = cadaddy_geom::Vec2::new(at.x + width + 1.5 * h, at.y + 2.5 * h);
        let near = |p: cadaddy_geom::Vec2| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y;
        // Its leader: a straight piece from the label out, to its far end.
        let Some(end) = segs
            .iter()
            .filter(|(_, _, s2)| s2 == sheet)
            .filter_map(|(a, b, _)| match (near(*a), near(*b)) {
                (true, false) => Some(*b),
                (false, true) => Some(*a),
                _ => None,
            })
            .max_by(|p, q| p.dist(*at).total_cmp(&q.dist(*at)))
            .filter(|e| e.dist(*at) <= 40.0 * h)
        else {
            continue;
        };
        let system = tag.system;
        out.push(super::readers::ReadDevice {
            tag: format!("{label} ({size}\")"),
            at: [end.x, end.y],
            sheet: (*sheet).to_string(),
            level: job.level_at([end.x, end.y]).map_or_else(String::new, |r| r.level.clone()),
            kind: "plumbing stack".into(),
            leg: system,
            ..Default::default()
        });
        if out.len() >= MAX_FIXTURES {
            break;
        }
    }
    // The risers a keynote calls for (`3" HOT WATER RISER UP TO THE 5TH FLOOR CEILING`): at the riser
    // symbol its tag marks on the plan.
    for (sheet, ls) in &lists {
        let Some(sheet_items) = items.get(sheet) else { continue };
        for list in ls {
            for note in &list.notes {
                let Some(tag) = super::plumbing::stack_tag(&note.text) else { continue };
                for at in keynote_bubbles(sheet_items, &rounds, sheet, list, &note.number) {
                    let Some(symbol) = riser_symbol(at, list.number_h, sheet, &rounds, &open_ends, &drawn, sheet_items) else { continue };
                    // A label of the plan already standing the riser there.
                    if out.iter().any(|o| o.sheet == *sheet && o.leg == tag.system && (o.at[0] - symbol.x).hypot(o.at[1] - symbol.y) <= list.number_h)
                    {
                        continue;
                    }
                    out.push(super::readers::ReadDevice {
                        tag: format!("{} ({}\")", note.text.trim().trim_end_matches('.').to_ascii_uppercase(), tag.size_in),
                        at: [symbol.x, symbol.y],
                        sheet: (*sheet).to_string(),
                        level: job.level_at([symbol.x, symbol.y]).map_or_else(String::new, |r| r.level.clone()),
                        kind: "plumbing stack".into(),
                        leg: tag.system.clone(),
                        ..Default::default()
                    });
                    if out.len() >= MAX_FIXTURES {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Vertices of a closed outline looked at for a round shape, at most.
pub(super) const MAX_ROUND_VERTICES: usize = 400;

/// A closed outline that is a circle drawn as a polygon (a symbol's: a riser's, a keynote's
/// bubble): six vertices or more, every one about as far from their middle. Its middle and radius.
pub(super) fn round_shape(pts: &[cadaddy_geom::Vec2]) -> Option<(cadaddy_geom::Vec2, f64)> {
    if pts.len() < 6 || pts.iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
        return None;
    }
    let n = pts.len() as f64;
    let c = pts.iter().fold(cadaddy_geom::Vec2::ZERO, |a, p| a + *p) * (1.0 / n);
    let (lo, hi) = pts.iter().map(|p| p.dist(c)).fold((f64::INFINITY, 0.0f64), |(lo, hi), r| (lo.min(r), hi.max(r)));
    (lo > 1e-9 && hi <= 1.25 * lo).then_some((c, (lo + hi) / 2.0))
}

/// Where a keynote's number is tagged on its sheet in a bubble (a round shape about its middle,
/// one to three of its heights across each way, no other lettering in it): the bubble's middle.
/// Not the list's own number, nor a callout's (a sheet number under it in the bubble).
pub(super) fn keynote_bubbles(
    items: &[cadaddy_mepfix::sheet_facts::TextItem],
    rounds: &[(cadaddy_geom::Vec2, f64, &str, u64)],
    sheet: &str,
    list: &super::keynotes::List,
    number: &str,
) -> Vec<cadaddy_geom::Vec2> {
    let [ax0, ay0, ax1, ay1] = list.area;
    let mut out: Vec<cadaddy_geom::Vec2> = Vec::new();
    for t in items.iter().filter(|t| t.rotation.abs() < 0.05 && t.value.trim() == number) {
        let h = t.height;
        if !(h >= 0.6 * list.number_h && h <= 1.6 * list.number_h) || (t.at.x >= ax0 && t.at.x <= ax1 && t.at.y >= ay0 && t.at.y <= ay1) {
            continue;
        }
        let mid = cadaddy_geom::Vec2::new(t.at.x + 0.3 * h * number.len() as f64, t.at.y + 0.5 * h);
        let Some(&(c, r, ..)) = rounds.iter().find(|(c, r, s, _)| *s == sheet && c.dist(mid) <= 0.7 * h && *r >= 0.8 * h && *r <= 2.5 * h) else {
            continue;
        };
        // Its own number alone in it.
        if items.iter().any(|o| o.at.dist(c) < r && o.value.trim() != number && o.value.trim().chars().any(|ch| ch.is_ascii_alphanumeric())) {
            continue;
        }
        if !out.iter().any(|o| o.dist(c) < r) {
            out.push(c);
        }
    }
    out
}

/// How far from its keynote's bubble (the bubble's number heights) a riser's symbol may be.
pub(super) const RISER_SYMBOL_REACH: f64 = 20.0;

/// The riser symbol a keynote's bubble at `at` marks: a small round shape (under half the number's
/// height `h` in radius) that something drawn touches (the pipe that turns up or down in it),
/// within reach of the bubble: the one a leader from the lettering beside the bubble points at,
/// else the nearest. Its middle.
pub(super) fn riser_symbol(
    at: cadaddy_geom::Vec2,
    h: f64,
    sheet: &str,
    rounds: &[(cadaddy_geom::Vec2, f64, &str, u64)],
    open_ends: &[(cadaddy_geom::Vec2, cadaddy_geom::Vec2, &str)],
    drawn: &[(cadaddy_geom::Vec2, &str, u64)],
    items: &[cadaddy_mepfix::sheet_facts::TextItem],
) -> Option<cadaddy_geom::Vec2> {
    if !(h.is_finite() && h > 0.0) {
        return None;
    }
    let reach = RISER_SYMBOL_REACH * h;
    // The lettering beside the bubble (its label: `3" HW`), and the leaders from it.
    let label: Vec<cadaddy_geom::Vec2> = items.iter().filter(|t| t.at.dist(at) <= 4.0 * h).map(|t| t.at).collect();
    let near_label = |p: cadaddy_geom::Vec2| p.dist(at) <= 10.0 * h || label.iter().any(|l| l.dist(p) <= 12.0 * h);
    let tips: Vec<cadaddy_geom::Vec2> = open_ends
        .iter()
        .filter(|(_, _, s)| *s == sheet)
        .filter_map(|(a, b, _)| match (near_label(*a), near_label(*b)) {
            (true, false) => Some(*b),
            (false, true) => Some(*a),
            _ => None,
        })
        .collect();
    rounds
        .iter()
        .filter(|(c, r, s, _)| *s == sheet && *r <= 0.5 * h && *r >= 0.02 * h && c.dist(at) <= reach)
        .filter(|(c, r, _, me)| drawn.iter().any(|(p, s, k)| *s == sheet && k != me && (p.dist(*c) - *r).abs() <= 0.3 * h))
        // Nothing lettered in it (an outlet's or a fixture's mark).
        .filter(|(c, r, ..)| !items.iter().any(|t| t.height >= 0.3 * h && t.at.dist(*c) <= *r))
        .map(|(c, r, ..)| {
            let pointed = tips.iter().any(|t| t.dist(*c) <= *r + h);
            (*c, if pointed { 0u8 } else { 1u8 }, c.dist(at))
        })
        .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
        .map(|(c, ..)| c)
}

/// The breaker labels the electrical plans letter for the feeders to a typical panel (`SB2-5`
/// in a unit: the breaker feeding that unit's stack; `breakers`: [`super::gearbuild::typical_breakers`]),
/// each where it is lettered on its sheet, as an item of kind `feeder label` (tag: the label),
/// to be placed as the devices are (Q6436).
pub(super) fn feeder_label_marks(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    breakers: &BTreeMap<(String, u32), String>,
) -> Vec<super::readers::ReadDevice> {
    let e = |k: &str| cadaddy_mepfix::sheet_facts::discipline_of(k).eq_ignore_ascii_case("E");
    let spans: Vec<(&str, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| e(&sheet_key(&sp.sheet))).map(|sp| (sp.sheet.as_str(), sp.lo, sp.hi)).collect();
    if spans.is_empty() || breakers.is_empty() {
        return Vec::new();
    }
    let sheet_of = |h: u64| spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&h)).map(|(s, _, _)| *s);
    let mut out: Vec<super::readers::ReadDevice> = Vec::new();
    for ent in d.model.iter() {
        let Some(sheet) = sheet_of(ent.handle.0) else { continue };
        let (value, at, h, aligned) = match &ent.kind {
            cadaddy_doc::EntityKind::Text(t) => (t.value.trim(), t.align_pt.unwrap_or(t.insert).xy(), t.height, t.align_pt.is_some()),
            cadaddy_doc::EntityKind::MText(t) => (t.contents.trim(), t.insert.xy(), t.height, false),
            _ => continue,
        };
        if !(h.is_finite() && h > 0.0 && at.x.is_finite() && at.y.is_finite()) {
            continue;
        }
        let Some(key) = super::gearbuild::breaker_label(value) else { continue };
        if !breakers.contains_key(&key) {
            continue;
        }
        // Its middle (an unaligned text's insert is its lower left corner).
        let mid = if aligned { at } else { cadaddy_geom::Vec2::new(at.x + 0.3 * h * value.chars().count() as f64, at.y + 0.5 * h) };
        if out.iter().any(|o| o.sheet == sheet && o.tag.eq_ignore_ascii_case(value) && (o.at[0] - mid.x).hypot(o.at[1] - mid.y) < h) {
            continue;
        }
        out.push(super::readers::ReadDevice {
            tag: value.to_ascii_uppercase(),
            at: [mid.x, mid.y],
            sheet: sheet.to_string(),
            level: job.level_at([mid.x, mid.y]).map_or_else(String::new, |r| r.level.clone()),
            kind: "feeder label".into(),
            ..Default::default()
        });
        if out.len() >= MAX_FIXTURES {
            break;
        }
    }
    out
}

/// The stacks ([`plumbing_stacks`]), placed, as risers through their storey: the system (a
/// sanitary one made when the spec has none) and size their label gives. How many.
pub(super) fn stacks_as_risers(sp: &mut cadaddy_walk3d::BuildingSpec, stacks: &[super::readers::ReadDevice]) -> usize {
    if stacks.iter().any(|st| st.leg == "SAN")
        && !sp.mep.systems.iter().any(|y| y.name == "SAN")
        && let Ok(sys) = serde_json::from_value(
            json!({"name": "SAN", key::KIND: "pipe", "layer": "P-SAN", "size_in": [3.0, 0.0], "bottom_ft": 0.0, "color_index": 30, "show": true}),
        )
    {
        sp.mep.systems.push(sys);
    }
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // A riser lettered as arriving from another floor goes last: the riser from that floor, its
    // own note's, may stand by then.
    let arrives =
        |st: &&super::readers::ReadDevice| super::plumbing::stack_tag(&st.tag).is_some_and(|t| t.from_floor.is_some() && t.to_floors.is_empty());
    let (late, early): (Vec<&super::readers::ReadDevice>, Vec<&super::readers::ReadDevice>) = stacks.iter().partition(arrives);
    // (The storeys looked up while the runs change.)
    let levels: Vec<cadaddy_walk3d::Level> = sp.levels.clone();
    let mut n = 0usize;
    for st in early.into_iter().chain(late) {
        let Some(lv) = sp
            .level_matching(&st.level)
            .and_then(|i| levels.get(i))
            .or_else(|| levels.iter().find(|l| !digits(&st.level).is_empty() && digits(&l.name) == digits(&st.level)))
        else {
            continue;
        };
        let (name, top, elevation) = (lv.name.clone(), lv.height_ft, lv.elevation_ft);
        let here_anchor = level_anchor(lv);
        if !(sp.mep.systems.iter().any(|y| y.name == st.leg) && top.is_finite() && top > 0.0) {
            continue;
        }
        let size = st.tag.rsplit_once('(').and_then(|(_, r)| r.trim_end_matches(')').trim_end_matches('"').parse::<f64>().ok()).unwrap_or(3.0);
        let tag = super::plumbing::stack_tag(&st.tag);
        // The storeys (plans of their own) by the floor number their names give.
        let named = |k: u32| {
            levels.iter().filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite()).find(|l| super::plumbing::storey_number(&l.name) == Some(k))
        };
        // Where a storey's water runs: over its ceiling.
        let ceiling_of = |l: &cadaddy_walk3d::Level| {
            if l.ceiling_ft.is_finite() && l.ceiling_ft > 0.0 && l.ceiling_ft < l.height_ft { l.ceiling_ft } else { l.height_ft }
        };
        // A tag that says down (`DN`) is a riser down to the storey below; else up through its own.
        let below = levels
            .iter()
            .filter(|l| l.sheet.is_none() && l.elevation_ft.is_finite() && l.elevation_ft < elevation)
            .map(|l| elevation - l.elevation_ft)
            .fold(f64::INFINITY, f64::min);
        // The main it turns up or down from on its storey: a pipe of its system ending at it.
        // A riser a note sends to other floors stands where that main is drawn into its symbol
        // (the two are one sheet's: a registration of the symbol off the pipe's is not the riser's).
        let names_floors = tag.as_ref().is_some_and(|t| !t.to_floors.is_empty() || t.from_floor.is_some());
        let main_end = sp
            .mep
            .runs
            .iter()
            .filter(|r| r.level == name && r.system == st.leg && r.top_ft.is_none() && r.points.len() >= 2)
            // A main, not a scrap (a fitting's or a label's few inches read as pipe).
            .filter(|r| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() >= RISER_MAIN_MIN_FT * upf)
            .flat_map(|r| {
                let first = r.points.first().map(|p| (*p, r.bottoms_ft.first().copied().unwrap_or(0.0)));
                let last = r.points.last().map(|p| (*p, r.bottoms_ft.last().copied().unwrap_or(0.0)));
                [first, last].into_iter().flatten()
            })
            .map(|(p, b)| ((p[0] - st.at[0]).hypot(p[1] - st.at[1]), p, b))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let snap = if names_floors { RISER_SNAP_FT } else { RISER_MAIN_REACH_FT } * upf;
        let main_end = main_end.filter(|(d, ..)| *d <= snap);
        let at = match main_end {
            Some((_, p, _)) if names_floors => p,
            _ => st.at,
        };
        let main_height = main_end.map(|(.., b)| b).filter(|b| b.is_finite() && *b >= 0.0 && *b < top);
        let snapped = if at == st.at { String::new() } else { format!(", at the end of the {} main drawn into its symbol", st.leg) };
        let (bottom, top, how, noted) = match &tag {
            // Arriving from a floor below (`UP FROM THE 2ND FLOOR`): that floor's riser,
            // standing here at this plan's symbol; else a riser up from that floor's ceiling.
            Some(t) if !t.down && t.to_floors.is_empty() && t.from_floor.is_some() => {
                let Some(from) = t.from_floor.and_then(named).filter(|f| f.elevation_ft < elevation - 1.0) else { continue };
                let (from_name, from_elev, from_ceiling, from_anchor) = (from.name.clone(), from.elevation_ft, ceiling_of(from), level_anchor(from));
                let here = cadaddy_geom::Vec2::new(at[0], at[1]) - here_anchor;
                let rising = sp
                    .mep
                    .runs
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.level == from_name && r.system == st.leg && r.points.len() == 1)
                    .filter(|(_, r)| r.top_ft.is_some_and(|t| from_elev + t >= elevation - 0.5))
                    .filter_map(|(i, r)| {
                        let p = r.points.first()?;
                        Some((i, (cadaddy_geom::Vec2::new(p[0], p[1]) - from_anchor).dist(here)))
                    })
                    .filter(|(_, d)| *d <= RISER_FROM_REACH_FT * upf)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i);
                if let Some(r) = rising.and_then(|i| sp.mep.runs.get_mut(i)) {
                    r.storey_points.insert(name.clone(), at);
                    continue;
                }
                (
                    from_elev - elevation + from_ceiling,
                    ceiling_of(lv),
                    format!("riser up from the {from_name} ceiling, as its note says ({}){snapped}", st.sheet),
                    true,
                )
            }
            // Up to the floors it names (`UP TO 5TH AND 6TH`): to the highest one's ceiling.
            Some(t) if !t.down && !t.to_floors.is_empty() => {
                match t
                    .to_floors
                    .iter()
                    .filter_map(|k| named(*k))
                    .filter(|l| l.elevation_ft > elevation + 1.0)
                    .max_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
                {
                    Some(l) => (
                        main_height.unwrap_or(0.0),
                        l.elevation_ft - elevation + ceiling_of(l),
                        format!("riser up to the {} ceiling, as its note says ({}){snapped}", l.name, st.sheet),
                        true,
                    ),
                    None => (0.0, top, "stack through the storey".to_string(), false),
                }
            }
            // Down to the floor it names: to that floor's ceiling.
            Some(t) if t.down && !t.to_floors.is_empty() => {
                match t
                    .to_floors
                    .iter()
                    .filter_map(|k| named(*k))
                    .filter(|l| l.elevation_ft < elevation - 1.0)
                    .min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft))
                {
                    Some(l) => (
                        l.elevation_ft - elevation + ceiling_of(l),
                        main_height.unwrap_or(0.0).max(0.0),
                        format!("riser down to the {} ceiling, as its note says ({}){snapped}", l.name, st.sheet),
                        true,
                    ),
                    None if below.is_finite() && below > 0.0 => (-below, 0.0, "riser down to the storey below".to_string(), false),
                    None => (0.0, top, "stack through the storey".to_string(), false),
                }
            }
            Some(t) if t.down && below.is_finite() && below > 0.0 => (-below, 0.0, "riser down to the storey below".to_string(), false),
            _ => (0.0, top, "stack through the storey".to_string(), false),
        };
        if !(top.is_finite() && bottom.is_finite() && top > bottom) {
            continue;
        }
        let Ok(mut run) = serde_json::from_value::<cadaddy_walk3d::MepRun>(json!({
            key::SYSTEM: st.leg, key::LEVEL: name, "points": [at], "size_in": [size, 0.0], "bottoms_ft": [bottom], "top_ft": top,
            "height_source": how, "size_source": "tag", "source_sheet": st.sheet,
        })) else {
            continue;
        };
        // The plan draws the stack as a point and letters its size: how far it goes is drawn
        // only where its note names the floors. Else its length is the build's, inferred with
        // its reason, never counted as pipe the plans draw (Q6981).
        if !noted {
            let lettered = format!("{size}\" {} lettered at a point on {} ({how})", st.leg, st.sheet);
            super::super::provenance::set_run(
                &mut run,
                cadaddy_walk3d::Made::Inferred,
                super::super::provenance::rule(STACK_RULE).basis_for(&lettered),
            );
        }
        sp.mep.runs.push(run);
        n += 1;
    }
    n
}

/// The rules data's rule for the height of a stack a plan letters at a point
/// (`tradepractice.json`).
pub(super) const STACK_RULE: &str = "P-STACK-HEIGHT";
/// How far (feet) from a riser the main it turns up or down from may end.
pub(super) const RISER_MAIN_REACH_FT: f64 = 3.0;
/// How far (feet) from the symbol a riser a note sends to other floors is placed at the main of
/// its system drawn into it (where the symbol and the pipe are registered apart).
pub(super) const RISER_SNAP_FT: f64 = 5.0;
/// The shortest run (feet) a riser is placed at the end of: a main, not a scrap.
pub(super) const RISER_MAIN_MIN_FT: f64 = 4.0;
/// How far apart (feet, on their plans) a riser lettered as arriving from a floor and that
/// floor's riser up may stand and be one riser.
pub(super) const RISER_FROM_REACH_FT: f64 = 10.0;
