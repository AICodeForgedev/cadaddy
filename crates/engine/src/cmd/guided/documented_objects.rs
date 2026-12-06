//! BIM build: the documented objects step (doc_objects_step) as phases over its DocObjects state.

use super::*;
use cadaddy_mepfix::key;

/// A sheet the documented objects are read off: its reference, texts, segments and rounds.
pub(super) struct DocObjectSheet {
    r: super::printmep::SheetRef,
    texts: Vec<cadaddy_mepfix::sheet_facts::TextItem>,
    segs: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>,
    rounds: Vec<(cadaddy_geom::Vec2, f64)>,
}

/// What the documented objects step's parts hand one another (Q6212): the spec it builds into,
/// the sheets and legends read, the objects found and what was made of them, for the findings and
/// the result.
#[derive(Default)]
pub(super) struct DocObjects {
    /// The building spec the objects go into.
    sp: cadaddy_walk3d::BuildingSpec,
    /// The in-line objects set in their pipes ([`super::inline::host_all`]).
    inline: Value,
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
    if !st.inline.is_null() {
        result["doc_objects_inline"] = std::mem::take(&mut st.inline);
    }
    Ok(())
}

/// The sheets the documented objects are read off and their legends' rows, schedules and room views (a
/// step of [`doc_objects_step`]).
pub(super) fn doc_objects_legends(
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
pub(super) fn doc_objects_sheets_read(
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
            dob::meaning(c, &sh.r.number, &sh.r.discipline, rows)
                .and_then(|e| dob::class_of(&e.meaning))
                .is_some_and(|k| k.from_tags && dob::tagged_on(k, &sh.r.discipline))
        };
        let mine = own_rows.get(&sh.r.number).cloned().unwrap_or_default();
        // Every tag of the sheet a legend gives a meaning (another step's objects too): a keynote
        // marker beside one describes that object (`RATED DAMPER …` beside an `FSD` tag).
        let any_code = |c: &str| dob::meaning(c, &sh.r.number, &sh.r.discipline, rows).is_some();
        let described: Vec<(Vec2, f64, String)> = super::dampers::tags(&sh.texts, &sh.segs, &sh.rounds, &mine, &any_code)
            .into_iter()
            .filter_map(|g| dob::meaning(&g.code, &sh.r.number, &sh.r.discipline, rows).map(|e| (g.at, g.height, e.meaning.to_ascii_uppercase())))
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
            let Some(e) = dob::meaning(&tag.code, &sh.r.number, &sh.r.discipline, rows) else { continue };
            let Some(class) = dob::class_of(&e.meaning).filter(|c| c.from_tags && dob::tagged_on(c, &sh.r.discipline)) else { continue };
            if let Some(title) = dob::of_another_schedule(&tag.code, &tag.number, class, scheduled) {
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
            read_by_sheet.push(json!({"sheet": sh.r.number, key::LEVEL: sh.r.level, "marks": by_class}));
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
pub(super) fn doc_objects_placed_once(
    s: &mut Session,
    job: &mut GuidedJob,
    r: &'static super::doc_objects::Rules,
    st: &mut DocObjects,
) -> Result<()> {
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
    // `equipment`; its spec row says it is an `ev_charger`, `EV CHARGER`), and the name its
    // schedule row gives it (a plumbing fixture schedule's circulator row: `RECIRCULATION PUMP`, its
    // kind only `pump`): a tag the schedule already placed is not built twice (Q6967).
    let equipment_words: BTreeMap<String, String> = sp
        .mep
        .equipment
        .iter()
        .take(200_000)
        .filter(|e| !e.tag.trim().is_empty())
        .map(|e| {
            let named = e.properties.get("FIXTURE").map(String::as_str).unwrap_or_default();
            (e.tag.trim().to_ascii_uppercase(), format!("{} {} {named}", e.kind.replace('_', " "), e.title))
        })
        .collect();
    // The scheduled equipment's tags (a unit's own, never a type's shared mark): a plan's tag read
    // here that the schedule's unit already carries is that unit, though the two readers put it
    // apart, each within the tag's reach of it (Q6983: a sump pump's `SP` placed by the schedule's
    // reader 5 ft from where this one reads it).
    let unit_tags: BTreeSet<String> = equipment_words.keys().map(|t| super::schedequip::tag_key(t)).filter(|t| !t.is_empty()).collect();
    // Each existing element's own unit tag, by its place in `existing` (empty: none).
    let mut unit_of: Vec<String> = Vec::new();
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
                        [tag, text_of(x, key::TYPE_MARK), text_of(x, "type"), text_of(x, "mark")]
                    })
                    .map(|t| t.trim().to_ascii_uppercase())
                    .filter(|t| !t.is_empty())
                    .collect();
                let scheduled = marks.iter().find(|m| schedule.contains_key(m.as_str())).cloned();
                if let Some(row) = scheduled.as_ref().and_then(|m| schedule.get(m)) {
                    ty = format!("{ty} {row}");
                }
                if !r.classes.iter().any(|c| dob::is_class(c, kind.as_str(), &ty)) {
                    return None;
                }
                let level = super::elemprops::level_of(e)?;
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                if b.is_empty() {
                    return None;
                }
                let mark = scheduled.unwrap_or_else(|| {
                    [key::TYPE_MARK, "type"]
                        .iter()
                        .flat_map(|k| std::iter::once(text_of(e, k)).chain(source.map(|x| text_of(x, k))))
                        .map(|t| t.trim().to_string())
                        .find(|t| !t.is_empty() && t.len() <= r.legend_code_chars.max(1) + 2 && !t.contains(' '))
                        .unwrap_or_default()
                });
                let unit = super::bimlook::made_tag(e, "tag").map(super::schedequip::tag_key).filter(|t| unit_tags.contains(t)).unwrap_or_default();
                Some(((kind.to_string(), ty, level, b.center() - super::bspec::stacked_by(e), mark), unit))
            })
            .take(200_000)
            .map(|(x, unit)| {
                unit_of.push(unit);
                x
            })
            .collect()
    };
    // Each object read to the one the model has there, nearest first, each used once: a keynote
    // calling for two where the plan already draws one adds one.
    let same_tag_reach = 2.0 * r.tag_reach_ft * upf;
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    for (i, f) in found.iter().enumerate() {
        let Some(class) = dob::class_by_kind(&f.kind) else { continue };
        // A keynote's marker stands off its object (on a leader): a wider reach.
        let reach = if f.how == How::Keynote { r.keynote_reach_ft.max(r.existing_reach_ft) } else { r.existing_reach_ft } * upf;
        let printed = if f.number.trim().is_empty() { f.code.clone() } else { format!("{}-{}", f.code, f.number) };
        let printed = super::schedequip::tag_key(&printed);
        let unit = f.how == How::Tag && unit_tags.contains(&printed);
        for (j, (k, ty, l, at, _)) in existing.iter().enumerate() {
            let dd = (*at - f.at).len();
            let reach = if unit && unit_of.get(j).is_some_and(|t| *t == printed) { reach.max(same_tag_reach) } else { reach };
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
pub(super) fn doc_objects_notes_called(s: &mut Session, r: &'static super::doc_objects::Rules, st: &mut DocObjects) -> Result<()> {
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
        model_hosts(s.doc()?, sp, upf, rooms)
    } else {
        Vec::new()
    };
    // A keynote's object its note puts at a host (`… ACCESS POINT MOUNTED OVER OUTLET`): at the
    // nearest such host by its marker in its own room (fix-note-device-per-instance).
    *keynote_hosted = if hosts.is_empty() { 0 } else { keynote_objects_to_hosts(found, &hosts, rooms, r.keynote_reach_ft.max(0.0) * upf, upf) };
    *host_calls = Vec::new();
    *no_host = Vec::new();
    for (number, level, text) in notes.iter() {
        for nm in dob::note_objects(text) {
            let (class, n, via) = (nm.class, nm.count, nm.via);
            let cite = format!("{number} note: {}", text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>());
            if !via.is_empty() {
                let pc = circuit_of(text, panels);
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
                let placed = place_at_hosts(&HostCall { class, n, host: h, level, number, cite: &cite, via }, &hosts, rooms, existing, found, upf);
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
            let hits = dob::rooms_of_type(&nm.rooms, rooms);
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
pub(super) fn doc_objects_counts_against_notes(r: &'static super::doc_objects::Rules, st: &mut DocObjects) -> Result<()> {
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
                    key::KIND: kind, "name": class.name, "note_count": g, "drawn": drawn, key::LEVEL: level, "sheet": number, "note": cite,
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
        let fits = dob::place_rooms(class, rooms, (!level.is_empty()).then_some(level.as_str()));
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
                kind: kind.to_string(),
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
                key::KIND: kind, "name": class.name, "count": *n - placed, key::LEVEL: if level.is_empty() { lowest.clone() } else { level.clone() }, "sheet": number, "note": cite,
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
        for b in format!("{}|{note}", text(key::KIND)).bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-N{:08x}", h as u32);
        let kind = cadaddy_walk3d::RfiKind::Conflict;
        let rfi = cadaddy_walk3d::Rfi {
            id: id.clone(),
            kind: Some(kind),
            severity: kind.severity(),
            level: text(key::LEVEL),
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
                    kind: kind.to_string(),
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
            rooms_called.push(json!({key::KIND: kind, "room_type": type_words, "rooms": hits.len(), "placed_in": placed, "each": n, "note": cite}));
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
pub(super) fn doc_objects_built(s: &mut Session, result: &mut Value, r: &'static super::doc_objects::Rules, st: &mut DocObjects) -> Result<()> {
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
    let slab = super::ugplan::slab_level(sp).unwrap_or_else(|| lowest.clone());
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
                if !super::elemprops::reported_kind(e, kind).as_str().to_ascii_lowercase().contains("receptacle") {
                    return None;
                }
                let level = super::elemprops::level_of(e)?;
                let b = cadaddy_doc::entity_bounds(d, e, 0);
                if b.is_empty() {
                    return None;
                }
                let ps = cadaddy_doc::props::read(&e.common.xdata);
                let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
                Some((e.handle, level, b.center() - super::bspec::stacked_by(e), text(key::CIRCUIT), text(key::ROOM)))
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

pub(super) fn doc_object_built(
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
    sources.insert(key::KIND.to_string(), format!("{} ({})", f.source, class.source));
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
        conn = json!({"via": "power", "receptacle": h.hex(), "drawn": true, key::CIRCUIT: circuit, "rating": rating, "source": note_cite});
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
pub(super) fn doc_object_connected(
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
            conn = json!({"via": "data", key::HOST: f.host, "source": f.source});
        }
        "power" => {
            let pc = circuit_of(&f.via_source, panels);
            let mut extra = BTreeMap::new();
            match &pc {
                Some((p, c)) => {
                    extra.insert("PANEL".into(), p.clone());
                    extra.insert("CIRCUIT".into(), c.clone());
                    props.insert("POWER".into(), format!("panel {p}, circuit {c}"));
                }
                None => match spare_on_nearest_panel(sp, &f.level, [at.x, at.y], spares_taken) {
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
            conn = json!({"via": "power", "box": b, key::PANEL: pc.as_ref().map(|x| x.0.clone()), key::CIRCUIT: pc.as_ref().map(|x| x.1.clone()), "source": why});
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
            "tag": tag, key::KIND: class.kind, "read_as": f.how.label(), "sheet": f.sheet, "also_on": f.also, key::LEVEL: f.level, key::ROOM: room,
            "code": f.code, "documents_call_it": f.meaning.chars().take(120).collect::<String>(), "source": f.source,
            "at_ft": [(at.x / upf * 10.0).round() / 10.0, (at.y / upf * 10.0).round() / 10.0], "bottom_ft": (bottom * 100.0).round() / 100.0,
            "scope": scope, "connection": conn, "fa_modules": modules, "remote_test_station": rts, "proposed": f.how == How::Note, "unsure": f.how == How::Note, key::TYPE_MARK: f.type_mark,
        }));
    }
    Ok(())
}

/// The typical rooms' objects and loads checked, the new equipment and receptacle fixes made, the
/// site tags and the hosts' calls (a step of [`doc_objects_step`]).
pub(super) fn doc_objects_typical_and_hosts(
    s: &mut Session,
    job: &mut GuidedJob,
    r: &'static super::doc_objects::Rules,
    st: &mut DocObjects,
) -> Result<()> {
    use super::doc_objects::{self as dob};

    let DocObjects { sp, found, host_calls, no_host, new_equipment, receptacle_fixes, site_tags, loads, load_checks, typical_built, inline, .. } = st;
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
            load_checks.push(json!({key::KIND: kind, "built": n, "load_calculation": counted, "agrees": agrees, "lines": lines}));
        }
    }
    // An in-line object (a recirculation pump a tag names) is set in its pipe before it is
    // built: centred on the pipe's axis at its height, its drawn place kept (Q6967).
    *inline = super::inline::host_all(sp, Some(new_equipment));
    let made = build_new_mep(s, std::mem::take(sp), Vec::new(), new_equipment)?;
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
                if store.get(key::KEYNOTE).is_none_or(|p| !p.has_value()) {
                    store.set(key::KEYNOTE, Prop::new(cite.clone(), note.clone()));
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
                        v[key::KIND].as_str().unwrap_or(""),
                        v["relation"].as_str().unwrap_or("").to_ascii_lowercase(),
                        v[key::HOST].as_str().unwrap_or("").to_ascii_lowercase(),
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
                        v[key::KIND].as_str().unwrap_or(""),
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
pub(super) fn doc_objects_findings(job: &mut GuidedJob, result: &mut Value, st: &mut DocObjects) -> Result<()> {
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
                .map(|c| format!("{} {} vs {}", c[key::KIND].as_str().unwrap_or(""), c["built"], c["load_calculation"]))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    result["doc_objects"] = json!({
        "built": total, "by_kind": by_kind, "connection_boxes": boxes, "marks_read": marks_read, "already_in_model": already,
        "proposed": proposed, "proposed_not_placed": proposed_not_placed, "proposed_by_rule": rule_only.len(), "rooms_called": rooms_called, "host_calls": host_calls, "notes_matching_no_host": no_host, "keynote_objects_at_hosts": keynote_hosted, "unpowered": unpowered, "notes_over_all": rules_over_all, "notes_calling_for_none": not_calls, "keynotes_describing_a_tagged_object": tagged_by_keynote, "marks_on_unplaced_plans": unplaced.iter().map(|(k, (n, sh, _))| json!({key::KIND: k, "marks": n, "sheet": sh})).collect::<Vec<_>>(), "remote_test_stations_shown": remote_tests, "elements": listed,
        "sheets": read_by_sheet, "legend_rows": legend_used, "unregistered": unregistered, "tags_of_other_schedules": of_other_schedules,
        "notes_naming": named.iter().map(|(k, (n, via, sh, _, cite, given))| json!({key::KIND: k, "count": n, "count_given": given, "via": via, "sheet": sh, "note": cite})).collect::<Vec<_>>(),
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
