//! Documented objects: objects from the documents placed at their hosts, and the structural documents.

use super::*;

/// The visible attributes of the blocks inserted on a drawing, as texts where they are printed.
/// The objects the documents define and mark that no other step makes (Q6192,
/// [`super::doc_objects`]): each plan tag whose code a legend or abbreviation list gives one of
/// the rules data's classes, each keynote marker whose note calls for one, on its level's plan;
/// for a class nothing marks, one per the count of the note that names it, proposed. Each gets
/// the connection its notes give (an equipment connection box on the circuit named, a fire alarm
/// module, a data outlet); one the model already has there is left alone.
/// The trades' plans of the site, then the objects the documents define and mark.
///
/// The site (Q6358): pole lights, site gear where the site plan draws it, the buried runs
/// between them and the site circuits' home runs; before the feeder routes, so a site
/// transformer's feeder leaves from where the site plan puts it. Before the documented objects
/// (fix-note-proposal-beside-drawn-devices): a class the site plan draws (its EV chargers) is in
/// the model when a note names it, so the note proposes none beside the drawn ones.
///
/// The documented objects (Q6192): duct detectors, door holders, keynoted sensors and signs,
/// objects a connection note names.
pub(super) fn site_then_documented_objects(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    result: &mut Value,
) {
    let t = web_time::Instant::now();
    if let Err(e) = site_work_step(s, job, result) {
        result["site_work_error"] = json!(e.to_string());
    }
    bim_step(s, job, "site work", t);
    let t = web_time::Instant::now();
    if let Err(e) = doc_objects_step(s, job, pages, place, result) {
        result["doc_objects_error"] = json!(e.to_string());
    }
    bim_step(s, job, "documented objects", t);
}

/// A sheet the documented objects are read off: its reference, texts, segments and rounds.
struct DocObjectSheet {
    r: super::printmep::SheetRef,
    texts: Vec<cadaddy_mepfix::sheet_facts::TextItem>,
    segs: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>,
    rounds: Vec<(cadaddy_geom::Vec2, f64)>,
}

/// What the documented objects step's parts hand one another (Q6212): the spec it builds into,
/// the sheets and legends read, the objects found and what was made of them, for the findings and
/// the result.
#[derive(Default)]
struct DocObjects {
    /// The building spec the objects go into.
    sp: cadaddy_walk3d::BuildingSpec,
    /// Drawing units per foot.
    upf: f64,
    /// The objects found on the sheets.
    found: Vec<super::doc_objects::Found>,
    /// The legend pages' texts, by discipline and sheet.
    legend_pages: Vec<(String, String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)>,
    /// The legend rows used, for the result.
    legend_used: Vec<Value>,
    /// Marks of other schedules, by kind.
    of_other_schedules: BTreeMap<String, usize>,
    /// Each sheet's own legend rows.
    own_rows: BTreeMap<String, Vec<super::dampers::LegendEntry>>,
    /// What each sheet gave, for the result.
    read_by_sheet: Vec<Value>,
    /// The typical rooms' view areas, by sheet.
    room_view_areas: BTreeMap<String, Vec<[f64; 4]>>,
    /// The legend rows read.
    rows: Vec<(String, super::dampers::LegendEntry)>,
    /// The scheduled marks and what they are.
    scheduled: BTreeMap<String, String>,
    /// The sheets read.
    sheets: Vec<DocObjectSheet>,
    /// Objects tagged by a keynote, by kind.
    tagged_by_keynote: BTreeMap<String, usize>,
    /// Objects no registration places, by kind.
    unplaced: BTreeMap<String, (u32, String, String)>,
    /// Sheets with no registration, by objects.
    unregistered: BTreeMap<String, usize>,
    /// Objects the model already held, by kind.
    already: BTreeMap<String, usize>,
    /// What each object connects to.
    connected: BTreeMap<String, (String, String, Option<(String, String)>)>,
    /// The objects the model holds.
    existing: Vec<(String, String, String, cadaddy_geom::Vec2, String)>,
    /// What the notes call for at hosts.
    host_calls: Vec<Value>,
    /// Objects hosted by a keynote.
    keynote_hosted: usize,
    /// Marks read before deduplication.
    marks_read: usize,
    /// The counts the notes name, by kind.
    named: BTreeMap<String, (u32, String, String, String, String, Option<u32>)>,
    /// Calls with no host.
    no_host: Vec<Value>,
    /// Notes that call for nothing.
    not_calls: BTreeMap<String, String>,
    /// The general notes read.
    notes: Vec<(String, String, String)>,
    /// The panels the schedules name.
    panels: Vec<String>,
    /// What the notes call for per room.
    room_calls: Vec<(String, u32, String, String, String, String, Vec<usize>)>,
    /// The rooms read.
    rooms: Vec<(String, String, Vec<cadaddy_geom::Vec2>)>,
    /// The notes' rules over all objects of a kind.
    rules_over_all: BTreeMap<String, String>,
    /// The typical rooms' keynote objects.
    typical: Vec<super::doc_objects::Found>,
    /// Typical rooms' objects read.
    typical_read: usize,
    /// The lowest level.
    lowest: String,
    /// The kinds the objects found mark.
    marked: BTreeSet<String>,
    /// Counts the notes give that differ from the objects marked.
    note_counts_differ: Vec<Value>,
    /// Objects proposed by the notes.
    proposed: Vec<String>,
    /// Proposed objects not placed.
    proposed_not_placed: Vec<Value>,
    /// The count RFIs asked.
    count_rfis: Vec<String>,
    /// Rooms the notes call for objects in.
    rooms_called: Vec<Value>,
    /// Boxes made, by kind.
    boxes: BTreeMap<String, usize>,
    /// Objects built by kind and how.
    by_kind: BTreeMap<String, BTreeMap<String, usize>>,
    /// Circuits inferred for objects.
    circuits_inferred: Vec<String>,
    /// The objects listed for the result.
    listed: Vec<Value>,
    /// Equipment new to the spec.
    new_equipment: BTreeSet<String>,
    /// Receptacles fixed.
    receptacle_fixes: Vec<(cadaddy_doc::Handle, String, String, String, String, String)>,
    /// Receptacles built.
    receptacles_built: usize,
    /// Whether the fire alarm sheets show remote tests.
    remote_tests: bool,
    /// Objects only a rule places.
    rule_only: Vec<String>,
    /// Site objects' tags.
    site_tags: BTreeSet<String>,
    /// The rule an uncircuited object's power is inferred by.
    uncircuited: super::provenance::PracticeRule,
    /// Objects asked of no drawn object.
    unfound: Vec<String>,
    /// Objects with no power.
    unpowered: Vec<String>,
    /// The load summaries.
    loads: Vec<cadaddy_walk3d::LoadSummary>,
    /// The typical rooms' load checks.
    load_checks: Vec<Value>,
    /// The typical rooms' objects built, by kind.
    typical_built: BTreeMap<String, usize>,
}

pub(super) fn doc_objects_step(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    result: &mut Value,
) -> crate::Result<()> {
    use super::doc_objects::{self as dob};

    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let r = dob::rules();
    let mut st = DocObjects { sp, ..Default::default() };
    doc_objects_legends(s, job, pages, r, &mut st)?;
    doc_objects_sheets_read(place, r, &mut st)?;
    doc_objects_placed_once(s, job, r, &mut st)?;
    doc_objects_notes_called(s, r, &mut st)?;
    doc_objects_counts_against_notes(r, &mut st)?;
    doc_objects_built(s, result, r, &mut st)?;
    doc_objects_typical_and_hosts(s, job, r, &mut st)?;
    doc_objects_findings(job, result, &mut st)?;
    Ok(())
}

/// The sheets the documented objects are read off and their legends' rows, schedules and room views (a
/// step of [`doc_objects_step`]).
fn doc_objects_legends(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    r: &'static super::doc_objects::Rules,
    st: &mut DocObjects,
) -> Result<()> {
    use super::doc_objects::{self as dob};
    use cadaddy_geom::Vec2;

    type Sheet = DocObjectSheet;
    let DocObjects {
        sp,
        upf,
        found,
        legend_pages,
        legend_used,
        of_other_schedules,
        own_rows,
        read_by_sheet,
        room_view_areas,
        rows,
        scheduled,
        sheets,
        tagged_by_keynote,
        unplaced,
        unregistered,
        ..
    } = st;
    // A build run again: this step's own elements of the last run go first.
    sp.mep.equipment.retain(|e| !e.properties.contains_key("DOC_OBJECT"));
    *upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let all_refs = job_sheet_refs(job);
    // Every plan (a site plan's marks can't be placed on a level, but they count a class only a
    // note names).
    // The trades the classes are tagged on, and the general and low-voltage letters.
    let trades: BTreeSet<&str> =
        r.classes.iter().flat_map(|c| std::iter::once(c.trade.as_str()).chain(c.tag_trades.iter().map(String::as_str))).collect();
    let wanted = |dsc: &str| {
        let t = dob::trade_of_discipline(dsc);
        trades.contains(t) || t == "electrical" || matches!(dsc.trim().to_ascii_uppercase().chars().next(), Some('G' | 'L'))
    };
    let refs: Vec<super::printmep::SheetRef> = all_refs
        .iter()
        .filter(|r| (r.kind.contains("plan") || super::printmep::building_level(&r.level)) && wanted(&r.discipline))
        .take(r.max_sheets.max(1))
        .cloned()
        .collect();
    *sheets = {
        let d = s.doc()?;
        let attribs = attribute_texts(d);
        refs.into_iter()
            .map(|r| {
                let sub = super::printmep::sheet_drawing(d, &r);
                let mut texts = cadaddy_mepfix::sheet_facts::texts(&sub);
                texts.extend(block_texts(&sub));
                let [x0, y0, x1, y1] = r.view.unwrap_or(r.rect);
                let inside = |p: Vec2| p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1);
                for a in attribs.iter().filter(|a| inside(a.at)) {
                    if !texts.iter().any(|t| t.value == a.value && (t.at - a.at).len() < 0.1 * a.height) {
                        texts.push(a.clone());
                    }
                }
                let segs = super::keynotes::sheet_segments(&sub, r.view.unwrap_or(r.rect));
                let rounds = sub
                    .model
                    .iter()
                    .filter_map(|e| match &e.kind {
                        cadaddy_doc::EntityKind::Circle(c) => Some((c.center.xy(), c.radius)),
                        _ => None,
                    })
                    .take(200_000)
                    .collect();
                Sheet { r, texts, segs, rounds }
            })
            .collect()
    };
    // The legends and abbreviation lists, each with its sheet's discipline: the plans' own, each
    // discipline's legend sheets, the electrical pages.
    *rows = Vec::new();
    let mut disciplines: BTreeSet<String> = all_refs.iter().map(|r| r.discipline.to_ascii_uppercase()).collect();
    disciplines.insert("G".into());
    *legend_pages = Vec::new();
    for dsc in &disciplines {
        for (number, sub) in non_plan_pages(job, dsc) {
            legend_pages.push((dsc.clone(), number, cadaddy_mepfix::sheet_facts::texts(&sub)));
        }
    }
    for (number, sub) in pages {
        if !legend_pages.iter().any(|(_, n, _)| n == number) {
            legend_pages.push(("E".into(), number.clone(), cadaddy_mepfix::sheet_facts::texts(sub)));
        }
    }
    *own_rows = BTreeMap::new();
    for sh in sheets.iter() {
        let mut mine = super::dampers::legend(&sh.texts, &sh.r.number);
        mine.extend(dob::legend_rows(&sh.texts, &sh.r.number));
        for e in &mine {
            rows.push((sh.r.discipline.clone(), e.clone()));
        }
        own_rows.insert(sh.r.number.clone(), mine);
    }
    for (dsc, number, texts) in legend_pages.iter() {
        for e in super::dampers::legend(texts, number).into_iter().chain(dob::legend_rows(texts, number)) {
            rows.push((dsc.clone(), e));
        }
    }
    rows.truncate(40_000);
    // The marks the set's schedules list (an air device schedule's `SD-5`, `SD-6`): a plan's tag
    // of one is that schedule's item, not the object a legend gives its code (`SD`, a duct
    // detector's symbol).
    *scheduled = BTreeMap::new();
    for texts in legend_pages.iter().map(|(_, _, t)| t).chain(sheets.iter().map(|sh| &sh.texts)) {
        for (k, title) in dob::schedule_marks(texts) {
            scheduled.entry(k).or_insert(title);
        }
    }
    *of_other_schedules = BTreeMap::new();
    *legend_used = rows
        .iter()
        .filter(|(_, e)| dob::class_of(&e.meaning).is_some())
        .take(100)
        .map(|(d, e)| json!({"sheet": e.sheet, "discipline": d, "code": e.code, "meaning": e.meaning, "class": dob::class_of(&e.meaning).map(|c| c.kind.clone())}))
        .collect();
    // The typical rooms' views (an enlarged unit plan's): their keynote markers are read below,
    // into every room of the view's type, never put where the sheet's registration takes them.
    *room_view_areas = {
        let numbers: BTreeSet<String> =
            sheets.iter().filter(|sh| !super::keynotes::lists(&sh.texts).is_empty()).map(|sh| sheet_key(&sh.r.number)).collect();
        room_view_regions(s.doc()?, job, &numbers)
    };
    // The objects, onto their levels' plans.
    *found = Vec::new();
    *unregistered = BTreeMap::new();
    *read_by_sheet = Vec::new();
    // class → (marks, sheet, source) on plans of no level (a site plan).
    *unplaced = BTreeMap::new();
    // class → keynote markers beside another object's tag (that object, described).
    *tagged_by_keynote = BTreeMap::new();
    Ok(())
}

/// Each sheet's documented objects read off its legend's symbols and keynotes (a step of
/// [`doc_objects_step`]).
fn doc_objects_sheets_read(
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    r: &'static super::doc_objects::Rules,
    st: &mut DocObjects,
) -> Result<()> {
    use super::doc_objects::{self as dob, Found, How};
    use cadaddy_geom::Vec2;

    let DocObjects {
        sp,
        found,
        of_other_schedules,
        own_rows,
        read_by_sheet,
        room_view_areas,
        rows,
        scheduled,
        sheets,
        tagged_by_keynote,
        unplaced,
        unregistered,
        ..
    } = st;
    for sh in sheets.iter() {
        let mut levels = vec![sh.r.level.clone()];
        for l in &sh.r.levels {
            if !levels.iter().any(|x| x.eq_ignore_ascii_case(l)) {
                levels.push(l.clone());
            }
        }
        // (sheet point, how, code, number, meaning, source, keynote) of each mark.
        let mut marks: Vec<(Vec2, How, String, String, String, String, Option<(String, String)>, &'static dob::Class)> = Vec::new();
        let known = |c: &str| {
            dob::meaning(c, &sh.r.number, &sh.r.discipline, &rows)
                .and_then(|e| dob::class_of(&e.meaning))
                .is_some_and(|k| k.from_tags && dob::tagged_on(k, &sh.r.discipline))
        };
        let mine = own_rows.get(&sh.r.number).cloned().unwrap_or_default();
        // Every tag of the sheet a legend gives a meaning (another step's objects too): a keynote
        // marker beside one describes that object (`RATED DAMPER …` beside an `FSD` tag).
        let any_code = |c: &str| dob::meaning(c, &sh.r.number, &sh.r.discipline, &rows).is_some();
        let described: Vec<(Vec2, f64, String)> = super::dampers::tags(&sh.texts, &sh.segs, &sh.rounds, &mine, &any_code)
            .into_iter()
            .filter_map(|g| dob::meaning(&g.code, &sh.r.number, &sh.r.discipline, &rows).map(|e| (g.at, g.height, e.meaning.to_ascii_uppercase())))
            .collect();
        let lists = super::keynotes::lists(&sh.texts);
        let mut ktags: Vec<(String, String, Vec2)> = Vec::new();
        let in_room_view = |p: Vec2| {
            room_view_areas
                .get(&sheet_key(&sh.r.number))
                .is_some_and(|rs| rs.iter().any(|r| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3]))
        };
        for list in &lists {
            let me = super::keynotes::subject(list);
            let others: Vec<String> = lists.iter().map(super::keynotes::subject).filter(|w| *w != me && !w.is_empty()).collect();
            for (num, at) in super::keynotes::tags(&sh.texts, &sh.segs, &[], &sh.rounds, &others, list) {
                let Some(n) = list.notes.iter().find(|n| n.number == num) else { continue };
                let at = Vec2::new(at[0], at[1]);
                ktags.push((num.clone(), n.text.clone(), at));
                // (A typical room's view's marker: read into its rooms below.)
                if in_room_view(at) {
                    continue;
                }
                // A keynote calling for one of its trade's classes (not a rule over all of them):
                // its count of objects at each of its markers.
                let Some(named) = dob::note_objects(&n.text).into_iter().find(|x| !x.all && dob::tagged_on(x.class, &sh.r.discipline)) else {
                    continue;
                };
                let reach = r.tag_reach_ft.max(1.0) * list.number_h.max(0.1);
                if described.iter().any(|(p, h, m)| (*p - at).len() <= reach.max(r.tag_reach_ft * h) && dob::same_noun(named.class, m)) {
                    *tagged_by_keynote.entry(named.class.kind.clone()).or_default() += 1;
                    continue;
                }
                for k in 0..named.count {
                    marks.push((
                        at + Vec2::new(0.0, f64::from(k) * 0.5 * list.number_h.max(0.1)),
                        How::Keynote,
                        String::new(),
                        String::new(),
                        n.text.chars().take(KEYNOTE_TEXT_CHARS).collect(),
                        format!("{} keynote {num}", sh.r.number),
                        Some((num.clone(), n.text.chars().take(KEYNOTE_TEXT_CHARS).collect())),
                        named.class,
                    ));
                }
            }
        }
        for tag in super::dampers::tags(&sh.texts, &sh.segs, &sh.rounds, &mine, &known) {
            let Some(e) = dob::meaning(&tag.code, &sh.r.number, &sh.r.discipline, &rows) else { continue };
            let Some(class) = dob::class_of(&e.meaning).filter(|c| c.from_tags && dob::tagged_on(c, &sh.r.discipline)) else { continue };
            if let Some(title) = dob::of_another_schedule(&tag.code, &tag.number, class, &scheduled) {
                *of_other_schedules.entry(format!("{}-{} ({title})", tag.code, tag.number)).or_default() += 1;
                continue;
            }
            let keynote = ktags
                .iter()
                .filter(|(_, _, at)| (*at - tag.at).len() < r.tag_reach_ft.max(1.0) * tag.height)
                .min_by(|a, b| (a.2 - tag.at).len().total_cmp(&(b.2 - tag.at).len()))
                .map(|(n, t, _)| (n.clone(), t.chars().take(KEYNOTE_TEXT_CHARS).collect()));
            marks.push((
                tag.points_to.unwrap_or(tag.at),
                How::Tag,
                tag.code.clone(),
                tag.number.clone(),
                e.meaning.clone(),
                format!("{} legend: {} = {}", e.sheet, e.code, e.meaning),
                keynote,
                class,
            ));
        }
        let mut by_class: BTreeMap<String, usize> = BTreeMap::new();
        for m in &marks {
            *by_class.entry(format!("{} {}", m.1.label(), m.7.kind)).or_default() += 1;
        }
        if !by_class.is_empty() {
            read_by_sheet.push(json!({"sheet": sh.r.number, "level": sh.r.level, "marks": by_class}));
        }
        let placed_level = super::printmep::building_level(&sh.r.level);
        for (at, how, code, number, meaning, source, keynote, class) in marks {
            if !placed_level {
                // A site plan's mark: it counts its class, placed by the notes below.
                let e = unplaced.entry(class.kind.clone()).or_insert((0, sh.r.number.clone(), source.clone()));
                e.0 += 1;
                continue;
            }
            for lc in &levels {
                let level = super::printmep::level_name(lc);
                let Some(sim) = place.and_then(|p| p([at.x, at.y], &level)) else {
                    *unregistered.entry(format!("{} on {level}", sh.r.number)).or_default() += 1;
                    continue;
                };
                let q = sim.apply([at.x, at.y]);
                let on = Vec2::new(q[0], q[1]);
                let by_region = sp.levels.iter().find(|l| {
                    l.region.is_some_and(|g| on.x >= g[0].min(g[2]) && on.x <= g[0].max(g[2]) && on.y >= g[1].min(g[3]) && on.y <= g[1].max(g[3]))
                });
                found.push(Found {
                    kind: class.kind.clone(),
                    how,
                    sheet: sh.r.number.clone(),
                    enlarged: sh.r.kind == "enlarged_plan" || sim.scale() < 0.8,
                    level: by_region
                        .or_else(|| sp.levels.iter().find(|l| same_level_name(&l.name, &level)))
                        .map_or(level.clone(), |l| l.name.clone()),
                    code: code.clone(),
                    number: number.clone(),
                    meaning: meaning.clone(),
                    source: source.clone(),
                    at: on,
                    keynote: keynote.clone(),
                    ..Found::default()
                });
            }
        }
    }
    Ok(())
}

/// The typical rooms' keynote objects added, the objects deduplicated and paired with what the
/// model already holds, the rooms and the general notes read (a step of [`doc_objects_step`]).
fn doc_objects_placed_once(s: &mut Session, job: &mut GuidedJob, r: &'static super::doc_objects::Rules, st: &mut DocObjects) -> Result<()> {
    use super::doc_objects::{self as dob, Found, How};
    use cadaddy_geom::Vec2;

    let DocObjects {
        sp,
        upf,
        found,
        legend_pages,
        sheets,
        already,
        connected,
        existing,
        marks_read,
        named,
        not_calls,
        notes,
        panels,
        room_calls,
        rooms,
        rules_over_all,
        typical,
        typical_read,
        ..
    } = st;
    let upf = *upf;
    // A keynote marker in a typical room's view (an enlarged unit plan's range receptacle note):
    // its object in every room of the view's type, at the marker there (Q6547).
    *typical = typical_keynote_objects(s.doc()?, job);
    for f in typical.iter_mut() {
        if let Some(l) = sp.levels.iter().find(|l| same_level_name(&l.name, &f.level)) {
            f.level = l.name.clone();
        }
    }
    *typical_read = typical.len();
    found.extend(std::mem::take(typical));
    *marks_read = found.len();
    *found = dob::dedupe(std::mem::take(found), r.dedupe_ft * upf);
    // What the model already has: a built element there naming the same class (another step's),
    // by its kind or its type's words, its own or the plan element's it was built from, or its
    // type's row in the fixture schedule (a luminaire whose type the schedule calls an exit sign).
    // (kind, words, level, point, type mark)
    let schedule: BTreeMap<String, String> = sp
        .mep
        .fixture_schedule
        .iter()
        .take(2_000)
        .filter(|t| !t.tag.trim().is_empty())
        .map(|t| (t.tag.trim().to_ascii_uppercase(), format!("{} {}", t.description, t.installation)))
        .collect();
    // The spec's equipment by its tag: its kind and title (a site plan's charger is built as
    // `equipment`; its spec row says it is an `ev_charger`, `EV CHARGER`).
    let equipment_words: BTreeMap<String, String> = sp
        .mep
        .equipment
        .iter()
        .take(200_000)
        .filter(|e| !e.tag.trim().is_empty())
        .map(|e| (e.tag.trim().to_ascii_uppercase(), format!("{} {}", e.kind.replace('_', " "), e.title)))
        .collect();
    *existing = {
        let d = s.doc()?;
        let text_of = |e: &cadaddy_doc::Entity, k: &str| cadaddy_doc::props::read(&e.common.xdata).get(k).map(|p| p.text()).unwrap_or_default();
        let words_of = |e: &cadaddy_doc::Entity| {
            ["type", "fixture_description", "description", "legend"]
                .iter()
                .map(|k| text_of(e, k))
                .filter(|t| !t.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        d.model
            .iter()
            .take(2_000_000)
            .filter(|e| super::wallgen::made_as(e).is_some())
            .filter_map(|e| {
                let source = super::bimlook::made_source(e).and_then(|h| d.model.get(h));
                let kind = super::elemprops::element_kind(e)?;
                let kind = super::elemprops::reported_kind(e, kind);
                let mut ty = words_of(e);
                if let Some(x) = source {
                    ty = format!("{ty} {}", words_of(x));
                }
                if let Some(w) = super::bimlook::made_tag(e, "tag").and_then(|t| equipment_words.get(&t.trim().to_ascii_uppercase())) {
                    ty = format!("{ty} {w}");
                }
                // Its type's schedule row.
                let marks: Vec<String> = [Some(e), source]
                    .into_iter()
                    .flatten()
                    .flat_map(|x| {
                        let tag = super::bimlook::made_tag(x, "tag").map(str::to_string).unwrap_or_default();
                        [tag, text_of(x, "type_mark"), text_of(x, "type"), text_of(x, "mark")]
                    })
                    .map(|t| t.trim().to_ascii_uppercase())
                    .filter(|t| !t.is_empty())
                    .collect();
                let scheduled = marks.iter().find(|m| schedule.contains_key(m.as_str())).cloned();
                if let Some(row) = scheduled.as_ref().and_then(|m| schedule.get(m)) {
                    ty = format!("{ty} {row}");
                }
                if !r.classes.iter().any(|c| dob::is_class(c, &kind, &ty)) {
                    return None;
                }
                let level = super::elemprops::level_of(e)?;
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                if b.is_empty() {
                    return None;
                }
                let mark = scheduled.unwrap_or_else(|| {
                    ["type_mark", "type"]
                        .iter()
                        .flat_map(|k| std::iter::once(text_of(e, k)).chain(source.map(|x| text_of(x, k))))
                        .map(|t| t.trim().to_string())
                        .find(|t| !t.is_empty() && t.len() <= r.legend_code_chars.max(1) + 2 && !t.contains(' '))
                        .unwrap_or_default()
                });
                Some((kind, ty, level, b.center() - super::bspec::stacked_by(e), mark))
            })
            .take(200_000)
            .collect()
    };
    // Each object read to the one the model has there, nearest first, each used once: a keynote
    // calling for two where the plan already draws one adds one.
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, f) in found.iter().enumerate() {
        let Some(class) = dob::class_by_kind(&f.kind) else { continue };
        // A keynote's marker stands off its object (on a leader): a wider reach.
        let reach = if f.how == How::Keynote { r.keynote_reach_ft.max(r.existing_reach_ft) } else { r.existing_reach_ft } * upf;
        for (j, (k, ty, l, at, _)) in existing.iter().enumerate() {
            let dd = (*at - f.at).len();
            if dd <= reach && same_level_name(l, &f.level) && dob::is_class(class, k, ty) {
                pairs.push((dd, i, j));
            }
            if pairs.len() >= 200_000 {
                break;
            }
        }
    }
    // A luminaire and the parts built for it (its box, its twin) are one object there.
    let same = dob::places(&existing.iter().map(|(_, _, l, at, _)| (l.as_str(), *at)).collect::<Vec<_>>(), r.dedupe_ft * upf);
    let there = dob::pair_nearest(pairs, found.len(), &same);
    // The ones a keynote calls for beside one the model has: the same keynote's type (a note
    // sending the reader to the fixture schedule, beside its exit sign).
    let marker_reach = upf;
    let typed: Vec<(String, String, String, Vec2, String)> = found
        .iter()
        .zip(&there)
        .filter(|(f, t)| f.how == How::Keynote && t.is_some())
        .filter_map(|(f, t)| {
            let mark = existing.get((*t)?)?.4.clone();
            let n = f.keynote.as_ref().map(|k| k.0.clone()).unwrap_or_default();
            (!mark.is_empty()).then(|| (f.sheet.clone(), n, f.level.clone(), f.at, mark))
        })
        .collect();
    *already = BTreeMap::new();
    let mut kept: Vec<Found> = Vec::new();
    for (mut f, t) in std::mem::take(found).into_iter().zip(there) {
        if t.is_some() {
            *already.entry(f.kind.clone()).or_default() += 1;
            continue;
        }
        if f.how == How::Keynote {
            let n = f.keynote.as_ref().map(|k| k.0.clone()).unwrap_or_default();
            if let Some(x) = typed.iter().find(|x| x.0 == f.sheet && x.1 == n && x.2 == f.level && (x.3 - f.at).len() <= marker_reach) {
                f.type_mark = x.4.clone();
            }
        }
        kept.push(f);
    }
    *found = kept;
    *rooms = {
        let d = s.doc()?;
        super::bspec::room_elements(d)
            .into_iter()
            .map(|rm| {
                let off = d.model.get(rm.handle).map_or(Vec2::ZERO, |e| super::bspec::stacked_by(e));
                let name = match &rm.number {
                    Some(n) if !rm.name.contains(n.as_str()) => format!("{} {n}", rm.name),
                    _ => rm.name.clone(),
                };
                (rm.level, name, rm.outline.iter().map(|p| *p - off).collect())
            })
            .collect()
    };
    // The notes naming the classes: the electrical, fire alarm and low-voltage pages' and plans'
    // keynotes and general notes; and the panel schedules' circuits naming one.
    let is_plan = |k: &str| matches!(k, "plan" | "enlarged_plan");
    let level_of_sheet = |number: &str| {
        job.sheet_regions
            .iter()
            .find(|g| g.number.eq_ignore_ascii_case(number) && is_plan(&g.kind) && g.not_built.is_empty())
            .map(|g| super::printmep::level_name(&g.level))
            .unwrap_or_default()
    };
    let connecting = |dsc: &str| matches!(dob::trade_of_discipline(dsc), "electrical" | "fire alarm" | "low voltage");
    *notes = Vec::new();
    let note_sources = legend_pages
        .iter()
        .filter(|(d, _, _)| connecting(d))
        .map(|(_, n, t)| (n.clone(), t))
        .chain(sheets.iter().filter(|sh| connecting(&sh.r.discipline)).map(|sh| (sh.r.number.clone(), &sh.texts)));
    for (number, texts) in note_sources {
        let level = level_of_sheet(&number);
        for list in
            super::keynotes::lists(texts).into_iter().chain(super::keynotes::lists_under(texts, |u| u.contains("NOTES") && !u.contains("KEYNOTES")))
        {
            for n in list.notes {
                if !notes.iter().any(|(sn, _, t)| *sn == number && *t == n.text) {
                    notes.push((number.clone(), level.clone(), n.text));
                }
            }
        }
    }
    notes.truncate(20_000);
    *panels = sp.mep.panel_schedules.iter().map(|p| p.panel.clone()).collect();
    // class → (count, via, sheet, level, text, the count the note gives in words): the note
    // giving it the most.
    *named = BTreeMap::new();
    // class → (via, the note): what connects it, for the ones the plans mark too.
    *connected = BTreeMap::new();
    // class → the notes speaking of every one there is (a rule, no new object).
    *rules_over_all = BTreeMap::new();
    // class → the notes naming it that call for none (how to wire the ones there are).
    *not_calls = BTreeMap::new();
    // The notes calling for a class in every room of a type: (class, count each, via, sheet,
    // the note, the type's words, the rooms).
    *room_calls = Vec::new();
    Ok(())
}

/// What the notes call for (by host, by room, over all), and the objects no sheet places (a step
/// of [`doc_objects_step`]).
fn doc_objects_notes_called(s: &mut Session, r: &'static super::doc_objects::Rules, st: &mut DocObjects) -> Result<()> {
    use super::doc_objects::{self as dob, Found, How};

    let DocObjects {
        sp,
        upf,
        found,
        unplaced,
        connected,
        existing,
        host_calls,
        keynote_hosted,
        named,
        no_host,
        not_calls,
        notes,
        panels,
        room_calls,
        rooms,
        rules_over_all,
        lowest,
        marked,
        note_counts_differ,
        proposed,
        proposed_not_placed,
        ..
    } = st;
    let upf = *upf;
    // The model's objects a note can put a class's object at (the outlet a wireless access point
    // goes over), read once a note names one (fix-note-device-per-instance).
    let keynote_host = |f: &Found| {
        f.keynote
            .as_ref()
            .filter(|_| f.how == How::Keynote)
            .and_then(|(_, t)| dob::note_objects(t).into_iter().find(|n| n.class.kind == f.kind))
            .and_then(|n| n.host)
    };
    // (a host rule speaks of every host of a kind, or of the ones in rooms of a type)
    let host_rule = |h: &dob::Host| h.each || !h.rooms.is_empty();
    let hosts: Vec<HostEl> = if notes.iter().any(|(_, _, t)| dob::note_objects(t).iter().any(|n| n.calls && n.host.as_ref().is_some_and(host_rule)))
        || found.iter().any(|f| keynote_host(f).is_some())
    {
        model_hosts(s.doc()?, &sp, upf, &rooms)
    } else {
        Vec::new()
    };
    // A keynote's object its note puts at a host (`… ACCESS POINT MOUNTED OVER OUTLET`): at the
    // nearest such host by its marker in its own room (fix-note-device-per-instance).
    *keynote_hosted = if hosts.is_empty() { 0 } else { keynote_objects_to_hosts(found, &hosts, &rooms, r.keynote_reach_ft.max(0.0) * upf, upf) };
    *host_calls = Vec::new();
    *no_host = Vec::new();
    for (number, level, text) in notes.iter() {
        for nm in dob::note_objects(text) {
            let (class, n, via) = (nm.class, nm.count, nm.via);
            let cite = format!("{number} note: {}", text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>());
            if !via.is_empty() {
                let pc = circuit_of(text, &panels);
                connected.entry(class.kind.clone()).or_insert((via.to_string(), cite.clone(), pc));
            }
            if nm.all {
                rules_over_all.entry(class.kind.clone()).or_insert(cite);
                continue;
            }
            // A note saying how to wire or build the ones there are (`CIRCUIT EXIT SIGNS TO …`)
            // calls for none (Q6361): its connection is kept above for the ones the plans draw.
            if !nm.calls {
                not_calls.entry(class.kind.clone()).or_insert(cite);
                continue;
            }
            // `… MOUNTED OVER THE LOW VOLTAGE OUTLET IN EACH GUEST ROOM`: one at each such host
            // the model has, where it stands; a room of the type with none of them, one in the
            // room as below. A note whose hosts the model hasn't is listed and read on as a note
            // naming the class (fix-note-device-per-instance).
            if let Some(h) = nm.host.as_ref().filter(|h| host_rule(h)) {
                let placed = place_at_hosts(&HostCall { class, n, host: h, level, number, cite: &cite, via }, &hosts, &rooms, &existing, found, upf);
                if ["placed", "already_there"].iter().any(|k| placed.get(*k).and_then(Value::as_u64).unwrap_or(0) > 0) {
                    if host_calls.len() < 100 {
                        host_calls.push(placed);
                    }
                    continue;
                }
                if no_host.len() < 100 && !no_host.iter().any(|v| v["note"] == json!(cite)) {
                    no_host.push(placed);
                }
            }
            // `IN EACH GUEST SUITE`: one (or the note's count) in every room of that type.
            let hits = dob::rooms_of_type(&nm.rooms, &rooms);
            if !hits.is_empty() {
                if !room_calls.iter().any(|c| c.0 == class.kind && c.6 == hits) && room_calls.len() < 200 {
                    room_calls.push((class.kind.clone(), n, via.to_string(), number.clone(), cite, nm.rooms.join(" "), hits));
                }
                continue;
            }
            let e = named.entry(class.kind.clone()).or_insert((0, via.to_string(), number.clone(), level.clone(), cite.clone(), nm.given));
            // The note connecting it first (a note merely naming it says nothing of it), then the
            // larger count.
            if (!via.is_empty() && e.1.is_empty()) || (n > e.0 && via.is_empty() == e.1.is_empty()) {
                *e = (n, via.to_string(), number.clone(), level.clone(), cite, nm.given);
            }
        }
    }
    // A site plan's marks of a class a note names give its count.
    for (kind, (n, sheet, src)) in unplaced.iter() {
        if let Some(e) = named.get_mut(kind)
            && *n > e.0
        {
            e.0 = (*n).min(r.max_note_count.max(1));
            e.4 = format!("{} ({n} marks on {sheet}: {src})", e.4);
        }
    }
    // A class nothing marks (or only a note names): the note's count, proposed, on its sheet's
    // level (any level for a general note), each in a room of the class's own by trade practice;
    // with no such room, listed for review and not built (Q6290; never beside a panel or at the
    // plan's middle: fix-objects-far-outside-building).
    *marked = found.iter().map(|f| f.kind.clone()).collect();
    *lowest = sp
        .levels
        .iter()
        .min_by(|a, b| {
            (plan_region_of(a.region).is_none(), a.elevation_ft)
                .partial_cmp(&(plan_region_of(b.region).is_none(), b.elevation_ft))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|l| l.name.clone())
        .unwrap_or_else(|| "Level 1".into());
    *proposed = Vec::new();
    *proposed_not_placed = Vec::new();
    // A class the plans draw is counted from the plans: a note naming it proposes none of it
    // (fix-note-proposal-beside-drawn-devices). A note giving a count of its own that the
    // drawn count isn't is a question for review, never more objects.
    *note_counts_differ = Vec::new();
    Ok(())
}

/// The counts the notes give against the objects marked, the room calls, the vias (a step of
/// [`doc_objects_step`]).
fn doc_objects_counts_against_notes(r: &'static super::doc_objects::Rules, st: &mut DocObjects) -> Result<()> {
    use super::doc_objects::{self as dob, Found, How};
    use cadaddy_geom::Vec2;

    let DocObjects {
        sp,
        upf,
        found,
        already,
        connected,
        existing,
        named,
        room_calls,
        rooms,
        lowest,
        marked,
        note_counts_differ,
        proposed,
        proposed_not_placed,
        count_rfis,
        rooms_called,
        ..
    } = st;
    let upf = *upf;
    for (kind, (n, via, number, level, cite, given)) in named.iter() {
        let Some(class) = dob::class_by_kind(kind) else { continue };
        // (the note's level's when its sheet has one; a general note's, the whole set's)
        let on_level = |l: &str| level.is_empty() || same_level_name(l, level);
        // The objects of the class the model has (a run whose words name it, a note's stub-up
        // to the chargers, is none), an object and its parts in one place counted once; with
        // the marks read not paired with one of them.
        let objects: Vec<(&str, Vec2)> = existing
            .iter()
            .filter(|(k, ty, _, _, _)| !dob::is_run_kind(k) && dob::is_class(class, k, ty))
            .map(|(_, _, l, at, _)| (l.as_str(), *at))
            .collect();
        let places = dob::places(&objects, r.dedupe_ft * upf);
        let modelled: BTreeSet<usize> = objects.iter().zip(&places).filter(|((l, _), _)| on_level(l)).map(|(_, p)| *p).collect();
        let drawn = found.iter().filter(|f| f.kind == *kind && f.how != How::Note && on_level(&f.level)).count() + modelled.len();
        let any_drawn = marked.contains(kind) || already.contains_key(kind) || !objects.is_empty();
        if any_drawn {
            if let Some(g) = given.filter(|g| drawn > 0 && usize::try_from(*g).ok() != Some(drawn))
                && note_counts_differ.len() < MAX_NOTE_COUNT_RFIS
            {
                note_counts_differ.push(json!({
                    "kind": kind, "name": class.name, "note_count": g, "drawn": drawn, "level": level, "sheet": number, "note": cite,
                }));
            }
            continue;
        }
        // Only a connection note makes an object nothing draws (a note merely naming it is no
        // call for one).
        if via.is_empty() {
            continue;
        }
        // No plan draws where they go: each in a room of the kind's own by trade practice (a
        // range in a kitchen), one a room, never at a stand-in place (beside a panel, the plan's
        // middle: fix-objects-far-outside-building). The rest asked about.
        let fits = dob::place_rooms(class, &rooms, (!level.is_empty()).then_some(level.as_str()));
        let mut placed = 0u32;
        for i in fits {
            if placed >= *n {
                break;
            }
            let Some((room_level, name, outline)) = rooms.get(i) else { continue };
            if outline.len() < 3 {
                continue;
            }
            let held = |p: Vec2| cadaddy_geom::point_in_polygon(outline, p);
            if found.iter().any(|f| f.kind == *kind && same_level_name(&f.level, room_level) && held(f.at)) {
                continue;
            }
            let Some(mid) = cadaddy_geom::polygon_centroid(outline).filter(|c| held(*c)) else { continue };
            found.push(Found {
                kind: kind.clone(),
                how: How::Note,
                sheet: number.clone(),
                level: room_level.clone(),
                meaning: class.name.clone(),
                source: format!("{cite} (set in {name}: {})", class.place_source),
                at: mid,
                via: via.clone(),
                via_source: cite.clone(),
                ..Found::default()
            });
            placed += 1;
        }
        if placed > 0 {
            proposed.push(format!("{placed} {} ({cite})", class.name));
        }
        if placed < *n && proposed_not_placed.len() < 200 {
            let why = if class.place_words.is_empty() {
                format!(
                    "no plan draws where a {} goes and no room is its own by trade practice: its place is asked, never a stand-in one",
                    class.name
                )
            } else {
                format!(
                    "no plan draws where a {} goes and no room of its kind ({}) is free for it: its place is asked",
                    class.name,
                    class.place_words.join(", ")
                )
            };
            proposed_not_placed.push(json!({
                "kind": kind, "name": class.name, "count": *n - placed, "level": if level.is_empty() { lowest.clone() } else { level.clone() }, "sheet": number, "note": cite,
                "why": why,
            }));
        }
    }
    // Each note whose count isn't the drawn count: one review item, the plan's count built.
    *count_rfis = Vec::new();
    for v in note_counts_differ.iter() {
        let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let (name, note, sheet) = (text("name"), text("note"), text("sheet"));
        let (said, drawn) = (v["note_count"].as_u64().unwrap_or(0), v["drawn"].as_u64().unwrap_or(0));
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in format!("{}|{note}", text("kind")).bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-N{:08x}", h as u32);
        let kind = cadaddy_walk3d::RfiKind::Conflict;
        let rfi = cadaddy_walk3d::Rfi {
            id: id.clone(),
            kind: Some(kind),
            severity: kind.severity(),
            level: text("level"),
            sheets: if sheet.is_empty() { Vec::new() } else { vec![sheet.clone()] },
            about: format!("{name}: how many"),
            issue: format!("A note calls for {said} {name}(s); the plans draw {drawn}."),
            assumed: format!("The model has the {drawn} the plans draw, where they draw them; the note's {said} is kept here until answered."),
            proposed: Some(format!("Confirm the count: {drawn} as drawn, or show where the others go")),
            topic: "documented objects: note count against the plans".into(),
            sides: vec![
                cadaddy_walk3d::RfiSide { document: note.chars().take(KEYNOTE_TEXT_CHARS).collect(), says: format!("{said} {name}(s)") },
                cadaddy_walk3d::RfiSide { document: "the plans".into(), says: format!("{drawn} drawn") },
            ],
            ..cadaddy_walk3d::Rfi::default()
        };
        let room = sp.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS;
        match sp.rfis.iter_mut().find(|r| r.id == id) {
            Some(old) => {
                old.issue = rfi.issue;
                old.assumed = rfi.assumed;
                old.sides = rfi.sides;
            }
            None if room => sp.rfis.push(rfi),
            None => continue,
        }
        count_rfis.push(format!("{id}: {name}, the note {said}, the plans {drawn}"));
    }
    // A class a note calls for in every room of a type: in each such room the plans mark none of
    // and the model has none of, its place in the room not drawn.
    *rooms_called = Vec::new();
    for (kind, n, via, number, cite, type_words, hits) in room_calls.iter() {
        let Some(class) = dob::class_by_kind(kind) else { continue };
        let mut placed = 0usize;
        for &i in hits.iter().take(r.max_elements.max(1)) {
            let Some((level, name, outline)) = rooms.get(i) else { continue };
            if outline.len() < 3 {
                continue;
            }
            let held = |p: Vec2| cadaddy_geom::point_in_polygon(outline, p);
            if found.iter().any(|f| f.kind == *kind && same_level_name(&f.level, level) && held(f.at))
                || existing.iter().any(|(k, ty, l, at, _)| same_level_name(l, level) && held(*at) && dob::is_class(class, k, ty))
            {
                continue;
            }
            let Some(mid) = cadaddy_geom::polygon_centroid(outline).filter(|c| held(*c)).or_else(|| outline.first().copied()) else { continue };
            for k in 0..*n {
                found.push(Found {
                    kind: kind.clone(),
                    how: How::Rooms,
                    sheet: number.clone(),
                    level: level.clone(),
                    meaning: class.name.clone(),
                    source: format!("{cite} (in each {} room: {name})", type_words.to_ascii_lowercase()),
                    at: mid + Vec2::new(0.0, f64::from(k) * 2.0 * upf),
                    via: via.clone(),
                    via_source: if via.is_empty() { String::new() } else { cite.clone() },
                    ..Found::default()
                });
            }
            placed += 1;
        }
        if rooms_called.len() < 50 {
            rooms_called.push(json!({"kind": kind, "room_type": type_words, "rooms": hits.len(), "placed_in": placed, "each": n, "note": cite}));
        }
    }
    for f in found.iter_mut().filter(|f| f.via.is_empty()) {
        if let Some((via, cite, _)) = connected.get(&f.kind) {
            f.via = via.clone();
            f.via_source = cite.clone();
        }
    }
    found.truncate(r.max_elements.max(1));
    Ok(())
}

/// Each object built: its class, scope and host, its room and power, the site's and the ducts'
/// (a step of [`doc_objects_step`]).
fn doc_objects_built(s: &mut Session, result: &mut Value, r: &'static super::doc_objects::Rules, st: &mut DocObjects) -> Result<()> {
    use super::doc_objects::{self as dob, Found};
    use cadaddy_geom::Vec2;

    let DocObjects {
        sp,
        upf,
        found,
        legend_pages,
        sheets,
        panels,
        rooms,
        lowest,
        boxes,
        by_kind,
        circuits_inferred,
        listed,
        new_equipment,
        receptacle_fixes,
        receptacles_built,
        remote_tests,
        rule_only,
        site_tags,
        uncircuited,
        unfound,
        unpowered,
        loads,
        ..
    } = st;
    let upf = *upf;
    // A class mounted on the site (an EV charger, a site camera) is site work: on the slab level,
    // where its plan draws it, marked so, never a storey's equipment outside its walls
    // (fix-objects-far-outside-building).
    let slab = super::ugplan::slab_level(&sp).unwrap_or_else(|| lowest.clone());
    let on_site = |kind: &str| dob::class_by_kind(kind).is_some_and(|c| c.mount == "site");
    for f in found.iter_mut().filter(|f| on_site(&f.kind)) {
        f.level = slab.clone();
    }
    *site_tags = BTreeSet::new();
    // The ducts (a duct-mounted class sits in the nearest one).
    let duct_systems: BTreeSet<String> = sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Duct).map(|y| y.name.clone()).collect();
    let ducts: Vec<(String, Vec<Vec2>, [f64; 2], Vec<f64>, String)> = sp
        .mep
        .runs
        .iter()
        // A documented object is set in a duct a plan draws, never in one the build filled in.
        .filter(|r| duct_systems.contains(&r.system) && r.points.len() >= 2 && r.top_ft.is_none() && super::provenance::made_of_run(r).is_drawn())
        .map(|r| (r.level.clone(), r.points.iter().map(|p| Vec2::new(p[0], p[1])).collect(), r.size_in, r.bottoms_ft.clone(), r.system.clone()))
        .collect();
    // The fire alarm drawings: remote test stations shown.
    let fa_texts: Vec<String> = legend_pages
        .iter()
        .filter(|(d, _, _)| dob::trade_of_discipline(d) == "fire alarm")
        .flat_map(|(_, _, t)| t.iter().map(|x| x.value.clone()))
        .chain(
            sheets
                .iter()
                .filter(|sh| dob::trade_of_discipline(&sh.r.discipline) == "fire alarm")
                .flat_map(|sh| sh.texts.iter().map(|x| x.value.clone())),
        )
        .take(400_000)
        .collect();
    *remote_tests = dob::shows_remote_tests(&fa_texts);
    let room_at = |level: &str, p: Vec2| {
        rooms
            .iter()
            .filter(|(l, _, o)| same_level_name(l, level) && o.len() >= 3 && cadaddy_geom::point_in_polygon(o, p))
            .min_by(|a, b| cadaddy_geom::shoelace(&a.2).abs().total_cmp(&cadaddy_geom::shoelace(&b.2).abs()))
            .map(|(_, n, _)| n.clone())
            .unwrap_or_default()
    };
    // Whose work: the scope split for a class it names, else ours for the electrical, fire alarm
    // and low-voltage classes and the other trades' otherwise.
    let decisions: Vec<Value> = result["scope"]["decisions"].as_array().cloned().unwrap_or_default();
    let scope_of = |c: &dob::Class| {
        let key = if c.scope_kind.is_empty() { c.name.to_ascii_lowercase() } else { c.scope_kind.to_ascii_lowercase() };
        let dec = decisions.iter().find(|dcs| {
            dcs["class"].as_str().is_some_and(|k| {
                let k = k.to_ascii_lowercase();
                k == c.trade || key.contains(&k) || k.contains(&key)
            })
        });
        match dec.and_then(|d| d["by_others"].as_bool()) {
            Some(true) => format!("by others: {} (the scope split)", c.trade),
            Some(false) => "ours (the scope split)".to_string(),
            None if c.trade == "electrical" => "ours (electrical)".to_string(),
            None => format!("by others: {} (no scope split says ours)", c.trade),
        }
    };
    let used: BTreeSet<String> = sp.mep.equipment.iter().map(|e| e.tag.to_ascii_uppercase()).collect();
    *new_equipment = BTreeSet::new();
    let mut seq: BTreeMap<String, usize> = BTreeMap::new();
    *listed = Vec::new();
    *by_kind = BTreeMap::new();
    *boxes = BTreeMap::new();
    *unpowered = Vec::new();
    // Objects no note circuits, put on a spare of the nearest panel (Q6216, `E-UNCIRCUITED`).
    *uncircuited = super::provenance::rule("E-UNCIRCUITED");
    *circuits_inferred = Vec::new();
    let mut spares_taken: BTreeMap<String, usize> = BTreeMap::new();
    // Connections only a rule calls for (no document draws or names them): proposed.
    *rule_only = Vec::new();
    // The model's receptacles (handle, level, point, circuit, room): a typical room's keynote
    // object's receptacle is the one drawn at its marker, when there is one (Q6547).
    #[allow(clippy::type_complexity)]
    let receptacles: Vec<(cadaddy_doc::Handle, String, Vec2, String, String)> = if found.iter().any(|f| !f.typical.is_empty()) {
        let d = s.doc()?;
        d.model
            .iter()
            .take(2_000_000)
            .filter_map(|e| {
                let kind = super::elemprops::element_kind(e)?;
                if !super::elemprops::reported_kind(e, kind).to_ascii_lowercase().contains("receptacle") {
                    return None;
                }
                let level = super::elemprops::level_of(e)?;
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                if b.is_empty() {
                    return None;
                }
                let ps = cadaddy_doc::props::read(&e.common.xdata);
                let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
                Some((e.handle, level, b.center() - super::bspec::stacked_by(e), text("circuit"), text("room")))
            })
            .take(200_000)
            .collect()
    } else {
        Vec::new()
    };
    // Which object's receptacle note it is (`PROVIDE 30A 120V RECEPTACLE FOR RANGE` at a typical
    // room's marker), with the receptacle the note asks for.
    let asked_of = |f: &Found| {
        let class = dob::class_by_kind(&f.kind)?;
        let via = if f.via.is_empty() { class.connection.as_str() } else { f.via.as_str() };
        f.keynote
            .as_ref()
            .filter(|_| !f.typical.is_empty() && via == "power")
            .and_then(|(_, t)| super::keynotes::object_receptacle(t, &class.kind, &class.name).map(|rc| (rc, t.clone())))
    };
    // A typical room's view and keynote (one object in each room of its type).
    let view_of = |f: &Found| {
        format!("{} {}", f.typical.rsplit_once(", room ").map_or(f.typical.as_str(), |(v, _)| v), f.keynote.as_ref().map_or("", |k| k.0.as_str()))
    };
    // Each one's receptacle: the one drawn nearest its marker within reach, each once; in a room
    // whose copy of the view lies off (where the view's other rooms have theirs at the marker),
    // the room's own nearest within a wider reach. None found there: asked, never one more built.
    let mut drawn_of: Vec<Option<usize>> = vec![None; found.len()];
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    let asks: Vec<bool> = found.iter().map(|f| asked_of(f).is_some()).collect();
    let nearest = |f: &Found, reach: f64, own_room: bool, taken: &BTreeSet<usize>| {
        receptacles
            .iter()
            .enumerate()
            .filter(|(j, (_, l, p, _, room))| {
                !taken.contains(j) && same_level_name(l, &f.level) && (*p - f.at).len() <= reach && (!own_room || room.eq_ignore_ascii_case(&f.room))
            })
            .min_by(|a, b| (a.1.2 - f.at).len().total_cmp(&(b.1.2 - f.at).len()))
            .map(|(j, _)| j)
    };
    for (i, f) in found.iter().enumerate().filter(|(i, _)| asks.get(*i).copied().unwrap_or(false)) {
        if let Some(j) = nearest(f, r.receptacle_reach_ft.max(0.0) * upf, false, &taken) {
            taken.insert(j);
            if let Some(d) = drawn_of.get_mut(i) {
                *d = Some(j);
            }
        }
    }
    let views_drawn: BTreeSet<String> = found.iter().zip(&drawn_of).filter(|(_, d)| d.is_some()).map(|(f, _)| view_of(f)).collect();
    *unfound = Vec::new();
    for (i, f) in found.iter().enumerate().filter(|(i, _)| asks.get(*i).copied().unwrap_or(false)) {
        if drawn_of.get(i).is_some_and(Option::is_none) && views_drawn.contains(&view_of(f)) && !f.room.is_empty() {
            match nearest(f, RECEPTACLE_OWN_ROOM_REACH * r.receptacle_reach_ft.max(0.0) * upf, true, &taken) {
                Some(j) => {
                    taken.insert(j);
                    if let Some(d) = drawn_of.get_mut(i) {
                        *d = Some(j);
                    }
                }
                None => unfound.push(format!("{} {} ({})", f.level, f.room, view_of(f))),
            }
        }
    }
    // (the drawn receptacle, the object's tag and name, the note's rating and mounting, the note)
    *receptacle_fixes = Vec::new();
    *receptacles_built = 0usize;
    *loads = sp.mep.load_summaries.clone();
    for (fi, f) in found.iter().enumerate() {
        doc_object_built(
            r,
            fi,
            f,
            sp,
            upf,
            boxes,
            by_kind,
            circuits_inferred,
            &drawn_of,
            &ducts,
            listed,
            new_equipment,
            panels,
            receptacle_fixes,
            receptacles_built,
            &receptacles,
            *remote_tests,
            rule_only,
            &mut seq,
            site_tags,
            &mut spares_taken,
            uncircuited,
            unpowered,
            &used,
            &views_drawn,
            &asked_of,
            &room_at,
            &scope_of,
            &view_of,
        )?;
    }
    Ok(())
}

fn doc_object_built(
    r: &'static super::doc_objects::Rules,
    fi: usize,
    f: &super::doc_objects::Found,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    upf: f64,
    boxes: &mut BTreeMap<String, usize>,
    by_kind: &mut BTreeMap<String, BTreeMap<String, usize>>,
    circuits_inferred: &mut Vec<String>,
    drawn_of: &[Option<usize>],
    ducts: &[(String, Vec<cadaddy_geom::Vec2>, [f64; 2], Vec<f64>, String)],
    listed: &mut Vec<Value>,
    new_equipment: &mut BTreeSet<String>,
    panels: &[String],
    receptacle_fixes: &mut Vec<(cadaddy_doc::Handle, String, String, String, String, String)>,
    receptacles_built: &mut usize,
    receptacles: &[(cadaddy_doc::Handle, String, cadaddy_geom::Vec2, String, String)],
    remote_tests: bool,
    rule_only: &mut Vec<String>,
    seq: &mut BTreeMap<String, usize>,
    site_tags: &mut BTreeSet<String>,
    spares_taken: &mut BTreeMap<String, usize>,
    uncircuited: &super::provenance::PracticeRule,
    unpowered: &mut Vec<String>,
    used: &BTreeSet<String>,
    views_drawn: &BTreeSet<String>,
    asked_of: &dyn Fn(&super::doc_objects::Found) -> Option<(super::keynotes::EquipmentReceptacle, String)>,
    room_at: &dyn Fn(&str, cadaddy_geom::Vec2) -> String,
    scope_of: &dyn Fn(&super::doc_objects::Class) -> String,
    view_of: &dyn Fn(&super::doc_objects::Found) -> String,
) -> Result<()> {
    use super::doc_objects::{self as dob, How};
    use cadaddy_geom::Vec2;
    let Some(class) = dob::class_by_kind(&f.kind) else { return Ok(()) };
    // A tag read off the plan keeps its code; another object is named by its kind (never
    // initials: `RD` would read as another kind's code).
    let prefix = if f.code.is_empty() { class.kind.to_ascii_uppercase() } else { f.code.clone() };
    let tag = loop {
        let n = seq.entry(prefix.clone()).or_insert(0);
        *n += 1;
        let t = format!("{prefix}-{n}");
        if !used.contains(&t.to_ascii_uppercase()) && !new_equipment.contains(&t.to_ascii_uppercase()) {
            break t;
        }
        if *n > 100_000 {
            break format!("{prefix}-X{}", listed.len() + 1);
        }
    };
    let lvl = sp.level(&f.level);
    let (floor_h, ceiling) = lvl.map_or((10.0, 9.0), |l| (l.height_ft, if l.ceiling_ft > 0.0 { l.ceiling_ft } else { l.height_ft.min(9.0) }));
    let [w_in, d_in, h_in] = class.size_in;
    let h_ft = (h_in / 12.0).max(0.1);
    let mut at = f.at;
    let mut bottom = match class.mount.as_str() {
        "wall" => (class.height_in / 12.0 - h_ft / 2.0).max(0.0),
        "ceiling" => (ceiling - h_ft).max(0.0),
        "ceiling_below" => (ceiling - 1.0 - h_ft).max(0.0),
        _ => 0.0,
    };
    let mut position = match f.how {
        How::Tag => format!("{} tag {}{}", f.sheet, f.code, if f.number.is_empty() { String::new() } else { format!("-{}", f.number) }),
        How::Keynote if !f.typical.is_empty() => {
            format!("{}, at its marker in the typical view {}, laid into the room as the view goes into it", f.source, f.typical)
        }
        How::Keynote => format!("{}, at its marker", f.source),
        How::Note => format!("proposed: {} names it but no plan draws where (the room by trade practice)", f.source),
        How::Rooms => format!("{}; its place in the room not drawn", f.source),
        How::Host => format!("{}, where its host stands", f.source),
    };
    if f.how == How::Keynote && !f.host.is_empty() {
        position.push_str(&format!(", set at the host its note names: {}", f.host));
    }
    // At its host: the host's height and the note's (or the rules') distance off it.
    if let Some(b) = f.bottom_ft.filter(|b| b.is_finite() && *b >= 0.0 && *b < floor_h.max(1.0)) {
        bottom = b;
    }
    let mut systems: Vec<String> = Vec::new();
    if class.mount == "duct" {
        let near = ducts
            .iter()
            .filter(|d| same_level_name(&d.0, &f.level))
            .filter_map(|d| dob::nearest_on_run(&d.1, f.at, r.duct_reach_ft * upf).map(|(seg, q, dist)| (d, seg, q, dist)))
            .min_by(|a, b| a.3.total_cmp(&b.3));
        match near {
            Some((d, seg, q, _)) => {
                at = q;
                bottom = d.3.get(seg).or(d.3.last()).copied().filter(|v| v.is_finite()).unwrap_or(ceiling - 1.0);
                systems.push(d.4.clone());
                position.push_str(&format!(", in its duct ({} {}x{})", d.4, d.2[0], d.2[1]));
            }
            None => {
                bottom = (ceiling - 1.0).max(0.0);
                position.push_str(&format!(": no duct within {} ft, set where the plan shows it", r.duct_reach_ft));
            }
        }
    }
    let _ = floor_h;
    let (hw, hd) = (w_in / 24.0 * upf, d_in / 24.0 * upf);
    // (A typical room's object is the room's it was laid into, by its wall or not.)
    let room = if f.room.is_empty() { room_at(&f.level, at) } else { f.room.clone() };
    let scope = scope_of(class);
    let mut props: BTreeMap<String, String> = BTreeMap::new();
    props.insert("DOC_OBJECT".into(), f.how.label().into());
    props.insert("NAME".into(), class.name.clone());
    props.insert("DOCUMENTS_CALL_IT".into(), f.meaning.chars().take(KEYNOTE_TEXT_CHARS).collect());
    props.insert("TRADE".into(), class.trade.clone());
    props.insert("SCOPE".into(), scope.clone());
    if !class.scope_kind.is_empty() {
        props.insert("SCOPE_KIND".into(), class.scope_kind.clone());
    }
    if !class.fa_kind.is_empty() {
        props.insert("FA_KIND".into(), class.fa_kind.clone());
    }
    if !f.code.is_empty() {
        props.insert("CODE".into(), f.code.clone());
    }
    props.insert("TAG_SHEET".into(), f.sheet.clone());
    if !f.also.is_empty() {
        props.insert("ALSO_ON".into(), f.also.join(", "));
    }
    if let Some((n, t)) = &f.keynote {
        props.insert("KEYNOTE".into(), format!("{} keynote {n}: {t}", f.sheet));
    }
    if !f.type_mark.is_empty() {
        props.insert("TYPE_MARK".into(), f.type_mark.clone());
        props.insert("TYPE_FROM".into(), format!("{}: the {} beside its marker is type {}", f.source, class.name, f.type_mark));
    }
    if !room.is_empty() {
        props.insert("ROOM".into(), room.clone());
    }
    if f.how == How::Note {
        // No plan draws it: its count and place are the note's, unsure until checked.
        props.insert("STATUS".into(), "proposed".into());
        props.insert("PROVENANCE".into(), "inferred".into());
        props.insert("CERTAINTY".into(), "unsure".into());
        props.insert("BASIS".into(), format!("inferred from a note, no plan draws it: {}", f.source));
    }
    // A note calls for it in every room of a type and no plan draws it there: derived from the
    // note, its place in the room not drawn (Q6216).
    if f.how == How::Rooms {
        props.insert("STATUS".into(), "derived".into());
        props.insert("BASIS".into(), format!("derived: {position}"));
    }
    // A note puts it at each object of a kind and no plan draws it: derived from the note,
    // at its host (fix-note-device-per-instance).
    if f.how == How::Host {
        props.insert("STATUS".into(), "derived".into());
        props.insert("PROVENANCE".into(), "derived".into());
        props.insert("BASIS".into(), format!("derived from a note placing one at each of its hosts: {position} ({})", r.host_source));
        props.insert("HOST".into(), f.host.clone());
    }
    // A typical room's view's keynote, laid into this room as the view's devices are: derived
    // from the note at the view's marker, its basis; no plan of its floor draws it (Q6547).
    if !f.typical.is_empty() {
        props.insert("TYPICAL_VIEW".into(), f.typical.clone());
        props.insert("STATUS".into(), "derived".into());
        props.insert("BASIS".into(), format!("derived from a typical room's keynote: {position}"));
    }
    let site_work = class.mount == "site";
    let mut sources = BTreeMap::new();
    if site_work {
        let why = format!("site work: a {} stands on the site, where its plan draws it ({})", class.name, class.source);
        sources.insert(super::sitework::MARK.to_string(), why.clone());
        props.insert("SITE_WORK".into(), why);
        site_tags.insert(tag.to_ascii_uppercase());
    }
    sources.insert("kind".to_string(), format!("{} ({})", f.source, class.source));
    sources.insert("position".to_string(), position.clone());
    sources.insert("size".to_string(), format!("rules data: {}", class.source));
    sources.insert(
        "elevation".to_string(),
        match (systems.is_empty(), f.bottom_ft.is_some()) {
            (false, _) => "its duct's bottom".into(),
            (true, true) => format!("its host's height ({}), {}", f.host, r.host_offset_source),
            (true, false) => format!("rules data: {} mount", class.mount),
        },
    );
    // Its connection: what its note says, else its class's.
    let via = if f.via.is_empty() { class.connection.clone() } else { f.via.clone() };
    let mut conn: Value = Value::Null;
    // A typical room's keynote calling for the object's receptacle (`PROVIDE 30A 120V
    // RECEPTACLE FOR RANGE`): the receptacle the plan draws at its marker is it, the note's
    // rating corrected onto it; where the view draws none, one of that rating is built; where
    // it does and this room's isn't found, asked (Q6547).
    let asked = asked_of(f);
    let drawn = drawn_of.get(fi).copied().flatten().and_then(|j| receptacles.get(j));
    let not_found = asked.is_some() && drawn.is_none() && views_drawn.contains(&view_of(f));
    let note_cite = f.keynote.as_ref().map(|(n, t)| format!("{} keynote {n}: {t}", f.sheet)).unwrap_or_default();
    let mounting = asked.as_ref().map(|(_, t)| mount_sentence(t, &r.mount_words)).unwrap_or_default();
    let rating = asked.as_ref().and_then(|(rc, _)| rc.rating()).unwrap_or_default();
    if not_found {
        props.insert(
            "REVIEW".into(),
            format!("its typical view draws its receptacle at the marker; none is found by it in this room, so none is built twice: check its place ({note_cite})"),
        );
        conn = json!({"via": "power", "receptacle": null, "review": "the view's receptacle is not found in this room", "source": note_cite});
    }
    if let Some((h, _, _, circuit, _)) = drawn {
        let what = if rating.is_empty() { String::new() } else { format!(", {rating} by its note") };
        props.insert("RECEPTACLE".into(), format!("{} (drawn at its marker{what})", h.hex()));
        if !circuit.is_empty() {
            props.insert("POWER".into(), format!("circuit {circuit} (the receptacle drawn at its marker)"));
        }
        receptacle_fixes.push((*h, tag.clone(), class.name.clone(), rating.clone(), mounting.clone(), note_cite.clone()));
        conn = json!({"via": "power", "receptacle": h.hex(), "drawn": true, "circuit": circuit, "rating": rating, "source": note_cite});
    }
    // (A note's receptacle at the object's marker; another connection box beside it.)
    let side = if asked.is_some() { Vec2::ZERO } else { Vec2::new(hw + 0.5 * upf, 0.0) };
    doc_object_connected(
        r,
        f,
        sp,
        upf,
        boxes,
        by_kind,
        circuits_inferred,
        listed,
        new_equipment,
        panels,
        receptacles_built,
        remote_tests,
        rule_only,
        site_tags,
        spares_taken,
        uncircuited,
        unpowered,
        class,
        tag,
        h_ft,
        at,
        bottom,
        systems,
        hw,
        hd,
        room,
        scope,
        props,
        site_work,
        sources,
        via,
        conn,
        asked,
        drawn,
        not_found,
        mounting,
        rating,
        side,
        note_cite,
    )?;
    Ok(())
}

/// The object connected by its via (power, a box, a duct, its host) and put into the spec with
/// its props and sources (a step of [`doc_object_built`]).
fn doc_object_connected(
    r: &'static super::doc_objects::Rules,
    f: &super::doc_objects::Found,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    upf: f64,
    boxes: &mut BTreeMap<String, usize>,
    by_kind: &mut BTreeMap<String, BTreeMap<String, usize>>,
    circuits_inferred: &mut Vec<String>,
    listed: &mut Vec<Value>,
    new_equipment: &mut BTreeSet<String>,
    panels: &[String],
    receptacles_built: &mut usize,
    remote_tests: bool,
    rule_only: &mut Vec<String>,
    site_tags: &mut BTreeSet<String>,
    spares_taken: &mut BTreeMap<String, usize>,
    uncircuited: &super::provenance::PracticeRule,
    unpowered: &mut Vec<String>,
    class: &super::doc_objects::Class,
    tag: String,
    h_ft: f64,
    at: cadaddy_geom::Vec2,
    bottom: f64,
    systems: Vec<String>,
    hw: f64,
    hd: f64,
    room: String,
    scope: String,
    mut props: BTreeMap<String, String>,
    site_work: bool,
    sources: BTreeMap<String, String>,
    via: String,
    mut conn: Value,
    asked: Option<(super::keynotes::EquipmentReceptacle, String)>,
    drawn: Option<&(cadaddy_doc::Handle, String, cadaddy_geom::Vec2, String, String)>,
    not_found: bool,
    mounting: String,
    rating: String,
    side: cadaddy_geom::Vec2,
    note_cite: String,
) -> Result<()> {
    use super::doc_objects::{self as dob, How};
    use cadaddy_geom::Vec2;
    let mut add_box = |sp: &mut cadaddy_walk3d::BuildingSpec, b: &dob::BoxRule, k: usize, extra: BTreeMap<String, String>, why: String| {
        // No document draws or names it, only the rules data: proposed, out of the counts.
        let by_rule = why.starts_with("rules data");
        // Named by its own kind, its object in `FOR` (a box tagged with its object's tag
        // reads as one more of that object).
        let n = boxes.get(&b.kind).copied().unwrap_or(0) + 1;
        let btag = format!("{}-{n}", b.kind.to_ascii_uppercase());
        let half = b.box_in[0] / 24.0 * upf;
        let p = at + side + Vec2::new(0.0, k as f64 * upf);
        let mut bp = extra;
        bp.insert("DOC_OBJECT".into(), "connection".into());
        bp.insert("FOR".into(), tag.clone());
        bp.insert("RULE".into(), b.source.clone());
        bp.insert("SIZE".into(), format!("{}\"x{}\"x{}\"", b.box_in[0], b.box_in[1], b.box_in[2]));
        if by_rule {
            bp.insert("STATUS".into(), "proposed".into());
            bp.insert("NOT_DRAWN".into(), format!("no document draws or names it: {why}"));
        }
        let mut bs = BTreeMap::new();
        bs.insert("position".to_string(), format!("beside {tag} (rules data)"));
        bs.insert("why".to_string(), why);
        if site_work {
            bs.insert(super::sitework::MARK.to_string(), format!("site work: the connection of {tag}, on the site"));
            site_tags.insert(btag.to_ascii_uppercase());
        }
        let b_bottom = if b.height_in > 0.0 { (b.height_in / 12.0 - b.box_in[2] / 24.0).max(0.0) } else { bottom };
        sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
            tag: btag.clone(),
            kind: b.kind.clone(),
            level: f.level.clone(),
            min: [p.x - half, p.y - half],
            max: [p.x + half, p.y + half],
            bottom_ft: b_bottom,
            height_ft: (b.box_in[2] / 12.0).max(0.05),
            systems: vec![if b.kind.starts_with("fa_") { "FA".into() } else { "E-EQUIP".into() }],
            title: b.name.clone(),
            properties: bp,
            sources: bs,
            confidence: 0.5,
            ..Default::default()
        });
        new_equipment.insert(btag.to_ascii_uppercase());
        *boxes.entry(b.kind.clone()).or_default() += 1;
        if by_rule && rule_only.len() < 2_000 {
            rule_only.push(format!("{btag} for {tag}"));
        }
        btag
    };
    match via.as_str() {
        "power" if drawn.is_some() || not_found => {}
        // Set over the outlet that is its connection (a wireless access point over its data
        // outlet): no box of its own.
        "data" if f.host_connects => {
            conn = json!({"via": "data", "host": f.host, "source": f.source});
        }
        "power" => {
            let pc = circuit_of(&f.via_source, &panels);
            let mut extra = BTreeMap::new();
            match &pc {
                Some((p, c)) => {
                    extra.insert("PANEL".into(), p.clone());
                    extra.insert("CIRCUIT".into(), c.clone());
                    props.insert("POWER".into(), format!("panel {p}, circuit {c}"));
                }
                None => match spare_on_nearest_panel(&sp, &f.level, [at.x, at.y], spares_taken) {
                    // The field puts it on a spare of the nearest panel of its level (Q6216).
                    Some((p, c, breaker)) => {
                        let basis = uncircuited.basis_for(&format!("panel {p}, {breaker}"));
                        extra.insert("PANEL".into(), p.clone());
                        extra.insert("CIRCUIT".into(), c.clone());
                        extra.insert("CIRCUIT_BASIS".into(), basis);
                        props.insert("POWER".into(), format!("panel {p}, circuit {c} (inferred: {})", uncircuited.id));
                        circuits_inferred.push(format!("{tag} on {p}-{c}"));
                    }
                    None => {
                        extra.insert("CIRCUIT".into(), "not named".into());
                        unpowered.push(format!("{tag} ({} {})", f.level, f.sheet));
                    }
                },
            }
            let why = if f.via_source.is_empty() { format!("rules data: {} takes power", class.name) } else { f.via_source.clone() };
            // The note's receptacle, none drawn at its marker: built of its rating, inferred.
            let rule_box = if asked.is_some() {
                if !rating.is_empty() {
                    extra.insert("RATING".into(), rating.clone());
                }
                if !mounting.is_empty() {
                    extra.insert("MOUNTING".into(), mounting.clone());
                }
                extra.insert("PROVENANCE".into(), "inferred".into());
                extra.insert("STATUS".into(), "inferred".into());
                extra.insert("BASIS".into(), format!("inferred: no receptacle is drawn at its marker; {note_cite}"));
                *receptacles_built += 1;
                &r.receptacle_box
            } else {
                &r.power_box
            };
            let b = add_box(sp, rule_box, 0, extra, why.clone());
            conn = json!({"via": "power", "box": b, "panel": pc.as_ref().map(|x| x.0.clone()), "circuit": pc.as_ref().map(|x| x.1.clone()), "source": why});
        }
        "data" => {
            let why = f.via_source.clone();
            let b = add_box(sp, &r.data_outlet, 0, BTreeMap::new(), why.clone());
            conn = json!({"via": "data", "box": b, "source": why});
        }
        "fire_alarm" => {
            let why = f.via_source.clone();
            let b = add_box(sp, &r.fa_module, 0, BTreeMap::new(), why.clone());
            conn = json!({"via": "fire_alarm", "module": b, "source": why});
        }
        _ => {}
    }
    // The fire alarm class's own modules and its remote test station.
    let mut modules = 0u32;
    for k in 0..class.fa_modules {
        let why = format!("rules data: {}", class.source);
        add_box(sp, &r.fa_module, k as usize + 1, BTreeMap::new(), why);
        modules += 1;
    }
    let rts = class.remote_test && remote_tests;
    if rts {
        add_box(sp, &r.remote_test, 0, BTreeMap::new(), format!("the fire alarm drawings show remote test stations; {}", r.remote_test.source));
    }
    if modules > 0 {
        props.insert("FA_MODULES".into(), format!("{modules} ({})", class.source));
    }
    sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
        tag: tag.clone(),
        kind: class.kind.clone(),
        level: f.level.clone(),
        min: [at.x - hw, at.y - hd],
        max: [at.x + hw, at.y + hd],
        bottom_ft: bottom,
        height_ft: h_ft,
        systems,
        title: match (f.code.is_empty(), f.type_mark.is_empty()) {
            (false, _) => format!("{} ({})", class.name, f.code),
            (true, false) => format!("{} (type {})", class.name, f.type_mark),
            _ => class.name.clone(),
        },
        properties: props,
        sources,
        confidence: match f.how {
            How::Tag => 0.8,
            How::Keynote => 0.7,
            How::Rooms | How::Host => 0.6,
            How::Note => 0.4,
        },
        ..Default::default()
    });
    new_equipment.insert(tag.to_ascii_uppercase());
    *by_kind.entry(class.kind.clone()).or_default().entry(f.level.clone()).or_default() += 1;
    if listed.len() < 300 {
        listed.push(json!({
            "tag": tag, "kind": class.kind, "read_as": f.how.label(), "sheet": f.sheet, "also_on": f.also, "level": f.level, "room": room,
            "code": f.code, "documents_call_it": f.meaning.chars().take(120).collect::<String>(), "source": f.source,
            "at_ft": [(at.x / upf * 10.0).round() / 10.0, (at.y / upf * 10.0).round() / 10.0], "bottom_ft": (bottom * 100.0).round() / 100.0,
            "scope": scope, "connection": conn, "fa_modules": modules, "remote_test_station": rts, "proposed": f.how == How::Note, "unsure": f.how == How::Note, "type_mark": f.type_mark,
        }));
    }
    Ok(())
}

/// The typical rooms' objects and loads checked, the new equipment and receptacle fixes made, the
/// site tags and the hosts' calls (a step of [`doc_objects_step`]).
fn doc_objects_typical_and_hosts(s: &mut Session, job: &mut GuidedJob, r: &'static super::doc_objects::Rules, st: &mut DocObjects) -> Result<()> {
    use super::doc_objects::{self as dob};

    let DocObjects { sp, found, host_calls, no_host, new_equipment, receptacle_fixes, site_tags, loads, load_checks, typical_built, .. } = st;
    // How many the load calculation's per-unit lines count (`RANGE CONNECTION (2,400VA/SUITE)`),
    // against how many the typical rooms' keynotes built: a difference is a finding (Q6547).
    *typical_built = BTreeMap::new();
    for f in found.iter().filter(|f| !f.typical.is_empty()) {
        *typical_built.entry(f.kind.clone()).or_default() += 1;
    }
    *load_checks = Vec::new();
    for (kind, n) in typical_built.iter() {
        let Some(class) = dob::class_by_kind(kind) else { continue };
        let mut counted = 0u32;
        let mut lines: Vec<String> = Vec::new();
        for ls in loads.iter().take(200) {
            for l in ls.lines.iter().take(400) {
                if let Some(c) = dob::per_unit_count(&l.label, &l.text, &l.values, class) {
                    counted = counted.saturating_add(c);
                    lines.push(format!("{} {}: {} ({c})", ls.source, ls.title, l.label.trim()));
                }
            }
        }
        if lines.is_empty() {
            continue;
        }
        let agrees = usize::try_from(counted).ok() == Some(*n);
        if !agrees {
            job.add_finding(
                StageName::BimBuild,
                &format!("{}: {n} built in the typical rooms, the load calculation counts {counted}", class.name),
                &format!(
                    "the typical rooms' keynote gives one in each room of its view's type; the load calculation's per-unit lines count otherwise ({}): {}",
                    r.load_calc_source,
                    lines.iter().take(8).cloned().collect::<Vec<_>>().join("; ")
                ),
                2,
                vec!["Check the unit types and counts: rooms of a type the enlarged plans don't show, or a calculation of other units".into()],
                None,
                false,
            );
        }
        if load_checks.len() < 50 {
            load_checks.push(json!({"kind": kind, "built": n, "load_calculation": counted, "agrees": agrees, "lines": lines}));
        }
    }
    let made = build_new_mep(s, std::mem::take(sp), Vec::new(), &new_equipment)?;
    // Each drawn receptacle a typical room's keynote makes an object's: the note's rating on it
    // (the drawn value kept beside it), the object it feeds, the note's mounting (Q6547).
    if !receptacle_fixes.is_empty() {
        use cadaddy_doc::props::{Prop, Source, SourceKind};
        let d = s.doc_mut()?;
        for (h, tag, name, rating, mounting, cite) in receptacle_fixes.iter() {
            if !rating.is_empty() {
                let design = d
                    .model
                    .get(*h)
                    .and_then(|e| cadaddy_doc::props::read(&e.common.xdata).get("rating").filter(|p| p.has_value()).map(Prop::text))
                    .unwrap_or_else(|| "not given (as drawn)".to_string());
                super::provenance::correct_element(
                    d,
                    *h,
                    &super::provenance::Correction {
                        key: "rating".into(),
                        design,
                        corrected: rating.clone(),
                        reason: format!("its keynote makes it the {name}'s receptacle and gives its rating"),
                        rule: cite.clone(),
                    },
                );
            }
            let _ = d.modify_entity(*h, |e| {
                let mut store = cadaddy_doc::props::read(&e.common.xdata);
                let note = Source::from_doc(SourceKind::Note, cite);
                store.set("receptacle_for", Prop::new(tag.clone(), note.clone()));
                if store.get("keynote").is_none_or(|p| !p.has_value()) {
                    store.set("keynote", Prop::new(cite.clone(), note.clone()));
                }
                if !mounting.is_empty() {
                    store.set("placement", Prop::new(mounting.clone(), note));
                }
                e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &store).into();
            });
        }
    }
    // The site work's elements marked as the site work step marks its own.
    if !site_tags.is_empty() {
        let d = s.doc_mut()?;
        let mine: Vec<cadaddy_doc::Handle> = made
            .iter()
            .filter(|h| {
                d.model.get(**h).and_then(|e| super::bimlook::made_tag(e, "tag")).is_some_and(|t| site_tags.contains(&t.trim().to_ascii_uppercase()))
            })
            .copied()
            .collect();
        for h in mine {
            let _ = d.modify_entity(h, |e| {
                let mut store = cadaddy_doc::props::read(&e.common.xdata);
                store.set(
                    super::sitework::MARK,
                    cadaddy_doc::props::Prop::new("site work (documented object)", cadaddy_doc::props::Source::computed()),
                );
                e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &store).into();
            });
        }
    }
    // The notes putting an object at each host: how many built, and the notes no host matched.
    let at_hosts: u64 = host_calls.iter().filter_map(|v| v["placed"].as_u64()).sum();
    if at_hosts > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("{at_hosts} object(s) a note puts at each of its hosts, built at them (derived: no plan draws them)"),
            &format!(
                "each one at a host the model has (its place and height, the note's or the rules' distance off it), the note its basis: {}",
                host_calls
                    .iter()
                    .take(8)
                    .map(|v| format!(
                        "{} {} {} x{} ({})",
                        v["kind"].as_str().unwrap_or(""),
                        v["relation"].as_str().unwrap_or("").to_ascii_lowercase(),
                        v["host"].as_str().unwrap_or("").to_ascii_lowercase(),
                        v["placed"],
                        v["note"].as_str().unwrap_or("")
                    ))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            1,
            vec!["Check a few against the plans; a host the note doesn't mean is moved or deleted by hand".into()],
            None,
            false,
        );
    }
    if !no_host.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} note(s) put an object at each of a kind of host the model has none of", no_host.len()),
            &format!(
                "nothing is built at a host: {}",
                no_host
                    .iter()
                    .take(8)
                    .map(|v| format!(
                        "{} ({}: {})",
                        v["note"].as_str().unwrap_or(""),
                        v["kind"].as_str().unwrap_or(""),
                        v["why_none"].as_str().unwrap_or("")
                    ))
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            1,
            vec!["Check the hosts are in the model (their devices read), or place the objects by hand".into()],
            None,
            false,
        );
    }
    Ok(())
}

/// The step's findings (proposed, count RFIs, unplaced, unfound, rule-only, inferred circuits,
/// unpowered) and its result (a step of [`doc_objects_step`]).
fn doc_objects_findings(job: &mut GuidedJob, result: &mut Value, st: &mut DocObjects) -> Result<()> {
    use super::doc_objects::How;

    let DocObjects {
        found,
        legend_used,
        of_other_schedules,
        read_by_sheet,
        tagged_by_keynote,
        unplaced,
        unregistered,
        already,
        host_calls,
        keynote_hosted,
        marks_read,
        named,
        no_host,
        not_calls,
        rules_over_all,
        typical_read,
        note_counts_differ,
        proposed,
        proposed_not_placed,
        count_rfis,
        rooms_called,
        boxes,
        by_kind,
        circuits_inferred,
        listed,
        receptacle_fixes,
        receptacles_built,
        remote_tests,
        rule_only,
        uncircuited,
        unfound,
        unpowered,
        load_checks,
        typical_built,
        ..
    } = st;
    let keynote_hosted = *keynote_hosted;
    let marks_read = *marks_read;
    let typical_read = *typical_read;
    let receptacles_built = *receptacles_built;
    let remote_tests = *remote_tests;
    if !proposed.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} object(s) only a note names, built where the note puts them (inferred: no plan draws them)", proposed.len()),
            &format!(
                "each is in the model and the counts, marked inferred with the note as its basis, never reported as drawn: {}",
                proposed.iter().take(12).cloned().collect::<Vec<_>>().join("; ")
            ),
            1,
            vec!["Check each place against the plans; move one the plans put elsewhere".into()],
            None,
            false,
        );
    }
    if !count_rfis.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} note(s) give a count of objects the plans draw a different number of: asked, the drawn ones built", count_rfis.len()),
            &format!(
                "the plans' count is built (a class a plan draws is counted from the plan), the note's kept on the review item: {}",
                count_rfis.join("; ")
            ),
            2,
            vec!["review.list {}".into()],
            None,
            false,
        );
    }
    if !proposed_not_placed.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} object(s) only a note names have no place on their level: listed for review, not built", proposed_not_placed.len()),
            &format!(
                "no plan draws where they go and no room of their kind (by trade practice) is on the level, so there is no position to build them at (beside a panel or the plan's middle is never one): {}",
                proposed_not_placed.iter().take(12).map(|v| format!("{} {} ({})", v["count"], v["name"].as_str().unwrap_or(""), v["note"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("; ")
            ),
            2,
            vec!["Place each from the plans of its level (where the field sets it), then build again".into()],
            None,
            false,
        );
    }
    if !unfound.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} typical room object(s): the receptacle their view draws at the keynote's marker is not found in the room", unfound.len()),
            &format!(
                "each object is built; its receptacle is the one the view draws, so none is built twice; the room's copy of the view lies off where it is not found: {}",
                unfound.iter().take(12).cloned().collect::<Vec<_>>().join("; ")
            ),
            1,
            vec!["Check the room's receptacle against its typical view".into()],
            None,
            false,
        );
    }
    if !rule_only.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} connection(s) only a rule calls for, built and counted as inferred work", rule_only.len()),
            &format!(
                "no plan, riser or note shows them; the field installs one for each object as the rules data says, so each is in the model marked inferred with the rule as its basis: {}",
                rule_only.iter().take(20).cloned().collect::<Vec<_>>().join(", ")
            ),
            1,
            vec!["Check them against the fire alarm or electrical drawings where those show one".into()],
            None,
            false,
        );
    }
    if !circuits_inferred.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} object(s) no note circuits: each put on a spare of the nearest panel of its level (inferred)", circuits_inferred.len()),
            &format!("{}: {}", uncircuited.basis_for(""), circuits_inferred.iter().take(20).cloned().collect::<Vec<_>>().join(", ")),
            1,
            vec!["Check the circuits against the panel schedules where the engineer means another".into()],
            None,
            false,
        );
    }
    if !unpowered.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} object(s) take power but no note names their circuit and no panel of their level has one to give", unpowered.len()),
            &format!("each has its connection box on no circuit: {}", unpowered.iter().take(20).cloned().collect::<Vec<_>>().join(", ")),
            2,
            vec!["Find the circuit on the panel schedules or ask the engineer".into()],
            None,
            false,
        );
    }
    let total: usize = by_kind.values().flat_map(|m| m.values()).sum();
    progress_line(&format!(
        "  documented objects: {total} built ({} marks read; {} already in the model; {} proposed from notes): {}",
        marks_read,
        already.values().sum::<usize>(),
        found.iter().filter(|f| f.how == How::Note).count(),
        by_kind.iter().map(|(k, m)| format!("{k} {}", m.values().sum::<usize>())).collect::<Vec<_>>().join(", ")
    ));
    if typical_read > 0 {
        progress_line(&format!(
            "  typical rooms' keynote objects: {typical_read} laid into rooms, built {typical_built:?}; their receptacles: {} drawn at the marker (rating corrected), {receptacles_built} built, {} not found in their room (asked); load calculation: {}",
            receptacle_fixes.len(),
            unfound.len(),
            load_checks
                .iter()
                .map(|c| format!("{} {} vs {}", c["kind"].as_str().unwrap_or(""), c["built"], c["load_calculation"]))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    result["doc_objects"] = json!({
        "built": total, "by_kind": by_kind, "connection_boxes": boxes, "marks_read": marks_read, "already_in_model": already,
        "proposed": proposed, "proposed_not_placed": proposed_not_placed, "proposed_by_rule": rule_only.len(), "rooms_called": rooms_called, "host_calls": host_calls, "notes_matching_no_host": no_host, "keynote_objects_at_hosts": keynote_hosted, "unpowered": unpowered, "notes_over_all": rules_over_all, "notes_calling_for_none": not_calls, "keynotes_describing_a_tagged_object": tagged_by_keynote, "marks_on_unplaced_plans": unplaced.iter().map(|(k, (n, sh, _))| json!({"kind": k, "marks": n, "sheet": sh})).collect::<Vec<_>>(), "remote_test_stations_shown": remote_tests, "elements": listed,
        "sheets": read_by_sheet, "legend_rows": legend_used, "unregistered": unregistered, "tags_of_other_schedules": of_other_schedules,
        "notes_naming": named.iter().map(|(k, (n, via, sh, _, cite, given))| json!({"kind": k, "count": n, "count_given": given, "via": via, "sheet": sh, "note": cite})).collect::<Vec<_>>(),
        "note_counts_differ": note_counts_differ,
        "typical_room_keynotes": {
            "read": typical_read, "built": typical_built, "receptacles_drawn": receptacle_fixes.len(), "receptacles_built": receptacles_built,
            "receptacles_not_found": unfound,
            "load_calculation": load_checks,
        },
    });
    Ok(())
}

/// The sentences of a note that say where its receptacle is mounted (a word of `words`: `MOUNT
/// RANGE RECEPTACLE TO BE ABOVE INTERIOR CABINET`), joined; empty when none says.
pub(super) fn mount_sentence(text: &str, words: &[String]) -> String {
    text.split(['.', ';'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .take(20)
        .filter(|p| {
            let w = super::doc_objects::words(p);
            words.iter().any(|x| w.iter().any(|y| y.eq_ignore_ascii_case(x)))
        })
        .collect::<Vec<_>>()
        .join(". ")
        .chars()
        .take(KEYNOTE_TEXT_CHARS)
        .collect()
}

/// A point laid into a room by its wall line (a marker lettered on the wall) moved into the room:
/// toward its middle by `step` at a time, at most a dozen steps; as it was when it is inside, or
/// can't be brought in.
pub(super) fn into_own_room(q: cadaddy_geom::Vec2, outline: &[cadaddy_geom::Vec2], step: f64) -> cadaddy_geom::Vec2 {
    if outline.len() < 3 || cadaddy_geom::point_in_polygon(outline, q) || !(step.is_finite() && step > 0.0) {
        return q;
    }
    let Some(mid) = cadaddy_geom::polygon_centroid(outline).filter(|c| cadaddy_geom::point_in_polygon(outline, *c)) else { return q };
    let to = mid - q;
    let len = to.len();
    if !(len.is_finite() && len > 0.0) {
        return q;
    }
    (1..=12).map(|i| q + to * ((f64::from(i) * step).min(len) / len)).find(|p| cadaddy_geom::point_in_polygon(outline, *p)).unwrap_or(q)
}

/// A typical room's keynote object whose room's copy of the view lies off: its receptacle is the
/// room's own nearest within this many times the rules' reach.
pub(super) const RECEPTACLE_OWN_ROOM_REACH: f64 = 3.0;

/// How far past a typical room's view a keynote marker may stand and still be its (a share of the
/// view's smaller side): a marker is often lettered on the unit's wall line, at the view's edge.
pub(super) const TYPICAL_MARKER_MARGIN: f64 = 0.06;

/// A note putting a class's object at each host of a kind ([`place_at_hosts`]).
pub(super) struct HostCall<'a> {
    pub(super) class: &'static super::doc_objects::Class,
    /// How many at each host.
    pub(super) n: u32,
    pub(super) host: &'a super::doc_objects::Host,
    /// The note's sheet's level (empty: a general note, every level's).
    pub(super) level: &'a str,
    pub(super) number: &'a str,
    pub(super) cite: &'a str,
    pub(super) via: &'a str,
}

/// One object of the call's class at each host it names (fix-note-device-per-instance): the
/// model's elements whose words name the host (`LOW VOLTAGE OUTLET`) and what tells it apart
/// (`BEHIND THE TV`: its own words, or an object naming it within the rules' reach), in each room
/// of the note's room type (a room with one such host but nothing telling it apart: that one;
/// with none: one in the room, its place not drawn), else on the note's level. A host with the
/// class's object already at it gets none. Added to `found`; the report row (`placed` 0: the
/// note matched no host).
pub(super) fn place_at_hosts(
    call: &HostCall,
    hosts: &[HostEl],
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
    existing: &[(String, String, String, cadaddy_geom::Vec2, String)],
    found: &mut Vec<super::doc_objects::Found>,
    upf: f64,
) -> Value {
    use super::doc_objects::{self as dob, Found, How};
    use cadaddy_geom::Vec2;
    let r = dob::rules();
    let (class, h) = (call.class, call.host);
    let names = |e: &HostEl| dob::names_host(&h.words, &e.have);
    let reach = r.host_reach_ft.max(0.0) * upf;
    let told_apart = |i: usize, e: &HostEl| {
        h.qualifiers.iter().all(|q| {
            dob::names_host(q, &e.have)
                || hosts
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != i && same_level_name(&o.level, &e.level) && (o.at - e.at).len() <= reach && dob::names_host(q, &o.have))
        })
    };
    let had = |level: &str, p: Vec2, reach: f64, found: &[Found]| {
        found.iter().any(|f| f.kind == class.kind && same_level_name(&f.level, level) && (f.at - p).len() <= reach)
            || existing.iter().any(|(k, ty, l, at, _)| same_level_name(l, level) && (*at - p).len() <= reach && dob::is_class(class, k, ty))
    };
    let scope: Option<Vec<usize>> = (!h.rooms.is_empty()).then(|| dob::rooms_of_type(&h.rooms, rooms));
    // (host, room name) to set one at; the rooms of the type with no host.
    let mut chosen: Vec<(usize, String)> = Vec::new();
    let mut hostless: Vec<usize> = Vec::new();
    let mut matched = 0usize;
    match &scope {
        Some(in_rooms) => {
            for &ri in in_rooms.iter().take(r.max_elements.max(1)) {
                let Some((_, name, outline)) = rooms.get(ri) else { continue };
                if outline.len() < 3 {
                    continue;
                }
                let cand: Vec<usize> = hosts.iter().enumerate().filter(|(_, e)| e.room_at == Some(ri) && names(e)).map(|(i, _)| i).collect();
                matched += cand.len();
                let told: Vec<usize> = cand.iter().copied().filter(|&i| hosts.get(i).is_some_and(|e| told_apart(i, e))).collect();
                let pick = if !told.is_empty() || h.qualifiers.is_empty() || cand.len() != 1 { told } else { cand };
                if pick.is_empty() {
                    hostless.push(ri);
                }
                chosen.extend(pick.into_iter().map(|i| (i, name.clone())));
            }
        }
        None => {
            for (i, e) in hosts.iter().enumerate() {
                if (call.level.is_empty() || same_level_name(&e.level, call.level)) && names(e) {
                    matched += 1;
                    if told_apart(i, e) {
                        chosen.push((i, String::new()));
                    }
                }
            }
        }
    }
    let mut placed = 0usize;
    let mut already = 0usize;
    let mut in_rooms = 0usize;
    let cap = r.max_elements.max(1);
    let near = r.existing_reach_ft.max(0.0) * upf;
    if !chosen.is_empty() {
        for (i, room) in chosen.iter().take(cap) {
            let Some(e) = hosts.get(*i) else { continue };
            if had(&e.level, e.at, near, found) {
                already += 1;
                continue;
            }
            let (at, bottom) = at_host(e, &h.place, h.offset_in, class, upf);
            for k in 0..call.n {
                found.push(Found {
                    kind: class.kind.clone(),
                    how: How::Host,
                    sheet: call.number.to_string(),
                    level: e.level.clone(),
                    meaning: class.name.clone(),
                    source: format!("{} (one {} each {}: {})", call.cite, h.relation.to_ascii_lowercase(), h.said().to_ascii_lowercase(), e.label),
                    at: at + Vec2::new(0.0, f64::from(k) * 2.0 * upf),
                    via: call.via.to_string(),
                    via_source: if call.via.is_empty() { String::new() } else { call.cite.to_string() },
                    room: room.clone(),
                    host: e.label.clone(),
                    bottom_ft: bottom,
                    host_connects: e.outlet,
                    ..Found::default()
                });
            }
            placed += 1;
        }
        // A room of the type without such a host: one in it, its place not drawn.
        for &ri in hostless.iter().take(cap) {
            let Some((level, name, outline)) = rooms.get(ri) else { continue };
            let held = |p: Vec2| cadaddy_geom::point_in_polygon(outline, p);
            if found.iter().any(|f| f.kind == class.kind && same_level_name(&f.level, level) && held(f.at))
                || existing.iter().any(|(k, ty, l, at, _)| same_level_name(l, level) && held(*at) && dob::is_class(class, k, ty))
            {
                continue;
            }
            let Some(mid) = cadaddy_geom::polygon_centroid(outline).filter(|c| held(*c)).or_else(|| outline.first().copied()) else { continue };
            found.push(Found {
                kind: class.kind.clone(),
                how: How::Rooms,
                sheet: call.number.to_string(),
                level: level.clone(),
                meaning: class.name.clone(),
                source: format!(
                    "{} (in each {} room: {name}; no {} found in it)",
                    call.cite,
                    h.rooms.join(" ").to_ascii_lowercase(),
                    h.said().to_ascii_lowercase()
                ),
                at: mid,
                via: call.via.to_string(),
                via_source: if call.via.is_empty() { String::new() } else { call.cite.to_string() },
                room: name.clone(),
                ..Found::default()
            });
            in_rooms += 1;
        }
    }
    let why = match (&scope, matched, chosen.len()) {
        (Some(v), _, _) if v.is_empty() => format!("no room of the type {} in the model", h.rooms.join(" ").to_ascii_lowercase()),
        (_, 0, _) => format!("no {} in the model", h.words.join(" ").to_ascii_lowercase()),
        (_, _, 0) => format!("no {} told apart by {}", h.words.join(" ").to_ascii_lowercase(), h.said().to_ascii_lowercase()),
        _ => String::new(),
    };
    json!({
        "kind": class.kind, "relation": h.relation, "place": h.place, "host": h.said(), "room_type": h.rooms.join(" "),
        "rooms": scope.as_ref().map(Vec::len), "hosts_named": matched, "hosts_matched": chosen.len(), "placed": placed + in_rooms,
        "at_hosts": placed, "already_there": already, "in_rooms_without_host": in_rooms, "offset_in": h.offset_in,
        "note": call.cite, "sheet": call.number, "why_none": why,
    })
}

/// Each keynote object whose keynote puts it at a host (`… ACCESS POINT MOUNTED OVER OUTLET`)
/// moved to that host: the nearest one its words name within `reach` of the marker, in the
/// object's own room when the marker is in one, each host one object's (nearest pairs first); at
/// the host's place and height. How many moved.
pub(super) fn keynote_objects_to_hosts(
    found: &mut [super::doc_objects::Found],
    hosts: &[HostEl],
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
    reach: f64,
    upf: f64,
) -> usize {
    use super::doc_objects::{self as dob, How};
    let room_of = |level: &str, p: cadaddy_geom::Vec2| {
        rooms
            .iter()
            .enumerate()
            .filter(|(_, (l, _, o))| same_level_name(l, level) && o.len() >= 3 && cadaddy_geom::point_in_polygon(o, p))
            .min_by(|a, b| cadaddy_geom::shoelace(&a.1.2).abs().total_cmp(&cadaddy_geom::shoelace(&b.1.2).abs()))
            .map(|(i, _)| i)
    };
    // (distance, object, host); each object's host phrase.
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    let mut asks: Vec<Option<dob::Host>> = vec![None; found.len()];
    for (i, f) in found.iter().enumerate() {
        let Some(h) = f
            .keynote
            .as_ref()
            .filter(|_| f.how == How::Keynote)
            .and_then(|(_, t)| dob::note_objects(t).into_iter().find(|n| n.class.kind == f.kind))
            .and_then(|n| n.host)
        else {
            continue;
        };
        let own = room_of(&f.level, f.at);
        for (j, e) in hosts.iter().enumerate() {
            let dd = (e.at - f.at).len();
            if dd <= reach
                && same_level_name(&e.level, &f.level)
                && dob::names_host(&h.words, &e.have)
                && own.is_none_or(|ri| e.room_at == Some(ri))
                && pairs.len() < 400_000
            {
                pairs.push((dd, i, j));
            }
        }
        if let Some(a) = asks.get_mut(i) {
            *a = Some(h);
        }
    }
    let paired = dob::pair_nearest(pairs, found.len(), &(0..hosts.len()).collect::<Vec<_>>());
    let mut moved = 0;
    for ((f, j), h) in found.iter_mut().zip(paired).zip(asks) {
        let (Some(j), Some(h)) = (j, h) else { continue };
        let (Some(e), Some(class)) = (hosts.get(j), dob::class_by_kind(&f.kind)) else { continue };
        let (at, bottom) = at_host(e, &h.place, h.offset_in, class, upf);
        f.at = at;
        f.bottom_ft = bottom;
        f.host = e.label.clone();
        f.host_connects = e.outlet;
        moved += 1;
    }
    moved
}

/// A model element a note can put a class's object at: the outlet a wireless access point goes
/// over, the door a door-ajar box goes above (fix-note-device-per-instance).
pub(super) struct HostEl {
    /// Its kind's and type's words, upper case.
    pub(super) have: Vec<String>,
    /// What it is, for the object's basis (`low voltage outlet TV (1A2B)`).
    pub(super) label: String,
    pub(super) level: String,
    pub(super) at: cadaddy_geom::Vec2,
    /// Its centre and its top above its floor, inches, where the model says.
    pub(super) centre_in: Option<f64>,
    pub(super) top_in: Option<f64>,
    /// The way a wall device's face looks (an object beside it goes along its wall).
    pub(super) normal: Option<cadaddy_geom::Vec2>,
    /// A low-voltage outlet: the data connection of an object set over it.
    pub(super) outlet: bool,
    /// The room it is in ([`host_room`]), an index of the step's rooms.
    pub(super) room_at: Option<usize>,
}

/// The room (an index of `rooms`: level, name, outline) a host on `level` at `at` is in: the one
/// its own `room` property names (its words in the room's name), else the one holding it, else
/// the nearest within `margin` (a wall device stands in its wall, just outside the room's outline).
pub(super) fn host_room(
    level: &str,
    at: cadaddy_geom::Vec2,
    prop: &str,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
    margin: f64,
) -> Option<usize> {
    use super::doc_objects::words;
    let on = |l: &str| same_level_name(l, level);
    let want = words(prop);
    if !want.is_empty()
        && let Some(i) = rooms.iter().position(|(l, n, o)| {
            let have = words(n);
            on(l) && o.len() >= 3 && want.iter().all(|w| have.contains(w))
        })
    {
        return Some(i);
    }
    let edge = |o: &[cadaddy_geom::Vec2]| {
        o.iter()
            .zip(o.iter().cycle().skip(1))
            .map(|(a, b)| {
                let ab = *b - *a;
                let l2 = ab.dot(ab);
                let t = if l2 > 1e-12 { ((at - *a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
                (at - (*a + ab * t)).len()
            })
            .fold(f64::INFINITY, f64::min)
    };
    // (inside: the smallest room holding it first; else the nearest edge within the margin)
    let mut best: Option<(f64, usize)> = None;
    for (i, (_, _, o)) in rooms.iter().enumerate().filter(|(_, (l, _, o))| on(l) && o.len() >= 3) {
        let dd = if cadaddy_geom::point_in_polygon(o, at) { -1.0 / cadaddy_geom::shoelace(o).abs().max(1e-9) } else { edge(o) };
        if dd <= margin && best.is_none_or(|(b, _)| dd < b) {
            best = Some((dd, i));
        }
    }
    best.map(|(_, i)| i)
}

/// The model's elements a note's host can be ([`HostEl`]): every element the build made but the
/// building's parts and runs (the rules' `host_not_kinds`), with its words and its height.
pub(super) fn model_hosts(
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    upf: f64,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
) -> Vec<HostEl> {
    use super::doc_objects as dob;
    let r = dob::rules();
    let cap = r.max_hosts.clamp(1, 200_000);
    let number = |t: String| t.split_whitespace().next().and_then(|x| x.trim_end_matches('"').parse::<f64>().ok()).filter(|v| v.is_finite());
    let mut out = Vec::new();
    for e in d.model.iter().take(2_000_000) {
        if out.len() >= cap {
            break;
        }
        if super::wallgen::made_as(e).is_none() {
            continue;
        }
        let Some(kind) = super::elemprops::element_kind(e) else { continue };
        let kind = super::elemprops::reported_kind(e, kind).to_ascii_lowercase();
        if dob::is_run_kind(&kind) || r.host_not_kinds.iter().any(|k| k.eq_ignore_ascii_case(&kind)) {
            continue;
        }
        let Some(level) = super::elemprops::level_of(e) else { continue };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
        let ty: Vec<String> = ["type", "device_type", "description", "fixture_description", "legend", "name", "type_mark"]
            .iter()
            .map(|k| text(k))
            .filter(|t| !t.trim().is_empty())
            .collect();
        let said = format!("{} {}", kind.replace('_', " "), ty.join(" "));
        // Its height: the model's mounting height (a device's centre), a door's head; else its body's.
        let mut centre_in = number(text("mount_height")).or_else(|| number(text("height_aff")));
        let mut top_in = match kind.as_str() {
            "door" => number(text("height")),
            _ => centre_in.map(|c| c + number(text("faceplate_h")).unwrap_or(4.5) / 2.0),
        };
        if centre_in.is_none()
            && top_in.is_none()
            && let cadaddy_doc::EntityKind::Mesh(m) = &e.kind
        {
            let elevation = sp.level(&level).map_or(0.0, |l| l.elevation_ft);
            let zs = m.vertices.iter().take(200_000).map(|v| v.z).filter(|z| z.is_finite());
            let (lo, hi) = zs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
            let (lo_in, hi_in) = ((lo / upf - elevation) * 12.0, (hi / upf - elevation) * 12.0);
            if lo_in.is_finite() && hi_in.is_finite() && lo_in >= -6.0 && hi_in <= 40.0 * 12.0 {
                centre_in = Some((lo_in + hi_in) / 2.0);
                top_in = Some(hi_in);
            }
        }
        let normal = text("face_normal").split_once(',').and_then(|(x, y)| {
            let v = cadaddy_geom::Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?);
            (v.is_finite() && v.len() > 0.5).then_some(v)
        });
        let at = b.center() - super::bspec::stacked_by(e);
        let room_at = host_room(&level, at, &text("room"), rooms, r.host_room_margin_ft.max(0.0) * upf);
        out.push(HostEl {
            have: dob::words(&said),
            label: format!("{} ({})", said.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase(), e.handle.hex()),
            level,
            at,
            centre_in,
            top_in,
            normal,
            outlet: super::conduitroute::lv::is_outlet(&said),
            room_at,
        });
    }
    out
}

/// Where an object of `class` goes at its host by the note's relation (`place`: `on`, `at`,
/// `above`, `below`, `beside`) and distance (`offset_in`, else the rules'): its plan point and
/// its bottom above the floor (feet); `None` for the bottom when the host's height isn't known
/// (the class's own mounting then).
pub(super) fn at_host(
    h: &HostEl,
    place: &str,
    offset_in: Option<f64>,
    class: &super::doc_objects::Class,
    upf: f64,
) -> (cadaddy_geom::Vec2, Option<f64>) {
    let r = super::doc_objects::rules();
    let tall = class.size_in[2].max(0.1);
    let off = offset_in.unwrap_or(r.host_offset_in).clamp(0.0, 120.0);
    let feet = |v: f64| Some((v / 12.0).max(0.0)).filter(|f| f.is_finite());
    match place {
        "above" => (h.at, h.top_in.or(h.centre_in).and_then(|t| feet(t + off))),
        "below" => {
            let under = h.centre_in.map(|c| c - (h.top_in.unwrap_or(c) - c).abs());
            (h.at, under.and_then(|u| feet(u - off - tall)))
        }
        "beside" => {
            let along = h.normal.map_or(cadaddy_geom::Vec2::new(1.0, 0.0), |n| cadaddy_geom::Vec2::new(-n.y, n.x) / n.len());
            let step = (off + class.size_in[0].max(0.0) / 2.0 + 2.0) / 12.0 * upf;
            (h.at + along * step, h.centre_in.and_then(|c| feet(c - tall / 2.0)))
        }
        _ => (h.at, h.centre_in.and_then(|c| feet(c - tall / 2.0))),
    }
}

/// A keynote a typical room's view marks, calling for one object ([`typical_keynote_objects`]).
pub(super) struct TypicalKeyMark {
    pub(super) class: &'static super::doc_objects::Class,
    pub(super) num: String,
    pub(super) text: String,
    pub(super) via: &'static str,
}

/// The objects a keynote calls for at its marker in a typical room's view (an enlarged unit plan's
/// `PROVIDE 30A 120V RECEPTACLE FOR RANGE` by its kitchenette, Q6547): each marker laid into every
/// room of the view's type ([`lay_into_typical_rooms`]), one object a room, at the marker there, on
/// the room's level, as the view's devices are stamped. A note over every one there is (`ALL …`)
/// calls for none; a class counts on the sheets its trade tags it on.
pub(super) fn typical_keynote_objects(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<super::doc_objects::Found> {
    use super::doc_objects::{self as dob, Found, How};
    use super::keynotes;
    let named = |text: &str| dob::note_objects(text).into_iter().find(|x| !x.all);
    let has =
        |texts: &[cadaddy_mepfix::sheet_facts::TextItem]| keynotes::lists(texts).iter().any(|l| l.notes.iter().any(|n| named(&n.text).is_some()));
    let marks = |sub: &cadaddy_doc::Drawing, texts: &[cadaddy_mepfix::sheet_facts::TextItem]| -> Vec<ViewMark<TypicalKeyMark>> {
        let lists = keynotes::lists(texts);
        let (segs, boxes, rounds) = keynote_marker_shapes(sub, texts);
        let mut out = Vec::new();
        for (li, list) in lists.iter().enumerate() {
            for (num, at) in keynotes::owned_tags(texts, &segs, &boxes, &rounds, &lists, li) {
                let Some(n) = list.notes.iter().find(|n| n.number == num) else { continue };
                let Some(x) = named(&n.text) else { continue };
                let at = cadaddy_geom::Vec2::new(at[0], at[1]);
                let text = n.text.chars().take(KEYNOTE_TEXT_CHARS).collect();
                out.push(ViewMark { view_at: at, at, what: TypicalKeyMark { class: x.class, num, text, via: x.via } });
            }
        }
        out
    };
    let cap = dob::rules().max_elements.max(1);
    let k_in = super::perceive::units_per_inch(d);
    let mut found: Vec<Found> = Vec::new();
    lay_into_typical_rooms(
        d,
        job,
        TYPICAL_MARKER_MARGIN,
        &has,
        &marks,
        &mut |m: &ViewMark<TypicalKeyMark>, sheet: &str, title: &str, ri: usize, room: &JobRoom, q| {
            let k = &m.what;
            if found.len() >= cap || !dob::tagged_on(k.class, &cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(sheet))) {
                return;
            }
            let (name, level, outline, number) = room;
            let q = into_own_room(q, outline, 6.0 * k_in);
            found.push(Found {
                kind: k.class.kind.clone(),
                how: How::Keynote,
                sheet: sheet.to_string(),
                enlarged: true,
                level: level.clone(),
                meaning: k.text.clone(),
                source: format!("{sheet} keynote {}", k.num),
                at: q,
                keynote: Some((k.num.clone(), k.text.clone())),
                via: k.via.to_string(),
                via_source: if k.via.is_empty() { String::new() } else { format!("{sheet} keynote {}: {}", k.num, k.text) },
                typical: format!("{sheet} {title}, room {}", stamped_room(name, number, ri)),
                room: stamped_room(name, number, ri),
                ..Found::default()
            });
        },
    );
    found
}

/// The most review items one build asks for notes whose count isn't the plans'.
pub(super) const MAX_NOTE_COUNT_RFIS: usize = 50;

/// A level's plan region when it is a place in the building: finite, with area, and not a
/// placeholder far off every sheet (the no-plan region a level only the MEP plans give takes, an
/// empty extent) (Q6290).
pub(super) fn plan_region_of(g: Option<[f64; 4]>) -> Option<[f64; 4]> {
    g.filter(|r| r.iter().all(|v| v.is_finite() && v.abs() <= 1.0e8) && r[0] != r[2] && r[1] != r[3])
}

/// The panel and circuit a note names (`… CIRCUIT LA-12`, `PANEL LA CKT 9`), by the panel
/// schedules' names.
pub(super) fn circuit_of(text: &str, panels: &[String]) -> Option<(String, String)> {
    super::dampers::circuit_in(text, panels).filter(|(p, c)| !p.is_empty() && !c.is_empty())
}

pub(super) fn attribute_texts(d: &cadaddy_doc::Drawing) -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= 400_000 {
            break;
        }
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
        for a in ins.attribs.iter().take(64).filter(|a| !a.invisible) {
            let (value, at, h, rot) = (a.text.value.trim().to_string(), a.text.insert.xy(), a.text.height, a.text.rotation);
            if value.is_empty() || !at.is_finite() || !(h.is_finite() && h > 0.0) {
                continue;
            }
            out.push(cadaddy_mepfix::sheet_facts::TextItem { value, at, height: h, rotation: if rot.is_finite() { rot } else { 0.0 } });
        }
    }
    out
}

/// The texts in the blocks inserted on a drawing (a PDF import makes each drawing repeated on a
/// page a block: a damper tag drawn three times is one), where each insert puts them.
pub(super) fn block_texts(d: &cadaddy_doc::Drawing) -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
    use cadaddy_geom::Vec2;
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= 200_000 {
            break;
        }
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
        let Some(b) = d.block(&ins.block) else { continue };
        if b.entities.len() > 400 {
            continue;
        }
        let m = ins.transform(b.base.xy());
        for be in b.entities.iter() {
            let (value, at, height, rotation) = match &be.kind {
                cadaddy_doc::EntityKind::Text(t) => (t.value.trim().to_string(), t.insert.xy(), t.height, t.rotation),
                cadaddy_doc::EntityKind::MText(t) => (t.contents.trim().to_string(), t.insert.xy(), t.height, t.rotation),
                _ => continue,
            };
            if value.is_empty() || !at.is_finite() || !(height.is_finite() && height > 0.0) {
                continue;
            }
            let rot = if rotation.is_finite() { rotation } else { 0.0 };
            let p = m.apply(at);
            let up = m.apply(at + Vec2::new(-rot.sin(), rot.cos()) * height) - p;
            let along = m.apply(at + Vec2::new(rot.cos(), rot.sin())) - p;
            let h = up.len();
            if !(p.is_finite() && h.is_finite() && h > 0.0) {
                continue;
            }
            out.push(cadaddy_mepfix::sheet_facts::TextItem { value, at: p, height: h, rotation: along.y.atan2(along.x) });
        }
    }
    out
}

/// A floor built with at least this many walls is a real floor plan's worth of them ...
pub(super) const FEW_OPENINGS_MIN_WALLS: u64 = 50;
/// ... and one with fewer than a door or window per this many walls has its openings drawn on a
/// plan the build didn't read: a building's rooms have doors (a floor of rooms has about one per
/// five walls), its outside walls windows.
pub(super) const WALLS_PER_OPENING: u64 = 25;

/// A job finding for each level `model.build` (its `openings_by_level`) built with many walls and
/// almost no doors or windows: the plan it was built from draws few (another trade's plan, a
/// framing plan), or its swings weren't read. Says whether the level has an architectural floor
/// plan in the set as read, and how many pages classify couldn't identify (where it may be).
/// What the build made of the doors' hardware, the furniture and the casework (Q6835): read and
/// built counts, and why a part has none.
pub fn furnishings_summary(built: &Value) -> Value {
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let hw = &built["tradeChecks"]["doorHardware"];
    let doors = n(&hw["doors"]);
    let items = n(&hw["items_from_sets"]) + n(&hw["items_trade_practice"]);
    let hw_why = if doors == 0 {
        "no doors built"
    } else if n(&hw["sets_read"]) == 0 {
        "no hardware set read from the documents (no hardware schedule or specification sets given or found): every door took the trade-practice set, inferred, asked as an RFI"
    } else if n(&hw["trade_practice_set"]) > 0 {
        "some doors have no set the documents read give them: those took the trade-practice set, inferred, asked as an RFI"
    } else {
        ""
    };
    let part = |v: &Value, none: &str| {
        let (read, built_n) = (n(&v["read"]), n(&v["built"]));
        let why = if built_n > 0 {
            String::new()
        } else if v.is_null() {
            "not built: the build has no such step".to_string()
        } else {
            let notes: Vec<String> = v["notes"].as_array().into_iter().flatten().filter_map(Value::as_str).take(2).map(str::to_string).collect();
            if notes.is_empty() { none.to_string() } else { format!("{none}; {}", notes.join("; ")) }
        };
        json!({"read": read, "built": built_n, "repeated": n(&v["repeated"]), "why_none": why})
    };
    json!({
        "door_hardware": {
            "doors": doors, "sets_read": n(&hw["sets_read"]), "items_built": items,
            "set_by_door_list": n(&hw["set_by_door_list"]), "set_by_door_schedule": n(&hw["set_by_door_schedule"]),
            "set_by_size": n(&hw["set_by_size"]), "trade_practice_set": n(&hw["trade_practice_set"]), "why": hw_why,
        },
        "furniture": part(&built["furniture"], "no furniture read: none drawn as a furniture block, on a furniture layer, labelled, or in a room's linework at a furniture size"),
        "casework": part(&built["casework"], "no casework read from the plans or their casework schedule"),
    })
}

/// [`furnishings_summary`] as the job's progress line.
pub(super) fn furnishings_line(f: &Value) -> String {
    let hw = &f["door_hardware"];
    let part = |name: &str, v: &Value| {
        let why = v["why_none"].as_str().filter(|w| !w.is_empty()).map(|w| format!(" ({w})")).unwrap_or_default();
        format!("{name} read {} built {}{why}", v["read"], v["built"])
    };
    let hw_why = hw["why"].as_str().filter(|w| !w.is_empty()).map(|w| format!(" ({w})")).unwrap_or_default();
    format!(
        "  door hardware: {} doors, {} sets read, {} items built (set by door list {}, by door schedule {}, by size {}, trade practice {}){hw_why}; {}; {}",
        hw["doors"],
        hw["sets_read"],
        hw["items_built"],
        hw["set_by_door_list"],
        hw["set_by_door_schedule"],
        hw["set_by_size"],
        hw["trade_practice_set"],
        part("furniture", &f["furniture"]),
        part("casework", &f["casework"])
    )
}

/// The structural sheets' header schedule and opening details (Q6741), read off the set's
/// structural sheets that aren't plans (their typical details and schedules) and kept in the
/// spec's trades (`trades.headers`) for the framing layout.
/// The structural sheets' texts it read are handed on (the shear walls' schedules are on them too).
pub(super) fn header_documents_step(s: &mut Session, job: &GuidedJob) -> Result<Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)>> {
    let t = web_time::Instant::now();
    let r = super::tradeatoms::Rules::default();
    let mut docs = super::tradeatoms::headers::Docs::default();
    // The sections' typical framing details (Q6789), off the same sheets.
    let mut sections = super::tradeatoms::sections::Docs::default();
    let mut read = 0usize;
    let mut pages = Vec::new();
    for disc in cadaddy_mepfix::wordrules::words("sheets.header_disciplines") {
        for (number, d) in non_plan_pages(job, disc) {
            read += 1;
            let texts = cadaddy_mepfix::sheet_facts::texts(&d);
            if docs.schedule.is_none() {
                docs.schedule = super::tradeatoms::headers::read_schedule(&texts, &number, &r);
            }
            docs.details.extend(super::tradeatoms::headers::read_details(&texts, &number, &r, &guest_room_name));
            sections.details.extend(super::tradeatoms::sections::read_details(&texts, &number, &r));
            pages.push((number, texts));
        }
    }
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(pages) };
    let rows: usize = docs.schedule.iter().flat_map(|x| &x.columns).map(|c| c.rows.len()).sum();
    progress_line(&format!(
        "  opening headers from the structural sheets ({read} read): {}; {} detail(s) naming a header{} ({:.1} s)",
        docs.schedule.as_ref().map_or_else(
            || "no header schedule".to_string(),
            |x| format!(
                "{} ({} column(s): {}; {rows} rows)",
                x.source,
                x.columns.len(),
                x.columns.iter().map(|c| c.wall.clone().unwrap_or_else(|| "every wall".into())).collect::<Vec<_>>().join(", ")
            )
        ),
        docs.details.len(),
        if docs.details.is_empty() {
            String::new()
        } else {
            format!(": {}", docs.details.iter().map(|d| format!("{} ({})", d.source, d.beam.text)).collect::<Vec<_>>().join("; "))
        },
        t.elapsed().as_secs_f64()
    ));
    // The framing plans' notes naming a hanger at a beam (Q6789): off the job's drawing, which
    // keeps the plans (their sheets' spans of it).
    let mut plans_read = 0usize;
    for disc in cadaddy_mepfix::wordrules::words("sheets.header_disciplines") {
        let spans: Vec<&SheetSpan> = job
            .sheet_spans
            .iter()
            .filter(|sp| cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(&sp.sheet)).eq_ignore_ascii_case(disc))
            .collect();
        let Ok(d) = s.doc() else { break };
        for sp in spans.into_iter().take(MAX_PAGES_READ_AGAIN * 4) {
            plans_read += 1;
            let texts: Vec<cadaddy_mepfix::sheet_facts::TextItem> = d
                .model
                .iter()
                .filter(|e| (sp.lo..sp.hi).contains(&e.handle.0))
                .filter_map(|e| {
                    let (value, at, height, rotation) = match &e.kind {
                        cadaddy_doc::EntityKind::Text(t) => (t.value.clone(), t.insert.xy(), t.height, t.rotation),
                        cadaddy_doc::EntityKind::MText(t) => (t.contents.clone(), t.insert.xy(), t.height, t.rotation),
                        _ => return None,
                    };
                    (at.is_finite() && height.is_finite() && height > 0.0).then(|| cadaddy_mepfix::sheet_facts::TextItem {
                        value: value.trim().to_string(),
                        at,
                        height,
                        rotation: if rotation.is_finite() { rotation } else { 0.0 },
                    })
                })
                .take(MAX_SECTION_NOTE_TEXTS)
                .collect();
            sections.notes.extend(super::tradeatoms::sections::read_notes(&texts, &sp.sheet, &r));
        }
    }
    let laid: Vec<&super::tradeatoms::sections::Detail> = sections.by_condition().collect();
    progress_line(&format!(
        "  framing details from the structural sections: {} detail(s) with parts read; {} laid in by their condition{}; beam hanger {} ({plans_read} framing plan(s) read)",
        sections.details.len(),
        laid.len(),
        if laid.is_empty() {
            String::new()
        } else {
            format!(
                ": {}",
                laid.iter()
                    .map(|d| format!("{} ({})", d.source, d.parts.iter().map(|p| p.item()).collect::<Vec<_>>().join(", ")))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        },
        sections.beam_hanger().map_or_else(|| "named by no plan note".to_string(), |(p, src)| format!("{} ({src})", p.item()))
    ));
    docs.store(&mut sp);
    sections.store(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(pages)
}

/// The shear walls the structural sheets give (Q6790): the shear wall schedule, the anchor
/// schedule and the wall sheathing note off the structural sheets (`pages`: those that aren't
/// plans, as read for the headers; the plans' own texts too), and each framing plan's shear wall
/// and hold-down tags (texts that are the schedules' marks) put onto its levels' plans by `place`;
/// kept in the spec (`trades.shear`) for the framing layout.
/// Most structural plan views the shear walls' step reads.
pub(super) const MAX_STRUCTURAL_PLANS: usize = 40;

pub(super) fn shear_documents_step(
    s: &mut Session,
    job: &GuidedJob,
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    mut pages: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)>,
) -> Result<()> {
    use super::tradeatoms::shear;
    let t = web_time::Instant::now();
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let r = super::tradeatoms::Rules::default();
    let discs = cadaddy_mepfix::wordrules::words("sheets.header_disciplines");
    let refs: Vec<super::printmep::SheetRef> =
        job_sheet_refs(job).into_iter().filter(|x| discs.iter().any(|d| d.eq_ignore_ascii_case(&x.discipline)) && x.is_plan()).collect();
    // Each structural plan's texts (its whole sheet: a schedule beside its plan view), read once
    // per sheet for all its views.
    let mut plans: Vec<(super::printmep::SheetRef, usize)> = Vec::new();
    let mut sheet_texts: Vec<Vec<cadaddy_mepfix::sheet_facts::TextItem>> = Vec::new();
    {
        let d = s.doc()?;
        let mut seen: Vec<(String, [i64; 4])> = Vec::new();
        for x in refs.into_iter().take(MAX_STRUCTURAL_PLANS) {
            let key = (x.number.clone(), x.rect.map(|v| v.round() as i64));
            let i = match seen.iter().position(|k| *k == key) {
                Some(i) => i,
                None => {
                    let whole = super::printmep::SheetRef { view: None, ..x.clone() };
                    let sub = super::printmep::sheet_drawing(d, &whole);
                    // A tag the import made a symbol's attribute (a mark printed again and again)
                    // is read with the sheet's own lettering.
                    let mut texts = cadaddy_mepfix::sheet_facts::texts_with_tags(&sub);
                    texts.extend(block_texts(&sub));
                    pages.push((x.number.clone(), texts.clone()));
                    seen.push(key);
                    sheet_texts.push(texts);
                    sheet_texts.len() - 1
                }
            };
            plans.push((x, i));
        }
    }
    let (mut docs, boxes) = shear::read_sheets(&pages, &r);
    let (mut unplaced, mut off_plan) = (0usize, 0usize);
    // What each structural plan gave (for the job's log).
    let mut read_on: Vec<String> = Vec::new();
    if docs.schedule.is_some() || !docs.anchors.is_empty() {
        // Each sheet once, its marks put on every building level its views are of (a view the
        // set misreads, such as a part of the plan taken for an enlarged view of no level, still
        // lies on the sheet's plan: the placer says where).
        for (i, texts) in sheet_texts.iter().enumerate() {
            let views: Vec<&super::printmep::SheetRef> = plans.iter().filter(|p| p.1 == i).map(|p| &p.0).collect();
            let Some(first) = views.first() else { continue };
            let mut codes: Vec<String> = Vec::new();
            for x in views.iter().filter(|x| x.builds()) {
                for l in std::iter::once(&x.level).chain(&x.levels) {
                    if super::printmep::building_level(l) && !codes.iter().any(|c| c.eq_ignore_ascii_case(l)) {
                        codes.push(l.clone());
                    }
                }
            }
            if codes.is_empty() {
                read_on.push(format!("{} {} (level {:?}: not a building level's plan)", first.number, first.kind, first.level));
                continue;
            }
            let (mut found, mut in_view, mut put) = (0usize, 0usize, 0usize);
            let mine: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)> = boxes.iter().filter(|b| b.0 == first.number).map(|b| (b.1, b.2)).collect();
            let rects: Vec<[f64; 4]> = views.iter().map(|x| x.view.unwrap_or(x.rect)).collect();
            let inside = |p: cadaddy_geom::Vec2| {
                rects.iter().any(|[x0, y0, x1, y1]| p.x >= x0.min(*x1) && p.x <= x0.max(*x1) && p.y >= y0.min(*y1) && p.y <= y0.max(*y1))
            };
            for (mark, holdown, at) in shear::plan_marks(texts, &docs, &mine) {
                found += 1;
                if !inside(at) {
                    continue;
                }
                in_view += 1;
                for code in &codes {
                    let level = super::printmep::level_name(code);
                    let Some(sim) = place.and_then(|p| p([at.x, at.y], &level)) else {
                        unplaced += 1;
                        continue;
                    };
                    let on = sim.apply([at.x, at.y]);
                    let by_region = sp.levels.iter().find(|l| {
                        l.region
                            .is_some_and(|g| on[0] >= g[0].min(g[2]) && on[0] <= g[0].max(g[2]) && on[1] >= g[1].min(g[3]) && on[1] <= g[1].max(g[3]))
                    });
                    let Some(lv) = by_region.or_else(|| sp.levels.iter().find(|l| same_level_name(&l.name, &level))) else {
                        off_plan += 1;
                        continue;
                    };
                    let tag = shear::Tag { level: lv.name.clone(), mark: mark.clone(), at: on, sheet: first.number.clone() };
                    let list = if holdown { &mut docs.holdowns } else { &mut docs.tags };
                    if !list.iter().any(|o| o.level == tag.level && o.mark == tag.mark && (o.at[0] - on[0]).hypot(o.at[1] - on[1]) < 1.0) {
                        list.push(tag);
                        put += 1;
                    }
                }
            }
            read_on.push(format!("{} {} on {}: {found} marks, {in_view} in its views, {put} placed", first.number, first.kind, codes.join("/")));
        }
    }
    let per_level = |list: &[shear::Tag]| -> String {
        let mut m: BTreeMap<&str, usize> = BTreeMap::new();
        for x in list {
            *m.entry(x.level.as_str()).or_default() += 1;
        }
        if m.is_empty() { "none".to_string() } else { m.iter().map(|(l, n)| format!("{l} {n}")).collect::<Vec<_>>().join(", ") }
    };
    progress_line(&format!(
        "  shear walls from the structural sheets ({} read): {}; anchors {}; wall sheathing note {}; shear wall tags placed {}; hold-down tags placed {}{}{} ({:.1} s)",
        pages.len(),
        docs.schedule.as_ref().map_or_else(|| "no shear wall schedule".to_string(), |x| format!("{} ({} rows)", x.source, x.rows.len())),
        if docs.anchors.is_empty() { "none".to_string() } else { format!("{} ({} marks)", docs.anchor_source, docs.anchors.len()) },
        docs.panel.as_ref().map_or_else(|| "none".to_string(), |p| format!("{}\" ({})", p.0, p.1)),
        per_level(&docs.tags),
        per_level(&docs.holdowns),
        if unplaced + off_plan > 0 {
            format!("; {unplaced} not put onto a level's plan (no registration), {off_plan} off every level's plan")
        } else {
            String::new()
        },
        if read_on.is_empty() { String::new() } else { format!(" [{}]", read_on.join("; ")) },
        t.elapsed().as_secs_f64()
    ));
    docs.store(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(())
}

/// The layer values the set's legends and typical details state (Q6780), read off the sections,
/// details, legends and schedules of the disciplines the rules name and kept in the spec's trades
/// (`trades.layer_docs`) for the trades' layout; and, off the same sheets and the job's approved
/// window submittals, each window's frame depth and installed plane (Q6828, `trades.window_frames`)
/// for the windows' bodies.
pub(super) fn layer_documents_step(s: &mut Session, job: &GuidedJob) -> Result<()> {
    let t = web_time::Instant::now();
    let r = super::tradeatoms::Rules::default();
    let disciplines = r.words("layer_docs.disciplines");
    let kinds: Vec<String> = r.words("layer_docs.sheet_kinds").iter().map(|k| k.to_ascii_lowercase()).collect();
    let titles = r.words("layer_docs.title_words");
    let cap = r.num("layer_docs.max_pages", 40.0).clamp(0.0, 200.0) as usize;
    let rank = |_: &str, d: &str, kind: &str, title: &str| {
        let up = title.to_ascii_uppercase();
        (disciplines.iter().any(|x| x.eq_ignore_ascii_case(d))
            && (kinds.iter().any(|k| kind.contains(k.as_str())) || titles.iter().any(|w| up.contains(w.as_str()))))
        .then_some(0u8)
    };
    let mut docs = super::tradeatoms::details::LayerDocs::default();
    // The window details on the same sheets and the approved window submittals: each window's
    // frame depth and the plane it is set at (Q6828).
    let marks = super::bspec::current(s, "bim_build").map(|(sp, _)| super::wallgen::winframe::window_marks(&sp)).unwrap_or_default();
    let mut frames = super::wallgen::winframe::WindowFrames::default();
    let mut read = 0usize;
    for (number, d) in sheet_pages_ranked(job, &rank, false, cap, &BTreeSet::new()) {
        read += 1;
        let texts = cadaddy_mepfix::sheet_facts::texts(&d);
        docs.extend(super::tradeatoms::details::read(&texts, &number, &r));
        frames.extend(super::wallgen::winframe::read_sheet(&texts, &number, &marks));
    }
    frames.extend(super::wallgen::winframe::read_submittals(&job.submittals, &marks));
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    progress_line(&format!(
        "  layer values from the legends and typical details ({read} sheets read): {}; {} ({:.1} s)",
        docs.summary(),
        frames.summary(),
        t.elapsed().as_secs_f64()
    ));
    docs.store(&mut sp);
    frames.store(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(())
}

/// The notes that call for an item at every exposed corner (Q6869: `PROVIDE … CORNER GUARDS AT
/// ALL EXPOSED CORNERS`) and for a rail on the walls of a room type (Q6914: `BUMPER ON WALLS IN
/// CORRIDOR`), read off the plans of the disciplines the rules name (each plan's note covers its
/// levels; a finish plan's general notes also the floors no finish plan is drawn for) and off
/// their sheets that aren't plans (a general sheet's covers every level), and kept in the spec
/// (`trades.corner_notes`, `trades.wall_notes`) for the specialties' layout. Read every run (a
/// resumed job's spec may predate the reader).
pub(super) fn corner_documents_step(s: &mut Session, job: &GuidedJob) -> Result<()> {
    use super::tradeatoms::{corners, wallnotes};
    let t = web_time::Instant::now();
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let r = super::tradeatoms::Rules::default();
    let discs = r.words("specialties.corner_note_disciplines");
    let is_disc = |d: &str| discs.iter().any(|x| x.eq_ignore_ascii_case(d));
    let finish_words = r.words("specialties.wall_rail_finish_plan_words");
    let is_finish_plan = |title: &str| {
        let t = title.to_ascii_uppercase();
        finish_words.iter().any(|w| t.contains(w.as_str()))
    };
    let mut docs = corners::Docs::default();
    let mut rails = wallnotes::Docs::default();
    // The levels the set's finish plans are of.
    let mut finish_levels: Vec<String> = Vec::new();
    let (mut plans, mut others) = (0usize, 0usize);
    // Each plan sheet once (its views share its notes), its notes over every building level its
    // views are of.
    {
        let d = s.doc()?;
        let refs: Vec<super::printmep::SheetRef> = job_sheet_refs(job).into_iter().filter(|x| is_disc(&x.discipline) && x.is_plan()).collect();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for x in refs.iter().take(MAX_STRUCTURAL_PLANS * 4) {
            if !seen.insert(x.number.to_ascii_uppercase()) {
                continue;
            }
            let mut levels: Vec<String> = Vec::new();
            for v in refs.iter().filter(|v| v.number.eq_ignore_ascii_case(&x.number) && v.builds()) {
                for code in std::iter::once(&v.level).chain(&v.levels) {
                    if !super::printmep::building_level(code) {
                        continue;
                    }
                    let name = super::printmep::level_name(code);
                    let level = sp.levels.iter().find(|l| same_level_name(&l.name, &name)).map_or(name, |l| l.name.clone());
                    if !levels.iter().any(|l| l.eq_ignore_ascii_case(&level)) {
                        levels.push(level);
                    }
                }
            }
            if levels.is_empty() {
                continue;
            }
            let whole = super::printmep::SheetRef { view: None, ..x.clone() };
            let sub = super::printmep::sheet_drawing(d, &whole);
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            plans += 1;
            docs.extend(corners::read_notes(&x.number, &levels, &texts, &r));
            let finish_plan = x.kind == "plan" && is_finish_plan(&x.title);
            if finish_plan {
                for l in &levels {
                    if !finish_levels.iter().any(|f| f.eq_ignore_ascii_case(l)) {
                        finish_levels.push(l.clone());
                    }
                }
            }
            rails.extend(wallnotes::read_notes(&x.number, &levels, finish_plan, &texts, &r));
        }
    }
    // The general sheets and the disciplines' other sheets: every level.
    let cap = r.num("specialties.corner_note_max_pages", 12.0).clamp(0.0, 60.0) as usize;
    let rank = |_: &str, d: &str, _: &str, _: &str| is_disc(d).then_some(0u8);
    for (number, d) in sheet_pages_ranked(job, &rank, false, cap, &BTreeSet::new()) {
        others += 1;
        let texts = cadaddy_mepfix::sheet_facts::texts(&d);
        docs.extend(corners::read_notes(&number, &[], &texts, &r));
        rails.extend(wallnotes::read_notes(&number, &[], false, &texts, &r));
    }
    // A finish plan's general notes cover the floors no finish plan is drawn for.
    let building: Vec<String> = sp.levels.iter().filter(|l| !super::wallgen::roof_level(&sp.levels, &l.name)).map(|l| l.name.clone()).collect();
    rails.cover_undrawn_floors(&building, &finish_levels, &r.source_text("specialties.wall_rail_finish_plan_source"));
    progress_line(&format!(
        "  notes for every exposed corner and on the walls of a room type ({plans} plans, {others} other sheets read): {}; {} ({:.1} s)",
        docs.summary(),
        rails.summary(),
        t.elapsed().as_secs_f64()
    ));
    docs.store(&mut sp);
    rails.store(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(())
}

pub(super) fn roof_documents(s: &mut Session, job: &GuidedJob) -> Result<Value> {
    let (mut sp, true) = super::bspec::current(s, "bim_build")? else { return Ok(Value::Null) };
    let roofs: Vec<String> = sp.levels.iter().filter(|l| super::wallgen::roof_level(&sp.levels, &l.name)).map(|l| l.name.clone()).collect();
    if roofs.is_empty() {
        return Ok(Value::Null);
    }
    let index_levels: Vec<Value> = job.index.as_ref().and_then(|i| i.get("levels")).and_then(Value::as_array).cloned().unwrap_or_default();
    let rect = |r: [f64; 4]| {
        cadaddy_geom::Bounds2::new(cadaddy_geom::Vec2::new(r[0].min(r[2]), r[1].min(r[3])), cadaddy_geom::Vec2::new(r[0].max(r[2]), r[1].max(r[3])))
    };
    let mut out = Vec::new();
    let mut general_deck: Option<Option<(f64, String)>> = None;
    // The truss layout among the submittals (Q6690): the trusses it draws frame the main roof
    // (the lowest roof level), not a spacing across it. Several files are one layout.
    let main_roof = roofs
        .iter()
        .min_by(|a, b| {
            let el = |n: &str| sp.level(n).map_or(f64::INFINITY, |l| l.elevation_ft);
            el(a).total_cmp(&el(b))
        })
        .cloned();
    let truss_layout = {
        let (layouts, unread) = super::trusslayout::read_files(&job.submittals);
        for (f, e) in unread.iter().take(20) {
            progress_line(&format!("  truss layout: {f} not read: {e}"));
        }
        let mut all: Option<cadaddy_walk3d::TrussLayout> = None;
        for l in layouts {
            progress_line(&format!(
                "  truss layout {}: {} plan page(s), {} drawn trusses, {} designs",
                l.doc,
                l.pages.len(),
                l.pages.iter().map(|p| p.trusses.len()).sum::<usize>(),
                l.designs.len()
            ));
            match all.as_mut() {
                None => all = Some(l),
                Some(a) => {
                    a.doc = format!("{}; {}", a.doc, l.doc).chars().take(400).collect();
                    a.pages.extend(l.pages);
                    for d in l.designs {
                        if !a.designs.iter().any(|x| x.label.eq_ignore_ascii_case(&d.label)) {
                            a.designs.push(d);
                        }
                    }
                }
            }
        }
        all
    };
    for roof in &roofs {
        let of_level =
            |r: &SheetRegion| std::iter::once(&r.level).chain(r.levels.iter()).any(|l| !l.is_empty() && level_name(l).eq_ignore_ascii_case(roof));
        let mut regions: Vec<(String, cadaddy_geom::Bounds2)> = Vec::new();
        for r in job.sheet_regions.iter().filter(|r| r.not_built.is_empty() && of_level(r)) {
            // The whole sheet inside its border: the framing notes stand beside the plan.
            let b = rect(r.area.unwrap_or(r.rect));
            if !regions.iter().any(|(n, x)| *n == r.number && *x == b) {
                regions.push((r.number.clone(), b));
            }
        }
        let mut framing = super::exterior::read_framing(s.doc()?, &regions, roof);
        if let Some(layout) = truss_layout.clone().filter(|_| main_roof.as_ref() == Some(roof)) {
            match framing.as_mut() {
                Some(f) => f.layout = Some(layout),
                None => {
                    // No note names the framing: the layout's trusses, as deep as its tallest
                    // design (else the rule's usual), at the rule's spacing for what it doesn't draw.
                    let rule = super::exterior::framing_rule();
                    let tallest = layout.designs.iter().filter_map(|d| d.height_in).fold(None, |m: Option<f64>, h| Some(m.map_or(h, |m| m.max(h))));
                    let st = |read: bool| Some(if read { cadaddy_walk3d::ValueStatus::Read } else { cadaddy_walk3d::ValueStatus::Default });
                    framing = Some(cadaddy_walk3d::RoofFraming {
                        level: roof.clone(),
                        member: "truss".into(),
                        spacing_in: rule.spacing_in,
                        depth_in: tallest.unwrap_or(rule.depth_in),
                        spacing_status: st(false),
                        depth_status: st(tallest.is_some()),
                        bearing_ft: None,
                        deck_in: None,
                        deck_status: None,
                        source: format!("truss layout {}", layout.doc.chars().take(120).collect::<String>()),
                        layout: Some(layout),
                        area_members: Vec::new(),
                    });
                }
            }
        }
        if let Some(f) = framing.as_mut() {
            // No deck on its own sheets: the structural general notes' roof deck, read once.
            if f.deck_status != Some(cadaddy_walk3d::ValueStatus::Read) {
                let deck = general_deck.get_or_insert_with(|| structural_notes_deck(job));
                super::exterior::deck_from_general_notes(f, deck.as_ref());
            }
            super::exterior::settle_deck(s.doc()?, &sp, f);
        }
        // The level's elevation (the sections' top of plate or truss bearing) is where the
        // framing bears; the roof's surface, its level's floor, is on the members and deck.
        let assembly = super::exterior::assembly_ft(framing.as_ref());
        if let Some(f) = framing.as_mut()
            && let Some(level) = sp.levels.iter_mut().find(|l| l.name.eq_ignore_ascii_case(roof))
        {
            f.bearing_ft = Some(level.elevation_ft);
            level.elevation_ft += assembly;
            sp.exterior.framing.retain(|x| !x.level.eq_ignore_ascii_case(roof));
            sp.exterior.framing.push(f.clone());
        }
        let parapets: Vec<f64> = index_levels
            .iter()
            .find(|l| l.get("name").and_then(Value::as_str).is_some_and(|n| level_name(n).eq_ignore_ascii_case(roof)))
            .and_then(|l| l.get("parapets_ft"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).collect())
            .unwrap_or_default();
        // Each top with the facade whose elevation marks it (none: a section's), so a parapet
        // that steps keeps a top per facade; an index without them gives the tops alone.
        let tops: Vec<(f64, Option<cadaddy_walk3d::Side>)> = index_levels
            .iter()
            .find(|l| l.get("name").and_then(Value::as_str).is_some_and(|n| level_name(n).eq_ignore_ascii_case(roof)))
            .and_then(|l| l.get("parapet_tops"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        let h = t.get("height_ft").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0)?;
                        let side = t.get("facade").and_then(|f| serde_json::from_value::<cadaddy_walk3d::Side>(f.clone()).ok());
                        Some((h, side))
                    })
                    .take(64)
                    .collect()
            })
            .unwrap_or_default();
        let mut parapet = Value::Null;
        if let Some(low) = parapets.first().copied()
            && sp.exterior.level_parapets(roof).next().is_none()
        {
            let h = (low - assembly).max(0.0);
            let by_facade: Vec<&(f64, Option<cadaddy_walk3d::Side>)> = tops.iter().filter(|(_, f)| f.is_some()).collect();
            if by_facade.is_empty() {
                sp.exterior.parapets.push(cadaddy_walk3d::LevelParapet { level: roof.clone(), height_ft: h, ..Default::default() });
            } else {
                for (t, f) in tops.iter() {
                    let height_ft = (t - assembly).max(0.0);
                    sp.exterior.parapets.push(cadaddy_walk3d::LevelParapet { level: roof.clone(), height_ft, facade: *f, ..Default::default() });
                }
            }
            let facades: Vec<Value> = by_facade
                .iter()
                .map(|(t, f)| json!({"facade": f.map(|f| f.name().to_ascii_lowercase()), "height_ft": ((t - assembly).max(0.0) * 100.0).round() / 100.0}))
                .collect();
            parapet = json!({
                "height_ft": (h * 100.0).round() / 100.0,
                "above_bearing_ft": parapets,
                "by_facade": facades,
                "note": if parapets.len() > 1 && by_facade.is_empty() {
                    format!("the parapet is built at its lowest top all round; the sections and elevations also mark {} above the bearing where it steps up", parapets.iter().skip(1).map(|v| cadaddy_walk3d::feet(*v)).collect::<Vec<_>>().join(", "))
                } else if parapets.len() > 1 {
                    "each facade's parapet is built at the top its elevation marks; an edge no elevation marks takes its neighbour's".to_string()
                } else {
                    String::new()
                },
            });
        }
        if framing.is_some() || !parapet.is_null() {
            out.push(json!({"level": roof, "framing": framing, "parapet": parapet}));
        }
    }
    if out.is_empty() {
        return Ok(Value::Null);
    }
    // A trussed roof's girders bear on stud packs (Q6754): the structural sheets' girder bearing
    // detail, into the trades' facts the stud layout reads.
    let mut girder_detail = Value::Null;
    if sp.exterior.framing.iter().any(|f| f.member == "truss")
        && let Some(d) = structural_girder_detail(job)
    {
        progress_line(&format!(
            "  girder truss bearing: ({}) stud pack{} ({}: {})",
            d.studs,
            if d.continuous { ", continued down" } else { "" },
            d.sheet,
            d.quote
        ));
        girder_detail = json!({"studs": d.studs, "continuous": d.continuous, "sheet": d.sheet, "quote": d.quote});
        super::tradeatoms::store_girder_bearing_detail(&mut sp, &d);
    }
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(json!({"roofs": out, "girder_bearing": girder_detail}))
}

/// The girder bearing detail the set's structural sheets give (Q6754): their notes, details and
/// sections (not the plans), the details and typical-detail sheets first, read again from their
/// files.
pub(super) fn structural_girder_detail(job: &GuidedJob) -> Option<super::tradeatoms::GirderDetail> {
    let rank = |_: &str, discipline: &str, kind: &str, title: &str| {
        if !discipline.eq_ignore_ascii_case("s") || kind.contains("plan") {
            return None;
        }
        let t = title.to_ascii_uppercase();
        Some(if kind.contains("detail") || t.contains("DETAIL") || t.contains("TYPICAL") { 0 } else { 1 })
    };
    let pages = sheet_pages_ranked(job, &rank, true, MAX_PAGES_READ_AGAIN, &BTreeSet::new());
    let sheets: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> =
        pages.iter().map(|(n, d)| (n.clone(), cadaddy_mepfix::sheet_facts::texts(d))).collect();
    super::tradeatoms::girder_bearing_detail(&sheets)
}

/// The stud packs the set's structural sheets give (Q6792): their notes, details and sections
/// (not the plans), into the trades' facts the stud layout reads.
pub(super) fn wall_pack_documents(s: &mut Session, job: &GuidedJob) -> Result<Value> {
    let (mut sp, true) = super::bspec::current(s, "bim_build")? else { return Ok(Value::Null) };
    let rank = |_: &str, discipline: &str, kind: &str, title: &str| {
        if !discipline.eq_ignore_ascii_case("s") || kind.contains("plan") {
            return None;
        }
        let t = title.to_ascii_uppercase();
        Some(if kind.contains("detail") || t.contains("DETAIL") || t.contains("TYPICAL") { 0 } else { 1 })
    };
    let pages = sheet_pages_ranked(job, &rank, true, MAX_PAGES_READ_AGAIN, &BTreeSet::new());
    let sheets: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> =
        pages.iter().map(|(n, d)| (n.clone(), cadaddy_mepfix::sheet_facts::texts(d))).collect();
    let facts = super::tradeatoms::wall_pack_facts(&sheets);
    if facts.is_empty() {
        return Ok(Value::Null);
    }
    for f in facts.iter().take(12) {
        progress_line(&format!("  wall stud pack: {} [{}] ({}: {})", f.value, f.scope, f.source, f.quote));
    }
    let out = json!({"packs": facts.iter().map(super::tradeatoms::Fact::to_json).collect::<Vec<_>>()});
    super::tradeatoms::store_wall_packs(&mut sp, facts);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(out)
}

/// The roof deck the set's structural general notes give (`ROOF SHEATHING: NOMINAL 5/8"…`): the
/// structural sheets titled or typed as notes, read again from their files (the job's drawing
/// keeps the plans).
pub(super) fn structural_notes_deck(job: &GuidedJob) -> Option<(f64, String)> {
    let notes = |_: &str, discipline: &str, kind: &str, title: &str| {
        discipline.eq_ignore_ascii_case("s") && (kind.contains("note") || title.to_ascii_uppercase().contains("NOTES"))
    };
    let pages = pages_where(job, &notes);
    let texts: Vec<(String, String)> =
        pages.iter().flat_map(|(n, d)| cadaddy_mepfix::sheet_facts::texts(d).into_iter().map(move |t| (n.clone(), t.value))).collect();
    super::exterior::general_notes_deck(texts.iter().map(|(n, t)| (n.as_str(), t.as_str())))
}

/// Each framed floor's framing into the drafted spec (Q6400): the joists or floor trusses, their
/// depth and spacing as the notes on the floor's framing plans give them, by level (a building's
/// floors can be framed differently). The level's structural sheets are read first, else its
/// architectural ones; never another trade's (their notes name the joists they run between).
/// The lowest storey (on grade) and the roofs are not floors framed here. And each storey's
/// notes that say what its floor is built of (Q6408: its slab, its topping and deck), from the
/// same sheets, into the spec's floor notes. What was put in (null: nothing).
pub(super) fn floor_documents(s: &mut Session, job: &GuidedJob) -> Result<Value> {
    let (mut sp, true) = super::bspec::current(s, "bim_build")? else { return Ok(Value::Null) };
    let mut storeys: Vec<(String, f64)> = sp
        .levels
        .iter()
        .filter(|l| l.sheet.is_none() && !super::wallgen::roof_level(&sp.levels, &l.name))
        .map(|l| (l.name.clone(), l.elevation_ft))
        .collect();
    storeys.sort_by(|a, b| a.1.total_cmp(&b.1));
    let rect = |r: [f64; 4]| {
        cadaddy_geom::Bounds2::new(cadaddy_geom::Vec2::new(r[0].min(r[2]), r[1].min(r[3])), cadaddy_geom::Vec2::new(r[0].max(r[2]), r[1].max(r[3])))
    };
    let mut out = Vec::new();
    for (floor, _) in storeys.iter().skip(1).take(200) {
        let of_level =
            |r: &SheetRegion| std::iter::once(&r.level).chain(r.levels.iter()).any(|l| !l.is_empty() && level_name(l).eq_ignore_ascii_case(floor));
        let mut found = None;
        for discipline in ["S", "A"] {
            let mut regions: Vec<(String, cadaddy_geom::Bounds2)> = Vec::new();
            for r in job.sheet_regions.iter().filter(|r| r.not_built.is_empty() && r.discipline.eq_ignore_ascii_case(discipline) && of_level(r)) {
                // The whole sheet inside its border: the framing notes stand beside the plan.
                let b = rect(r.area.unwrap_or(r.rect));
                if !regions.iter().any(|(n, x)| *n == r.number && *x == b) {
                    regions.push((r.number.clone(), b));
                }
            }
            // The other views those sheets print (an enlarged plan of a stair, another level's
            // plan): the members labelled inside them are theirs, not this floor's (Q6822).
            let others: Vec<cadaddy_geom::Bounds2> = job
                .sheet_regions
                .iter()
                .filter(|r| r.discipline.eq_ignore_ascii_case(discipline) && !of_level(r) && regions.iter().any(|(n, _)| *n == r.number))
                .filter_map(|r| r.view.as_ref().map(|v| rect(v.rect)))
                .take(256)
                .collect();
            found = super::exterior::read_floor_framing(s.doc()?, &regions, &others, floor);
            if found.is_some() {
                break;
            }
        }
        if let Some(f) = found {
            sp.floor_framing.retain(|x| !x.level.eq_ignore_ascii_case(floor));
            out.push(json!({"level": floor, "framing": f}));
            sp.floor_framing.push(f);
        }
    }
    // What each storey's floor is built of (Q6408), the lowest's slab among them: the notes on
    // its structural sheets, else its architectural ones, that give a slab or a floor's layers.
    // The lowest storey's slab, where its own sheets say none, from the structural sheets that
    // name no level (the general notes, a foundation plan).
    let notes = super::floorasm::plan_notes(s.doc()?);
    let lowest = storeys.first().map(|l| l.0.clone());
    let no_level = |r: &SheetRegion| r.level.trim().is_empty() && r.levels.iter().all(|l| l.trim().is_empty());
    // The storey on grade's slab is read from every sheet that prints it, not only the first
    // discipline's (the notes disagreeing are picked between by rank when its floor is built,
    // Q6771), with the notes giving its vapor barrier, welded wire or base.
    let grade_texts: Vec<(String, cadaddy_geom::Vec2)> = match lowest {
        Some(_) => {
            let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = s
                .doc()?
                .model
                .iter()
                .filter(|e| {
                    super::wallgen::made_as(e).is_none() && matches!(e.kind, cadaddy_doc::EntityKind::Text(_) | cadaddy_doc::EntityKind::MText(_))
                })
                .take(2_000_000)
                .collect();
            super::perceive::texts(&ents)
                .into_iter()
                .filter(|(_, t, _, _)| !super::tradeatoms::slab_note_facts(t, "").is_empty() && !super::floorasm::is_floor_note(t))
                .take(400)
                .map(|(_, t, at, _)| (t, at))
                .collect()
        }
        None => Vec::new(),
    };
    for (floor, _) in storeys.iter().take(200) {
        let of_level =
            |r: &SheetRegion| std::iter::once(&r.level).chain(r.levels.iter()).any(|l| !l.is_empty() && level_name(l).eq_ignore_ascii_case(floor));
        let general = lowest.as_deref() == Some(floor.as_str());
        let mut all: Vec<cadaddy_walk3d::FloorNote> = Vec::new();
        // The level's own S and A sheets; for the storey on grade, the S sheets that name no level
        // (their slab notes), then those of another level (a foundation plan shared with the roof
        // framing: their slab-on-grade notes).
        for (discipline, pass) in [("S", 0u8), ("A", 0), ("S", 1), ("S", 2)] {
            if pass > 0 && !general {
                continue;
            }
            let mut found: Vec<cadaddy_walk3d::FloorNote> = Vec::new();
            for r in job.sheet_regions.iter().filter(|r| {
                r.not_built.is_empty()
                    && r.discipline.eq_ignore_ascii_case(discipline)
                    && match pass {
                        0 => of_level(r),
                        1 => no_level(r),
                        _ => !no_level(r) && !of_level(r),
                    }
            }) {
                let b = rect(r.area.unwrap_or(r.rect));
                let mine = notes.iter().filter(|(_, at)| b.contains(*at)).filter(|(t, _)| match pass {
                    0 => true,
                    1 => super::floorasm::is_slab_note(t),
                    _ => super::floorasm::on_grade_note(t),
                });
                let facts = grade_texts
                    .iter()
                    .filter(|_| general)
                    .filter(|(_, at)| b.contains(*at))
                    .filter(|(t, _)| pass < 2 || super::floorasm::on_grade_note(t));
                for (t, _) in mine.chain(facts) {
                    let text: String = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect();
                    if found.len() < 16 && !found.iter().chain(all.iter()).any(|n| n.text == text && n.source == r.number) {
                        found.push(cadaddy_walk3d::FloorNote { level: floor.clone(), text, source: r.number.clone() });
                    }
                }
            }
            all.extend(found);
            if !general && !all.is_empty() {
                break;
            }
        }
        if general {
            // The notes, sections, details and cover sheets that print the slab on grade, read
            // again from their files (the job's drawing keeps the plans).
            for (number, text) in slab_documents(job) {
                if all.len() < MAX_GRADE_NOTES && !all.iter().any(|n| n.text == text && n.source == number) {
                    all.push(cadaddy_walk3d::FloorNote { level: floor.clone(), text, source: number });
                }
            }
            // Structural sheets first (a fact the first note gives wins).
            all.sort_by_key(|n| u8::from(!cadaddy_mepfix::sheet_facts::discipline_of(&n.source).eq_ignore_ascii_case("S")));
        }
        if !all.is_empty() {
            sp.floor_notes.retain(|x| !x.level.eq_ignore_ascii_case(floor));
            let shown: Vec<String> = all.iter().take(8).map(|n| format!("{} ({})", n.text.chars().take(80).collect::<String>(), n.source)).collect();
            progress_line(&format!("  floor notes: {floor}: {} read: {}", all.len(), shown.join("; ")));
            out.push(json!({"level": floor, "floor_notes": all.iter().map(|n| json!({"text": n.text, "sheet": n.source})).collect::<Vec<_>>()}));
            sp.floor_notes.extend(all);
        }
    }
    if out.is_empty() {
        return Ok(Value::Null);
    }
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(json!({"floors": out}))
}

/// Most notes kept for the storey on grade's floor, most sheets read again for them.
pub(super) const MAX_GRADE_NOTES: usize = 48;
pub(super) const MAX_SLAB_PAGES: usize = 24;

/// The notes about the slab on grade the set prints off its plans (Q6771): the structural
/// sheets' general notes, sections and details, the architectural sections and details, and the
/// cover and general sheets' scope notes, each read again from its file: (sheet, note). Each
/// note's lines are joined ([`super::floorasm::page_notes`]); kept are those giving a slab, or
/// its vapor barrier, welded wire or base.
pub(super) fn slab_documents(job: &GuidedJob) -> Vec<(String, String)> {
    let rank = |_: &str, discipline: &str, kind: &str, title: &str| {
        let t = title.to_ascii_uppercase();
        let notes = kind.contains("schedule") || kind.contains("specification") || t.contains("NOTES");
        let cut = ["detail", "section"].iter().any(|k| kind.contains(k)) || t.contains("SECTION") || t.contains("DETAIL");
        match discipline {
            "s" if notes => Some(0),
            "s" if cut => Some(1),
            "s" => Some(2),
            "a" if cut => Some(3),
            "a" | "g" if kind.contains("cover") || notes => Some(4),
            "g" | "t" => Some(5),
            _ if kind.contains("cover") => Some(5),
            _ => None,
        }
    };
    let pages = sheet_pages_ranked(job, &rank, false, MAX_SLAB_PAGES, &BTreeSet::new());
    let keep = |t: &str| super::floorasm::is_slab_note(t) || !super::tradeatoms::slab_note_facts(t, "").is_empty();
    let mut out = Vec::new();
    for (number, d) in &pages {
        for note in super::floorasm::page_notes(&cadaddy_mepfix::sheet_facts::texts(d), &keep) {
            if out.len() >= MAX_GRADE_NOTES {
                return out;
            }
            out.push((number.clone(), note.chars().take(240).collect()));
        }
    }
    out
}
