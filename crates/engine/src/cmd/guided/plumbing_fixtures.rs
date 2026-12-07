//! BIM build: the plumbing fixtures: the schedule read (or off a picture), the fixtures the plans tag, the tag rows by prefix.

use super::*;

/// The finding on the storeys whose plans draw water or sanitary pipe and that got no plumbing
/// fixture (`fixtureless_levels` of [`super::plumbing::connect`]'s report): pipe that serves
/// fixtures and none built is a gap the job says, never a quiet zero. `read` says what the job
/// found to build fixtures from (the schedule, the plans' tags).
pub(super) fn fixtureless_finding(job: &mut GuidedJob, report: &Value, read: &str) {
    let Some(levels) = report.get("fixtureless_levels").and_then(Value::as_object).filter(|m| !m.is_empty()) else { return };
    let fixtures = report.get("fixture_elements").and_then(Value::as_u64).unwrap_or(0);
    let per: Vec<String> = levels
        .iter()
        .take(MAX_FIXTURELESS_LISTED)
        .map(|(level, by)| {
            let systems: Vec<String> =
                by.as_object().into_iter().flatten().map(|(sys, ft)| format!("{sys} {:.0} ft", ft.as_f64().unwrap_or(0.0))).collect();
            format!("{} ({})", if level.is_empty() { "no level" } else { level }, systems.join(", "))
        })
        .collect();
    let more = levels.len().saturating_sub(MAX_FIXTURELESS_LISTED);
    let title = if fixtures == 0 {
        format!("No plumbing fixtures built beside drawn water and sanitary pipe on {} levels", levels.len())
    } else {
        format!("{} levels with drawn water or sanitary pipe have no plumbing fixture", levels.len())
    };
    progress_line(&format!("  levels with drawn water or sanitary pipe and no plumbing fixture: {}", per.join("; ")));
    job.add_finding(
        StageName::BimBuild,
        &title,
        &format!(
            "Drawn pipe that serves fixtures, with no fixture on its level: {}{}. Plumbing fixtures in the model: {fixtures}; {read}",
            per.join("; "),
            if more > 0 { format!(" and {more} more") } else { String::new() }
        ),
        if fixtures == 0 { 3 } else { 2 },
        vec![
            "Check that the plumbing fixture schedule was read (its sheet and title) and that the plumbing plans' fixture tags match its marks"
                .into(),
            "Where the plumbing plans tag no fixtures, place them from the architectural plans' fixture symbols".into(),
        ],
        None,
        false,
    );
}

/// The job's plumbing sheets (their numbers, upper case, as [`sheet_key`] gives them): the
/// sheets numbered as plumbing ones, the ones classify gave the plumbing discipline, and the ones
/// whose title names the plumbing trade (`sheets.title_discipline`): a plumbing plan whose
/// number was read as another trade's, or that carries no trade letter, is still a plumbing plan.
pub(super) fn plumbing_sheets(job: &GuidedJob) -> BTreeSet<String> {
    let p = |d: &str| d.eq_ignore_ascii_case("P");
    let mut out: BTreeSet<String> =
        job.sheet_spans.iter().map(|sp| sheet_key(&sp.sheet)).filter(|k| p(&cadaddy_mepfix::sheet_facts::discipline_of(k))).collect();
    for c in job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).into_iter().flatten() {
        let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
        let number = sheet_key(text("number"));
        if !number.is_empty() && (p(text("discipline")) || infer_discipline_from_title(text("title")).is_some_and(p)) {
            out.insert(number);
        }
    }
    out.extend(job.sheet_regions.iter().filter(|r| p(&r.discipline)).map(|r| sheet_key(&r.number)));
    out
}

/// The sheets plumbing fixture tags are read on (Q6893): the plumbing sheets ([`plumbing_sheets`])
/// save the architectural series' (an architect's `DIMENSIONED PLUMBING PLAN` locates the
/// fixtures the plumbing plan tags, under its own notes' numbers), and the combined trades' plans
/// titled so (`sheets.combined_mep_title_words`: an `MEP ROOF PLAN` tags the roof's hydrant).
pub(super) fn fixture_tag_sheets(job: &GuidedJob) -> BTreeSet<String> {
    let mut out = plumbing_sheets(job);
    out.retain(|k| !cadaddy_mepfix::sheet_facts::discipline_of(k).eq_ignore_ascii_case("A"));
    for c in job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).into_iter().flatten() {
        let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
        let number = sheet_key(text("number"));
        if !number.is_empty() && cadaddy_mepfix::sheet_facts::title_names_combined_trades(text("title")) {
            out.insert(number);
        }
    }
    out
}

/// The set's plumbing fixture schedule: on a plumbing sheet that isn't a plan, else on a
/// plumbing plan, else under a plumbing fixture schedule's title on any other trade's sheet
/// (`schedules.plumbing_fixture_titles`: an architectural sheet's schedules, a combined schedules
/// sheet, a plumbing sheet classify gave another trade's number), loaded or read again from its
/// file. A sheet whose own title names a plumbing fixture schedule is read whole as one, whatever
/// its table's header (Q6705). A schedule an agent read off a sheet's picture (a schedule printed
/// as an image: [`picture_plumbing_schedules`]) is taken first. With the page it is on, its sheet
/// and how many pages were looked at.
///
/// A tag the plumbing trade's own fixture tables list (its sheets that aren't plans:
/// [`cadaddy_mepfix::equip_reader::fixture_names`]) that the schedule found has no row for (a
/// copy of the schedule on another trade's sheet printing that row with no name) joins it, named
/// as that table names it (Q6894; [`find_plumbing_schedule_added`] says which).
pub(super) fn find_plumbing_schedule(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
) -> (Option<(cadaddy_mepfix::fixture_schedule::FixtureSchedule, cadaddy_doc::Drawing, String)>, usize) {
    let (found, looked, _) = find_plumbing_schedule_added(d, job);
    (found, looked)
}

/// [`find_plumbing_schedule`], with the rows the plumbing tables added (each: tag, name, and the
/// sheet and table naming it).
#[allow(clippy::type_complexity)]
pub(super) fn find_plumbing_schedule_added(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
) -> (
    Option<(cadaddy_mepfix::fixture_schedule::FixtureSchedule, cadaddy_doc::Drawing, String)>,
    usize,
    Vec<cadaddy_mepfix::equip_reader::ListedFixture>,
) {
    let (mut found, looked) = find_plumbing_schedule_read(d, job);
    let mut added = Vec::new();
    if let Some((sch, _, _)) = &mut found {
        let mut tables = Vec::new();
        for (number, page) in non_plan_pages(job, "P") {
            tables.extend(cadaddy_mepfix::equip_reader::read_tables(&page, &number));
        }
        added = add_listed_fixtures(sch, &cadaddy_mepfix::equip_reader::fixture_names(&tables));
    }
    (found, looked, added)
}

/// The fixtures `listed` names that `sch` has no row for, added to it (each its listed name and
/// remarks): those added.
pub(super) fn add_listed_fixtures(
    sch: &mut cadaddy_mepfix::fixture_schedule::FixtureSchedule,
    listed: &[cadaddy_mepfix::equip_reader::ListedFixture],
) -> Vec<cadaddy_mepfix::equip_reader::ListedFixture> {
    let have: BTreeSet<String> = sch.rows.iter().map(|r| r.tag.trim().to_ascii_uppercase()).collect();
    let mut added = Vec::new();
    for f in listed {
        if have.contains(&f.tag) || sch.rows.len() >= MAX_LISTED_ROWS {
            continue;
        }
        sch.rows.push(cadaddy_mepfix::fixture_schedule::ScheduledFixture {
            tag: f.tag.clone(),
            fixture: f.fixture.clone(),
            remarks: f.remarks.clone(),
            ..Default::default()
        });
        added.push(f.clone());
    }
    added
}

/// Most rows a plumbing fixture schedule is grown to by [`add_listed_fixtures`].
pub(super) const MAX_LISTED_ROWS: usize = 2_000;

/// [`find_plumbing_schedule`] before the plumbing tables' rows join it.
pub(super) fn find_plumbing_schedule_read(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
) -> (Option<(cadaddy_mepfix::fixture_schedule::FixtureSchedule, cadaddy_doc::Drawing, String)>, usize) {
    use cadaddy_mepfix::fixture_schedule as fsch;
    if let Some((s, sheet)) = super::strokesheets::answered_plumbing(job) {
        return (Some((s, cadaddy_doc::Drawing::default(), sheet)), 0);
    }
    let plumbing = plumbing_sheets(job);
    let titled = plumbing_schedule_sheets(job);
    // A page read as the set's lettering gives it; on a sheet titled for the schedule, read whole
    // as a titled schedule's.
    let read_page = |name: &str, page: &cadaddy_doc::Drawing| {
        fsch::read(page).or_else(|| if titled.contains(&sheet_key(name)) { fsch::read_titled(page) } else { None })
    };
    let mut looked = 0usize;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    // The plumbing sheets that aren't plans: the plumbing trade's, then the ones titled as
    // plumbing sheets under another trade's letter.
    let mut pages = non_plan_pages(job, "P");
    pages.extend(pages_where(job, &|number: &str, d: &str, kind: &str, _title: &str| {
        !kind.contains("plan") && !d.eq_ignore_ascii_case("P") && plumbing.contains(&sheet_key(number))
    }));
    for (name, page) in pages {
        looked += 1;
        seen.insert(sheet_key(&name));
        if let Some(s) = read_page(&name, &page) {
            return (Some((s, page, name)), looked);
        }
    }
    // The loaded plumbing sheets, then every other loaded sheet that prints the title.
    let refs = job_sheet_refs(job);
    // (a plan read in its plan's view only is read whole here: its schedules print beside the
    // plan, Q6895)
    let mut whole = |r: &&super::printmep::SheetRef| seen.insert(sheet_key(&r.number));
    for r in refs
        .iter()
        .filter(|r| r.discipline.eq_ignore_ascii_case("P") || plumbing.contains(&sheet_key(&r.number)) || titled.contains(&sheet_key(&r.number)))
        .filter(|r| whole(r))
        .take(MAX_LEGEND_SHEETS)
    {
        looked += 1;
        let sd = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        if let Some(s) = read_page(&r.number, &sd) {
            return (Some((s, sd, r.number.clone())), looked);
        }
    }
    let mut loaded = |r: &&super::printmep::SheetRef| r.view.is_none() && seen.insert(sheet_key(&r.number));
    let titles: Vec<(u64, cadaddy_geom::Vec2)> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if t.rotation.abs() < 0.05 && fsch::is_plumbing_title(&t.value) => Some((e.handle.0, t.insert.xy())),
            _ => None,
        })
        .take(MAX_LEGEND_SHEETS * 4)
        .collect();
    if !titles.is_empty() {
        for r in refs.iter().filter(|r| loaded(r)) {
            let [x0, y0, x1, y1] = r.rect;
            let here = titles.iter().any(|(h, at)| match r.span {
                Some((lo, hi)) => *h >= lo && *h < hi,
                None => at.x >= x0 && at.x <= x1 && at.y >= y0 && at.y <= y1,
            });
            if !here {
                continue;
            }
            looked += 1;
            let sd = super::printmep::sheet_drawing(d, r);
            if let Some(s) = fsch::read_under_title(&sd) {
                return (Some((s, sd, r.number.clone())), looked);
            }
        }
    }
    // The other trades' schedule sheets the drawing doesn't hold, read again from their files.
    let held: BTreeSet<String> = refs.iter().map(|r| sheet_key(&r.number)).collect();
    let others = pages_where(job, &|number: &str, _d: &str, kind: &str, title: &str| {
        let key = sheet_key(number);
        !held.contains(&key)
            && !seen.contains(&key)
            && (!kind.contains("plan") || fsch::is_plumbing_title(title))
            && (kind == "schedule" || title.to_ascii_uppercase().contains("SCHEDULE") || fsch::is_plumbing_title(title))
    });
    for (name, page) in others {
        looked += 1;
        let found = fsch::read_under_title(&page).or_else(|| if titled.contains(&sheet_key(&name)) { fsch::read_titled(&page) } else { None });
        if let Some(s) = found {
            return (Some((s, page, name)), looked);
        }
    }
    (None, looked)
}

/// The plumbing fixture tag the set's legend draws ([`super::fixturetags::legend_tag`]), looked
/// for when the schedule marks its fixtures with bare numbers or letters (Q6893): on the
/// schedule's page (`page`, of sheet `sheet`), the loaded plumbing sheets, then the sheets that
/// aren't plans of the piping trades (`piping_legend_disciplines`) and of the mechanical series
/// (a small set's combined MEP legend), read again from their files.
pub(super) fn fixture_tag_legend(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    schedule: &cadaddy_mepfix::fixture_schedule::FixtureSchedule,
    page: &cadaddy_doc::Drawing,
    sheet: &str,
) -> Option<super::fixturetags::LegendTag> {
    use super::fixturetags as ft;
    if !schedule.rows.iter().any(|r| ft::is_bare_mark(&r.tag)) {
        return None;
    }
    let plumbing = plumbing_sheets(job);
    if let Some(t) = ft::legend_tag(sheet, page, plumbing.contains(&sheet_key(sheet))) {
        return Some(t);
    }
    let mut seen: BTreeSet<String> = BTreeSet::from([sheet_key(sheet)]);
    for r in job_sheet_refs(job).iter().filter(|r| plumbing.contains(&sheet_key(&r.number))).take(MAX_LEGEND_SHEETS) {
        if !seen.insert(sheet_key(&r.number)) {
            continue;
        }
        let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        if let Some(t) = ft::legend_tag(&r.number, &sub, true) {
            return Some(t);
        }
    }
    let piping = super::symtable::piping_legend_disciplines();
    let rank = |number: &str, discipline: &str, _: &str, _: &str| {
        let dsc = discipline.trim().to_ascii_uppercase();
        if seen.contains(&sheet_key(number)) {
            None
        } else if piping.contains(&dsc) {
            Some(0)
        } else {
            dsc.starts_with('M').then_some(1)
        }
    };
    sheet_pages_ranked(job, &rank, false, MAX_PAGES_READ_AGAIN, &BTreeSet::new())
        .into_iter()
        .find_map(|(n, page)| ft::legend_tag(&n, &page, plumbing.contains(&sheet_key(&n))))
}

/// The set's sheets whose own title (as classify read it) names a plumbing fixture schedule
/// ([`cadaddy_mepfix::fixture_schedule::is_plumbing_title`]): their numbers, as [`sheet_key`]
/// gives them.
pub(super) fn plumbing_schedule_sheets(job: &GuidedJob) -> BTreeSet<String> {
    job.sheets
        .as_ref()
        .and_then(|v| v.get("sheets"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|c| c.get("title").and_then(Value::as_str).is_some_and(cadaddy_mepfix::fixture_schedule::is_plumbing_title))
        .filter_map(|c| c.get("number").and_then(Value::as_str).map(sheet_key))
        .filter(|k| !k.is_empty())
        .collect()
}

/// No plumbing fixture schedule read off the set while a sheet is titled for one: each such sheet
/// where a raster image covers a good part of it (a schedule printed as a picture: no text to
/// read, [`raster_sheets`]) is asked at the agent checkpoint to be read off its picture
/// ([`super::strokesheets::ask_picture_table`]); the answer is the schedule the next build takes
/// ([`find_plumbing_schedule`]). The sheets asked for.
pub(super) fn picture_plumbing_schedules(job: &mut GuidedJob) -> Vec<String> {
    let titled = plumbing_schedule_sheets(job);
    if titled.is_empty() {
        return Vec::new();
    }
    let numbers: Vec<&str> = titled.iter().map(String::as_str).collect();
    let rasters = raster_sheets(job, &numbers);
    let mut asked = Vec::new();
    for (number, share) in rasters {
        super::strokesheets::ask_picture_table(job, &number, "plumbing fixture schedule", share);
        asked.push(number);
    }
    asked
}

/// The set's plumbing fixture schedule (as [`find_plumbing_schedule`] finds it), its sheet and the
/// rough-in table: on the schedule's sheet, else on another plumbing sheet that isn't a plan.
pub(crate) fn plumbing_schedule_docs(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
) -> Option<(cadaddy_mepfix::fixture_schedule::FixtureSchedule, Vec<cadaddy_mepfix::fixture_schedule::ConnectionRow>, String)> {
    let (schedule, page, sheet) = find_plumbing_schedule(d, job).0?;
    let connections = rough_in_table(job, &page);
    Some((schedule, connections, sheet))
}

/// The set's rough-in table: on the fixture schedule's page, else on another plumbing sheet that
/// isn't a plan.
pub(super) fn rough_in_table(job: &GuidedJob, page: &cadaddy_doc::Drawing) -> Vec<cadaddy_mepfix::fixture_schedule::ConnectionRow> {
    use cadaddy_mepfix::fixture_schedule as fsch;
    let connections = fsch::read_connections_on(page);
    if !connections.is_empty() {
        return connections;
    }
    non_plan_pages(job, "P").iter().map(|(_, page)| fsch::read_connections_on(page)).find(|c| !c.is_empty()).unwrap_or_default()
}

/// A fixture's waste and vent sizes its documents give, by system ([`super::waterfill::FillRules::doc_sizes_ranked`]):
/// its schedule row's own size columns, else (system by system) the rough-in table's row for its
/// name; below grade (`below_grade`: on the lowest storey) the below-grade waste column first,
/// whichever document prints it: a below-grade size in the rough-in table outranks the
/// schedule row's plain waste size, which is the size above grade (Q6761: a lavatory's waste
/// stub under the slab at the table's 2 in below grade, not the row's 1-1/2 in).
pub(crate) fn fixture_doc_sizes(
    fill: &super::waterfill::FillRules,
    products: &super::plumbproducts::Rules,
    row: Option<&cadaddy_mepfix::fixture_schedule::ScheduledFixture>,
    rough_in: &[cadaddy_mepfix::fixture_schedule::ConnectionRow],
    below_grade: bool,
) -> BTreeMap<String, (f64, String)> {
    let Some(row) = row else { return BTreeMap::new() };
    let mut out = fill.doc_sizes_ranked(&row.connections, below_grade, &format!("the fixture schedule's {} row", row.tag.trim()));
    if let Some((cr, _)) = super::plumbproducts::connection_row(products, rough_in, &row.fixture, &row.description) {
        for (k, v) in fill.doc_sizes_ranked(&cr.sizes, below_grade, &format!("the rough-in table's {} row", cr.fixture.trim())) {
            match out.get(&k) {
                // Above grade the row's own sizes stand; below grade the column the rules try
                // first (the below-grade one) wins, the row's on a tie.
                Some(have) if !below_grade || have.0 <= v.0 => {}
                _ => {
                    out.insert(k, v);
                }
            }
        }
    }
    out.into_iter().map(|(k, (_, v, why))| (k, (v, why))).collect()
}

/// Most plumbing fixtures read from a set's plans.
pub(super) const MAX_FIXTURES: usize = 20_000;
/// Lettered numbers (a numbered schedule's tags on the plans) checked against the plans' grid
/// bubbles, at most: each check looks at the whole drawing once.
pub(super) const MAX_NUMBERED_BUBBLE_CHECKS: usize = 400;
/// A fixture tag this many of its letter heights or nearer a riser or isometric diagram (outside
/// every plan view) labels the diagram's symbol, not a fixture of the plan (Q6896).
pub(super) const DIAGRAM_TAG_REACH: f64 = 6.0;

/// Numbers past a numbered schedule's last mark a shape must hold to be taken for its sheet's
/// note markers' shape (Q6755).
pub(super) const NOTE_SHAPE_VOTES: usize = 2;
/// Bare numbers of one sheet looked at as views' callouts, at most (a guard on hostile files).
pub(super) const MAX_TAGS_PER_SHEET: usize = 4_000;
/// Rooms listed by name in a report where nothing furnishes them, at most.
pub(super) const MAX_ALONE_LISTED: usize = 20;

/// [`plumbing_fixtures_in`] with the sheets' views read afresh: the fixtures only.
#[cfg(test)]
pub(super) fn plumbing_fixtures(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    schedule: &cadaddy_mepfix::fixture_schedule::FixtureSchedule,
) -> Vec<super::readers::ReadDevice> {
    plumbing_fixtures_in(d, job, schedule, &SheetViews::default(), None).0
}

/// The plumbing fixtures the plumbing plans tag: each tag the schedule lists, lettered on a
/// plumbing sheet, as a device of kind `plumbing fixture` where it is printed. Not the sheet's own
/// number in its title block (P-2 is a sheet and a lavatory), nor lettering larger than a tag's.
/// Not a tag in a view of its sheet that is no plan (a riser or isometric diagram, a schedule, a
/// detail: `views`, the sheets' views read once for the build): that view draws the plan's
/// fixtures again, never more of them (Q6705). Not a bare number the sheet's keynote list numbers
/// that is printed as its keynote marker, where its schedule row's fixture is of no family the
/// architectural plans draw (a drawn one is kept for the fit to judge: [`numbered_marks_off_fixtures`]).
/// Where the plumbing legend draws the fixtures' tag (`tag`, [`super::fixturetags::legend_tag`]),
/// a bare mark (a number, a letter: [`super::fixturetags::is_bare_mark`]) is a fixture's only
/// in that tag's outline, about its size: not in a hexagon, a circle or a diamond, not lettered
/// plain (Q6893). With the marks left out and why (handle, reason).
pub(super) fn plumbing_fixtures_in(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    schedule: &cadaddy_mepfix::fixture_schedule::FixtureSchedule,
    views: &SheetViews,
    tag: Option<&super::fixturetags::LegendTag>,
) -> (Vec<super::readers::ReadDevice>, Vec<(String, String)>) {
    let tags: BTreeSet<&str> = schedule.rows.iter().map(|r| r.tag.as_str()).collect();
    let plumbing = fixture_tag_sheets(job);
    let spans: Vec<(&str, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| plumbing.contains(&sheet_key(&sp.sheet))).map(|sp| (sp.sheet.as_str(), sp.lo, sp.hi)).collect();
    // A detail callout's bubble (`7` over `P-7`) names a sheet of the set under its view number: not
    // a fixture, though the schedule has a P-7 and the bubble is the tags' own hexagon.
    let sheet_numbers: BTreeSet<String> = job
        .sheet_regions
        .iter()
        .map(|r| r.number.split('/').next().unwrap_or(&r.number).trim().to_ascii_uppercase())
        .chain(
            job.sheets
                .as_ref()
                .and_then(|v| v.get("sheets"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| c.get("number").and_then(Value::as_str).map(|n| n.trim().to_ascii_uppercase())),
        )
        .collect();
    let view_numbers: Vec<(cadaddy_geom::Vec2, &str)> = d
        .model
        .iter()
        .filter(|e| spans.iter().any(|(_, lo, hi)| (*lo..*hi).contains(&e.handle.0)))
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) if (1..=2).contains(&t.value.trim().len()) && t.value.trim().chars().all(|c| c.is_ascii_digit()) => {
                Some((t.insert.xy(), sheet_of_handle(&spans, e.handle.0)))
            }
            _ => None,
        })
        .take(MAX_FIXTURES)
        .collect();
    let callout = |value: &str, t: &cadaddy_doc::Text, sheet: &str| {
        let h = t.height.max(1e-6);
        sheet_numbers.contains(&value.to_ascii_uppercase())
            && view_numbers.iter().any(|(p, s)| *s == sheet && (p.x - t.insert.x).abs() <= 3.0 * h && p.y > t.insert.y && p.y - t.insert.y <= 4.0 * h)
    };
    let mut found: Vec<(String, [f64; 2], f64, String, cadaddy_doc::Handle)> = Vec::new();
    // The lettered numbers among them (a numbered schedule's tags), by index.
    let mut numbered: Vec<usize> = Vec::new();
    for e in d.model.iter() {
        // Lettered, or a tag symbol's attribute (the hexagon P-1 by a water closet).
        let (lettered, symbol): (Vec<&cadaddy_doc::Text>, bool) = match &e.kind {
            cadaddy_doc::EntityKind::Text(t) => (vec![t], false),
            cadaddy_doc::EntityKind::Insert(ins) => (ins.attribs.iter().take(8).map(|a| &a.text).collect(), true),
            _ => continue,
        };
        let Some((sheet, _, _)) = spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&e.handle.0)) else { continue };
        for t in lettered {
            // A tag lettered in quotes or brackets is the mark inside them (Q6745).
            let value = cadaddy_walk3d::marks::bare_mark(&t.value);
            // The sheet's own number lettered on it (its title block's, a reference to it) is no
            // fixture; a tag symbol's of that mark is one (a sheet whose number is also a fixture
            // mark tags its floors' own fixtures with it: never left to another floor's).
            if !(tags.contains(value) && t.height.is_finite() && t.height > 0.0 && t.insert.is_finite())
                || (!symbol && sheet_key(sheet) == value)
                || callout(value, t, sheet)
            {
                continue;
            }
            found.push((value.to_string(), [t.insert.x, t.insert.y], t.height, sheet.to_string(), e.handle));
            if !symbol && cadaddy_mepfix::fixture_schedule::is_numbered_tag(value) {
                numbered.push(found.len() - 1);
            }
        }
        if found.len() >= MAX_FIXTURES {
            break;
        }
    }
    // A schedule that numbers its fixtures (`1`, `2`): a number lettered at a grid bubble of that
    // label is the plan's grid, not a fixture's tag (fix-schedule-plan-mark-header-unread).
    if !numbered.is_empty() {
        let points: Vec<(cadaddy_geom::Vec2, String)> = numbered
            .iter()
            .take(MAX_NUMBERED_BUBBLE_CHECKS)
            .filter_map(|i| found.get(*i))
            .map(|f| (cadaddy_geom::Vec2::new(f.1[0], f.1[1]), f.0.clone()))
            .collect();
        let at_bubble = super::grids::at_grid_bubbles(d, &points, super::elemprops::units_per_foot(d) / 12.0);
        let grids: BTreeSet<usize> = numbered.iter().take(MAX_NUMBERED_BUBBLE_CHECKS).zip(&at_bubble).filter(|(_, b)| **b).map(|(i, _)| *i).collect();
        if !grids.is_empty() {
            found = found.into_iter().enumerate().filter(|(i, _)| !grids.contains(i)).map(|(_, f)| f).collect();
        }
    }
    let mut left: Vec<(String, String)> = Vec::new();
    // Each plumbing sheet's rectangles (a several-view sheet's views share its sheet's).
    let inside = |r: &[f64; 4], p: &[f64; 2]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
    let mut rects: BTreeMap<String, Vec<[f64; 4]>> = BTreeMap::new();
    for r in job.sheet_regions.iter().filter(|r| plumbing.contains(&sheet_key(&r.number))) {
        let list = rects.entry(sheet_key(&r.number)).or_default();
        if !list.iter().any(|q| q.map(f64::to_bits) == r.rect.map(f64::to_bits)) && r.rect.iter().all(|v| v.is_finite()) {
            list.push(r.rect);
        }
    }
    // A tag in a view that isn't a plan is that view's (a riser diagram tags the plan's fixtures
    // again); a point in a plan view's region stays the plan's.
    let mut sheet_views: BTreeMap<[u64; 4], TitledViews> = BTreeMap::new();
    // A diagram titled with no scale line under its title (a riser or isometric diagram drawn to
    // no scale, beside the plan on its sheet: Q6755) is no plan either.
    let tagged_sheets: BTreeSet<String> = found.iter().map(|f| sheet_key(&f.3)).collect();
    let mut diagrams: BTreeMap<String, Vec<[f64; 4]>> = BTreeMap::new();
    // Each sheet once: a sheet read in its plan's view keeps its whole rectangle (`view` is the
    // plan's), and a sheet of several views is listed once per view.
    let mut looked: BTreeSet<String> = BTreeSet::new();
    for r in job_sheet_refs(job)
        .iter()
        .filter(|r| tagged_sheets.contains(&sheet_key(&r.number)) && looked.insert(sheet_key(&r.number)))
        .take(MAX_LEGEND_SHEETS)
    {
        // The whole sheet (a sheet read in its plan's view is cut to it otherwise).
        let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
        // The pipe read's diagrams (Q6896): the same regions cut its runs, so the two agree.
        let found_here = super::printmep::diagram_regions(&sub);
        if !found_here.is_empty() {
            diagrams.entry(sheet_key(&r.number)).or_default().extend(found_here);
        }
    }
    // A view titled as an isometric or a diagram is one though its title says PLAN as well
    // (`sheets.diagram_not_plan_words`, Q6945: `SANITARY ISOMETRIC PLAN`): it tags the plan's
    // fixtures again, never more of them (Q6984: its tags, laid on the floor by its own fit, were
    // built as a second toilet, hydrant and pump beside the plan's).
    let over_plan = cadaddy_mepfix::wordrules::words("sheets.diagram_not_plan_words");
    let diagram_titled = |t: &str| cadaddy_mepfix::sheet_reader::title_names(t, over_plan);
    found.retain(|(tag, at, h, sheet, handle)| {
        let Some(rect) = rects.get(&sheet_key(sheet)).and_then(|rs| rs.iter().find(|r| inside(r, at))) else { return true };
        let (plans, others) = sheet_views.entry(rect.map(f64::to_bits)).or_insert_with(|| own_views_titled(views, d, rect));
        let in_plan = plans.iter().any(|(r, t)| inside(r, at) && !diagram_titled(t));
        let in_diagram_view = plans.iter().any(|(r, t)| inside(r, at) && diagram_titled(t));
        // An isometric's tag stands beside the symbol it labels, past the diagram's linework (a
        // trench drain's grate is a fill, Q6896): within reach of the diagram it is the diagram's.
        let reach = DIAGRAM_TAG_REACH * h.max(0.0);
        let near = |g: &[f64; 4]| inside(&[g[0] - reach, g[1] - reach, g[2] + reach, g[3] + reach], at);
        let in_diagram = diagrams.get(&sheet_key(sheet)).is_some_and(|gs| gs.iter().any(near));
        if in_plan || !(in_diagram || in_diagram_view || others.iter().any(|r| inside(r, at))) {
            return true;
        }
        left.push((
            handle.hex(),
            format!("the {tag} tag is in a view of {sheet} that is no plan (a riser or isometric diagram, a schedule, a detail): it tags a fixture the plan shows, not another"),
        ));
        false
    });
    // A bare number its sheet's keynote list numbers, printed as its keynote marker, is a note:
    // unless its row's fixture is one the architectural plans draw (the fit then says whether a
    // fixture is drawn beside it).
    let rules = super::fixturefit::rules();
    let drawn_family =
        |tag: &str| schedule.rows.iter().find(|r| r.tag.trim() == tag).is_some_and(|r| super::fixturefit::family_of(rules, &r.fixture).is_some());
    let numbered_sheets: BTreeSet<String> = found
        .iter()
        .filter(|f| cadaddy_mepfix::fixture_schedule::is_numbered_tag(&f.0) && !drawn_family(&f.0))
        .map(|f| sheet_key(&f.3))
        .collect::<BTreeSet<String>>()
        .into_iter()
        .take(MAX_LEGEND_SHEETS)
        .collect();
    if !numbered_sheets.is_empty() {
        let mut markers: Vec<(String, [f64; 2], String)> = Vec::new();
        for r in job_sheet_refs(job).iter().filter(|r| r.view.is_none() && numbered_sheets.contains(&sheet_key(&r.number))) {
            let sub = super::printmep::sheet_drawing(d, r);
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            let lists = super::keynotes::lists(&texts);
            if lists.is_empty() {
                continue;
            }
            let segs = super::keynotes::sheet_segments(&sub, r.rect);
            for list in &lists {
                markers.extend(super::keynotes::tags(&texts, &segs, &[], &[], &[], list).into_iter().map(|(n, c)| (n, c, sheet_key(&r.number))));
            }
        }
        found.retain(|(tag, at, h, sheet, handle)| {
            if !cadaddy_mepfix::fixture_schedule::is_numbered_tag(tag) || drawn_family(tag) {
                return true;
            }
            // The marker's middle (a text anchors at its baseline's start).
            let c = [at[0] + 0.3 * h * tag.len() as f64, at[1] + 0.5 * h];
            let note = markers.iter().any(|(n, m, s)| n == tag && *s == sheet_key(sheet) && (m[0] - c[0]).hypot(m[1] - c[1]) <= 0.5 * h);
            if note {
                left.push((handle.hex(), format!("the {tag} on {sheet} is the sheet's keynote {tag}'s marker, not a fixture's tag")));
            }
            !note
        });
    }
    // A bare number drawn in the shape its sheet draws its notes' markers in is a note's, not a
    // fixture's mark (Q6755: fixture marks in boxes, plan notes in hexagons, both numbered from
    // 1). The notes' shape is the one holding numbers past the schedule's last mark (no fixture
    // has them): at least [`NOTE_SHAPE_VOTES`] of them, of a note's one or two digits and about
    // as tall as the sheet's fixture marks; a sheet where both shapes hold such numbers is left
    // as it is.
    let last_mark = schedule
        .rows
        .iter()
        .filter(|r| cadaddy_mepfix::fixture_schedule::is_numbered_tag(&r.tag))
        .filter_map(|r| r.tag.trim().parse::<u32>().ok())
        .max();
    fixture_tags_after_last_mark(last_mark, &mut found, job, d, &mut left);
    // A table's column of marks printed on the plan sheet (a rough-in table's MARK column) is no
    // fixture (Q6893).
    let column = table_key_columns(&found);
    if !column.is_empty() {
        let mut k = 0usize;
        found.retain(|(mark, _, _, sheet, handle)| {
            let keep = !column.contains(&k);
            k += 1;
            if !keep {
                left.push((
                    handle.hex(),
                    format!("the {mark} on {sheet} is one of a column of different marks lettered one under another: a table's key column (a schedule's, a rough-in table's), not a fixture's tag"),
                ));
            }
            keep
        });
    }
    // A bare mark outside the legend's fixture tag is another symbol's number (Q6893).
    if let Some(tag) = tag {
        found = in_legend_tags(d, job, tag, found, &mut left);
    }
    // One tag with a leader to each of several fixtures (two washer boxes drawn, one tag between
    // them) names every one (Q6761).
    let found = fixtures_on_leaders(d, &spans, found);
    let mut heights: Vec<f64> = found.iter().map(|f| f.2).collect();
    heights.sort_by(f64::total_cmp);
    let usual = heights.get(heights.len() / 2).copied().unwrap_or(0.0);
    let fixtures = found
        .into_iter()
        .filter(|(_, _, h, _, _)| *h <= 2.0 * usual)
        .map(|(tag, at, _, sheet, handle)| super::readers::ReadDevice {
            level: job.level_at(at).map_or_else(String::new, |r| r.level.clone()),
            tag,
            at,
            sheet,
            handle: handle.hex(),
            kind: "plumbing fixture".into(),
            ..Default::default()
        })
        .collect();
    (fixtures, left)
}

/// The fixture tags a plumbing plan letters after its last mark's column, kept where they lie by a drawn fixture (a step of [`plumbing_fixtures_in`]).
pub(super) fn fixture_tags_after_last_mark(
    last_mark: Option<u32>,
    found: &mut Vec<(String, [f64; 2], f64, String, cadaddy_doc::Handle)>,
    job: &GuidedJob,
    d: &cadaddy_doc::Drawing,
    left: &mut Vec<(String, String)>,
) {
    if let Some(last) = last_mark {
        let marks_on: BTreeMap<String, Vec<f64>> =
            found.iter().filter(|f| cadaddy_mepfix::fixture_schedule::is_numbered_tag(&f.0)).fold(BTreeMap::new(), |mut m, f| {
                m.entry(sheet_key(&f.3)).or_insert_with(Vec::new).push(f.2);
                m
            });
        let middle_of = |at: &[f64; 2], h: f64, v: &str| cadaddy_geom::Vec2::new(at[0] + 0.3 * h * v.trim().len() as f64, at[1] + 0.5 * h);
        let mut shapes: BTreeMap<String, (super::keynotes::Enclosure, Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>)> = BTreeMap::new();
        let mut callouts: BTreeMap<String, Vec<[f64; 2]>> = BTreeMap::new();
        let mut looked: BTreeSet<String> = BTreeSet::new();
        for r in job_sheet_refs(job)
            .iter()
            .filter(|r| marks_on.contains_key(&sheet_key(&r.number)) && looked.insert(sheet_key(&r.number)))
            .take(MAX_LEGEND_SHEETS)
        {
            let Some(hs) = marks_on.get(&sheet_key(&r.number)) else { continue };
            let mut hs = hs.clone();
            hs.sort_by(f64::total_cmp);
            let usual = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
            if !(usual.is_finite() && usual > 0.0) {
                continue;
            }
            let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r.clone() });
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            let segs = super::keynotes::sheet_segments(&sub, r.rect);
            // A view's or detail's callout: its number with a sheet's number right under it (`3`
            // over `P2` in the bubble beside a detail's title).
            let called: Vec<[f64; 2]> = texts
                .iter()
                .filter(|t| t.rotation.abs() < 0.05 && cadaddy_mepfix::fixture_schedule::is_numbered_tag(&t.value))
                .filter(|t| {
                    texts.iter().any(|o| {
                        o.at.y < t.at.y
                            && t.at.y - o.at.y < 3.0 * t.height
                            && (o.at.x - t.at.x).abs() < 2.0 * t.height
                            && cadaddy_mepfix::sheet_facts::is_sheet_number(&o.value)
                    })
                })
                .map(|t| [t.at.x, t.at.y])
                .take(MAX_TAGS_PER_SHEET)
                .collect();
            if !called.is_empty() {
                callouts.insert(sheet_key(&r.number), called);
            }
            let mut votes: BTreeMap<super::keynotes::Enclosure, usize> = BTreeMap::new();
            for t in texts.iter().filter(|t| t.rotation.abs() < 0.05 && (0.75 * usual..=1.33 * usual).contains(&t.height)) {
                let v = t.value.trim();
                if !(1..=2).contains(&v.len()) || !v.chars().all(|c| c.is_ascii_digit()) || v.parse::<u32>().is_ok_and(|n| n <= last) {
                    continue;
                }
                if let Some(shape) = super::keynotes::enclosure(middle_of(&[t.at.x, t.at.y], t.height, v), t.height, &segs) {
                    *votes.entry(shape).or_default() += 1;
                }
            }
            let won: Vec<super::keynotes::Enclosure> = votes.iter().filter(|(_, n)| **n >= NOTE_SHAPE_VOTES).map(|(s, _)| *s).collect();
            if let [one] = won.as_slice() {
                shapes.insert(sheet_key(&r.number), (*one, segs));
            }
        }
        if !callouts.is_empty() {
            found.retain(|(tag, at, h, sheet, handle)| {
                let called = cadaddy_mepfix::fixture_schedule::is_numbered_tag(tag)
                    && callouts
                        .get(&sheet_key(sheet))
                        .is_some_and(|cs| cs.iter().any(|c| (c[0] - at[0]).abs() <= 0.5 * h && (c[1] - at[1]).abs() <= 0.5 * h));
                if called {
                    left.push((handle.hex(), format!("the {tag} on {sheet} has a sheet's number under it: a view's callout, not a fixture's mark")));
                }
                !called
            });
        }
        if !shapes.is_empty() {
            found.retain(|(tag, at, h, sheet, handle)| {
                let Some((shape, segs)) = shapes.get(&sheet_key(sheet)) else { return true };
                if !cadaddy_mepfix::fixture_schedule::is_numbered_tag(tag) || super::keynotes::enclosure(middle_of(at, *h, tag), *h, segs) != Some(*shape) {
                    return true;
                }
                left.push((
                    handle.hex(),
                    format!(
                        "the {tag} on {sheet} is drawn in a {}, the shape {sheet} draws its notes' markers in (numbers past the schedule's last mark {last} are drawn so): a note's marker, not a fixture's mark",
                        shape.name()
                    ),
                ));
                false
            });
        }
    }
}

/// What a fixture row read off no schedule is built on (Q6878): said on every fixture it makes.
pub(super) const TAG_PREFIX_BASIS: &str = "tag prefix, no schedule row read";
/// Distinct plan tags given a row by their letters, at most (a guard on hostile files).
pub(super) const MAX_PREFIX_TAGS: usize = 2_000;
/// Lettering with a bracket looked at for a note naming a tag's letters, at most.
pub(super) const MAX_PREFIX_NOTES: usize = 4_000;
/// Lettering of the plumbing sheets kept for the words beside a tag, at most.
pub(super) const MAX_PREFIX_LETTERING: usize = 400_000;
/// Places of one tag whose neighbouring words are looked at, at most.
pub(super) const MAX_CONTEXT_PLACES: usize = 8;
/// Words lettered within this many of a tag's heights are beside it.
pub(super) const CONTEXT_REACH_H: f64 = 15.0;
/// Words of a note looked at before its bracketed tag, at most.
pub(super) const MAX_NOTE_WORDS: usize = 12;

/// The rows the plumbing plans' fixture tags stand for where no schedule row is read for them
/// ([`rows_by_tag_prefix`]): one per tag, each tag's basis and the sheets lettering it.
#[derive(Clone, Debug, Default)]
pub(super) struct TagPrefixRows {
    pub rows: Vec<cadaddy_mepfix::fixture_schedule::ScheduledFixture>,
    /// By tag: why its row says what it is (its letters by the rules data, or its plan's note).
    pub basis: BTreeMap<String, String>,
    /// By tag: the sheets lettering it.
    pub sheets: BTreeMap<String, BTreeSet<String>>,
    /// The tag letters a plan's note named (letters → fixture), overriding the rules data.
    pub noted: BTreeMap<String, String>,
}

impl TagPrefixRows {
    /// The rows as the job keeps them ([`GuidedJob::plan_tag_fixtures`]).
    pub(super) fn to_job(&self) -> Vec<PlanTagFixture> {
        self.rows
            .iter()
            .map(|r| PlanTagFixture {
                tag: r.tag.clone(),
                fixture: r.fixture.clone(),
                basis: self.basis.get(&r.tag).cloned().unwrap_or_default(),
                sheets: self.sheets.get(&r.tag).map(|s| s.iter().cloned().collect()).unwrap_or_default(),
            })
            .collect()
    }

    /// The rows the devices stage kept on the job ([`Self::to_job`]).
    pub(super) fn from_job(rows: &[PlanTagFixture]) -> Self {
        let mut out = Self::default();
        for r in rows.iter().take(MAX_PREFIX_TAGS) {
            out.rows.push(cadaddy_mepfix::fixture_schedule::ScheduledFixture {
                tag: r.tag.clone(),
                fixture: r.fixture.clone(),
                ..Default::default()
            });
            out.basis.insert(r.tag.clone(), r.basis.clone());
            out.sheets.insert(r.tag.clone(), r.sheets.iter().cloned().collect());
        }
        out
    }
}

/// The plumbing fixtures the plans' tags build where no schedule row lists them (Q6878), read by
/// the devices stage so that it counts them like every other device it reads (Q6916): one source
/// for the stage's count and the model. The rows ([`rows_by_tag_prefix`], `known` the marks
/// the set's read schedules, legends and devices already name), their fixtures where the
/// plumbing plans letter them ([`plumbing_fixtures_in`]), each made inferred with its basis, one
/// unit per equipment mark per level ([`one_unit_per_mark`]); and the tags left out (handle, kept
/// handle or none, why).
pub(super) fn plan_tag_fixtures(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    known: &BTreeSet<String>,
) -> (TagPrefixRows, Vec<super::readers::ReadDevice>, Vec<[String; 3]>) {
    let rows = rows_by_tag_prefix(d, job, known);
    if rows.rows.is_empty() {
        return (rows, Vec::new(), Vec::new());
    }
    let schedule = cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows: rows.rows.clone(), ..Default::default() };
    let (mut fixtures, not_fixtures) = plumbing_fixtures_in(d, job, &schedule, &SheetViews::default(), None);
    for f in &mut fixtures {
        if let Some(why) = rows.basis.get(&f.tag) {
            f.made = "inferred".into();
            f.derived = why.clone();
        }
    }
    let mut left: Vec<[String; 3]> = one_unit_per_mark(&mut fixtures, &rows).into_iter().map(|(gone, kept, why)| [gone, kept, why]).collect();
    left.extend(not_fixtures.into_iter().map(|(handle, why)| [handle, String::new(), why]));
    (rows, fixtures, left)
}

/// A plan tag's letters when it is shaped like a plumbing fixture's mark: one to four capitals,
/// a dash or none, one to three digits and at most one letter after them (`WC-1`, `HB2`,
/// `EWH-3`, `LV-2A`). Not a word, a size or a sheet's long number.
pub(super) fn fixture_tag_letters(tag: &str) -> Option<&str> {
    let t = tag.trim();
    let letters = t.chars().take_while(char::is_ascii_uppercase).count();
    if !(1..=4).contains(&letters) {
        return None;
    }
    let head = t.get(..letters)?;
    let rest = t.get(letters..)?;
    let rest = rest.strip_prefix('-').unwrap_or(rest);
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let tail = rest.get(digits..)?;
    ((1..=3).contains(&digits) && (tail.is_empty() || (tail.len() == 1 && tail.chars().all(|c| c.is_ascii_uppercase())))).then_some(head)
}

/// A fixture's name in lower case after its article (`an electric water heater`, `a lavatory`).
pub(super) fn with_article(name: &str) -> String {
    let n = name.trim().to_ascii_lowercase();
    let an = n.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} {n}", if an { "an" } else { "a" })
}

/// A note's words: capitals, letters and digits only.
pub(super) fn note_words(s: &str) -> Vec<String> {
    s.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// The fixtures a plan's notes or legend name for tag letters: a bracketed tag of those letters
/// (`(HB-1)`, `(EWH-X)`, `(FD-#)`) right after words ending with one of `names` (the longest
/// that fits: `... TANKLESS ELECTRIC WATER HEATER (EWH-X)` names `ELECTRIC WATER HEATER`). By
/// letters: the name and the note's words that say so.
pub(super) fn noted_fixtures(notes: &[String], names: &[&str]) -> BTreeMap<String, (String, String)> {
    let named: Vec<(&str, Vec<String>)> = names.iter().map(|n| (*n, note_words(n))).filter(|(_, w)| !w.is_empty()).collect();
    let mut out: BTreeMap<String, (String, String)> = BTreeMap::new();
    for note in notes.iter().take(MAX_PREFIX_NOTES) {
        let mut rest = note.as_str();
        let mut before_all = String::new();
        while let Some((before, after)) = rest.split_once('(') {
            before_all.push_str(before);
            let Some((inside, next)) = after.split_once(')') else { break };
            rest = next;
            let inside = inside.trim().to_ascii_uppercase();
            // `EWH-X`, `FD-#`, `HB-N`: the letters with a placeholder for the number.
            let generic = inside
                .rsplit_once('-')
                .filter(|(_, n)| cadaddy_mepfix::wordrules::words("plumbing.tag_number_placeholders").contains(n))
                .map(|(l, _)| l.to_string());
            let letters = match generic {
                Some(l) if (1..=4).contains(&l.len()) && l.chars().all(|c| c.is_ascii_uppercase()) => l,
                _ => match fixture_tag_letters(&inside) {
                    Some(l) => l.to_string(),
                    None => continue,
                },
            };
            let words = note_words(&before_all);
            let words = words.get(words.len().saturating_sub(MAX_NOTE_WORDS)..).unwrap_or(&[]);
            let best = named.iter().filter(|(_, w)| words.ends_with(w)).max_by_key(|(_, w)| w.len());
            if let Some((name, w)) = best
                && !out.contains_key(&letters)
            {
                let said = format!("{} ({inside})", w.join(" "));
                out.insert(letters, ((*name).to_string(), said));
            }
            before_all.clear();
        }
    }
    out
}

/// The rows the plumbing plans' fixture tags stand for where no schedule row is read for them
/// (Q6878): a tag shaped like a fixture's mark ([`fixture_tag_letters`]) whose letters are a
/// plumbing abbreviation of the trade (`plumbing.fixture_by_tag_prefix`, rules data: `WC` a water
/// closet, `FD` a floor drain), lettered on a plumbing sheet and not one of `known` (a read
/// schedule's rows, the equipment and other schedules' marks), gets a row of that fixture. A note
/// or legend of the plumbing sheets naming the letters (`HOSE BIBB (HB-1)`) overrides the rules
/// data. Not a sheet's number. Each row's basis says it was read off no schedule.
pub(super) fn rows_by_tag_prefix(d: &cadaddy_doc::Drawing, job: &GuidedJob, known: &BTreeSet<String>) -> TagPrefixRows {
    let table = cadaddy_mepfix::wordrules::pairs("plumbing.fixture_by_tag_prefix");
    let mut out = TagPrefixRows::default();
    if table.is_empty() {
        return out;
    }
    let plumbing = plumbing_sheets(job);
    let spans: Vec<(&str, u64, u64)> =
        job.sheet_spans.iter().filter(|sp| plumbing.contains(&sheet_key(&sp.sheet))).map(|sp| (sp.sheet.as_str(), sp.lo, sp.hi)).collect();
    if spans.is_empty() {
        return out;
    }
    let sheet_numbers: BTreeSet<String> = job
        .sheet_regions
        .iter()
        .map(|r| sheet_key(&r.number))
        .chain(
            job.sheets
                .as_ref()
                .and_then(|v| v.get("sheets"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| c.get("number").and_then(Value::as_str).map(sheet_key)),
        )
        .collect();
    let mut notes: Vec<String> = Vec::new();
    // Each tag: its sheets and where it is lettered (sheet, point, height), a few places.
    let mut tags: BTreeMap<String, (BTreeSet<String>, Vec<(String, cadaddy_geom::Vec2, f64)>)> = BTreeMap::new();
    // Each plumbing sheet's lettering (value, point), for the words beside a tag.
    let mut lettering: BTreeMap<&str, Vec<(String, cadaddy_geom::Vec2)>> = BTreeMap::new();
    let mut lettered_count = 0usize;
    for e in d.model.iter() {
        let Some((sheet, _, _)) = spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&e.handle.0)) else { continue };
        let lettered: Vec<(&str, cadaddy_geom::Vec2, f64)> = match &e.kind {
            cadaddy_doc::EntityKind::Text(t) => vec![(t.value.as_str(), t.insert.xy(), t.height)],
            cadaddy_doc::EntityKind::MText(t) => vec![(t.contents.as_str(), t.insert.xy(), t.height)],
            cadaddy_doc::EntityKind::Insert(ins) => {
                ins.attribs.iter().take(8).map(|a| (a.text.value.as_str(), a.text.insert.xy(), a.text.height)).collect()
            }
            _ => continue,
        };
        for (v, at, h) in lettered {
            if v.contains('(') && notes.len() < MAX_PREFIX_NOTES {
                notes.push(v.to_ascii_uppercase());
            }
            if lettered_count < MAX_PREFIX_LETTERING && at.is_finite() {
                lettered_count += 1;
                lettering.entry(sheet).or_default().push((v.to_ascii_uppercase(), at));
            }
            let value = cadaddy_walk3d::marks::bare_mark(v);
            let Some(letters) = fixture_tag_letters(value) else { continue };
            let key = sheet_key(value);
            if !table.iter().any(|(p, _)| *p == letters)
                || known.contains(&value.to_ascii_uppercase())
                || sheet_numbers.contains(&key)
                || sheet_key(sheet) == key
            {
                continue;
            }
            if tags.len() >= MAX_PREFIX_TAGS && !tags.contains_key(value) {
                continue;
            }
            let entry = tags.entry(value.to_string()).or_default();
            entry.0.insert((*sheet).to_string());
            if entry.1.len() < MAX_CONTEXT_PLACES && at.is_finite() && h.is_finite() && h > 0.0 {
                entry.1.push(((*sheet).to_string(), at, h));
            }
        }
    }
    if tags.is_empty() {
        return out;
    }
    let mut names: Vec<&str> = table.iter().map(|(_, n)| *n).collect();
    names.sort_unstable();
    names.dedup();
    let noted = noted_fixtures(&notes, &names);
    let by_context = cadaddy_mepfix::wordrules::rules("plumbing.tag_prefix_by_context");
    for (tag, (sheets, places)) in tags {
        let Some(letters) = fixture_tag_letters(&tag) else { continue };
        // Letters the trade uses for two things (`WH`: a wall hydrant, a water heater): the words
        // lettered beside the tag (within [`CONTEXT_REACH_H`] of its height) say which.
        let ruled = if by_context.iter().any(|r| r.also == letters) {
            let mut words: BTreeSet<String> = BTreeSet::new();
            for (sheet, at, h) in &places {
                for (v, p) in lettering.get(sheet.as_str()).into_iter().flatten() {
                    let dd = (*p - *at).len();
                    if dd > 1e-9 && dd <= CONTEXT_REACH_H * h {
                        words.extend(note_words(v));
                    }
                }
            }
            by_context.iter().find(|r| r.also == letters && r.matches(|w| words.contains(w))).map(|r| {
                let seen: Vec<&str> = r.any.iter().copied().filter(|w| words.contains(*w)).take(4).collect();
                (r.value, seen.join(", "))
            })
        } else {
            None
        };
        let (fixture, why) = match (noted.get(letters), ruled) {
            (Some((name, said)), _) => {
                (name.clone(), format!("{TAG_PREFIX_BASIS}: {letters} is {} by the plan's note \"{said}\"", with_article(name)))
            }
            (None, Some((name, seen))) => (
                name.to_string(),
                format!(
                    "{TAG_PREFIX_BASIS}: {letters} is {} here by what is lettered beside it ({seen}; rules data plumbing.tag_prefix_by_context)",
                    with_article(name)
                ),
            ),
            (None, None) => match table.iter().find(|(p, _)| *p == letters) {
                Some((_, name)) => {
                    // The other reading the trade gives the same letters, noted beside the one taken.
                    let other: Vec<String> = by_context.iter().filter(|r| r.also == letters).map(|r| with_article(r.value)).take(2).collect();
                    let alternative = if other.is_empty() {
                        String::new()
                    } else {
                        format!("; the same letters may name {} (nothing lettered beside it says so)", other.join(" or "))
                    };
                    (
                        (*name).to_string(),
                        format!(
                            "{TAG_PREFIX_BASIS}: {letters} is the trade's abbreviation for {} (rules data plumbing.fixture_by_tag_prefix){alternative}",
                            with_article(name)
                        ),
                    )
                }
                None => continue,
            },
        };
        out.rows.push(cadaddy_mepfix::fixture_schedule::ScheduledFixture { tag: tag.clone(), fixture, ..Default::default() });
        out.basis.insert(tag.clone(), why);
        out.sheets.insert(tag, sheets);
    }
    out.noted = noted.into_iter().map(|(l, (n, _))| (l, n)).collect();
    out
}
