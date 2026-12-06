//! BIM build: the spec step's parts (the draft's guesses, the M/P runs and opening schedules, the rooms and level regions, the MEP onto the plans).

use super::*;
use cadaddy_mepfix::key;

/// A question for each guess the spec draft flags (a step of [`step_spec_drafted`]).
pub(super) fn spec_guesses(job: &mut GuidedJob, spec: &Value) {
    // Check for guesses that should be flagged.
    if let Some(guesses) = spec.get("guesses").and_then(Value::as_array) {
        for g in guesses.iter().take(MAX_QUESTIONS_PER_STAGE) {
            let key = g.get("key").and_then(Value::as_str).unwrap_or("?");
            let why = g.get("why").and_then(Value::as_str).unwrap_or("unknown reason");
            let qid = job.next_qid(StageName::BimBuild);
            let q = Question {
                id: qid,
                stage: StageName::BimBuild,
                question: format!("Building spec guessed {key} ({why}) — accept?"),
                why: "The building spec was drafted from plan features; some parts are guesses".into(),
                choices: vec!["Accept guess".into(), "Provide correct value".into()],
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: None,
                    values: Some(g.clone()),
                    handles: Vec::new(),
                    tiled_crops: None,
                    leftovers: Vec::new(),
                }),
                default: Some("Accept guess".into()),
                answer_schema: None,
                answer: None,
                answered_by: None,
                answered_at: None,
                kind: QuestionKind::Doubt,
            };
            if let Some(st) = job.stage_mut(StageName::BimBuild) {
                st.questions.push(q);
            }
        }
    }
}

/// The M and P plans' runs and the door and window schedules (read and answered) into the
/// drafted spec (a step of [`step_spec_drafted`]).
pub(super) fn spec_mep_and_openings(s: &mut Session, job: &mut GuidedJob) -> Result<()> {
    // The drafted spec is the plans' alone: the M and P plans' runs go back in, each on
    // its level, so the build makes them.
    if let Some(mep) = job.mep.clone().filter(|m| !m.runs.is_empty() || !m.terminals.is_empty() || !m.equipment.is_empty())
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        let runs = mep.runs.len();
        super::printmep::merge_mep(&mut sp, mep, &[]);
        // The circuits' estimated routes just above each level's ceiling; the runs the
        // drawings give no height in their level's plenum, under the floor above.
        super::printcond::seat_heights(&mut sp);
        let seated = super::mep::seat_in_plenum(&mut sp);
        if seated > 0 {
            progress_line(&format!("  MEP runs with no height of their own seated in their level's plenum: {seated}"));
        }
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        job.audit("mep_merged", "pipeline", None, Some(StageName::BimBuild), Some(json!({"runs": runs})));
    }
    // The door and window schedules the devices stage read go in too: the build sizes each
    // tagged opening from its row, and each door takes its row's number, type, rating and
    // hardware set.
    if let Some(read) =
        job.stage(StageName::Devices).and_then(|st| st.result.as_ref()).and_then(|r| r.get("schedules")).and_then(super::schedules::read_back)
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
        && sp.schedule.rows.is_empty()
    {
        let rows = read.rows.len();
        sp.schedule = read;
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        job.audit("opening_schedules", "pipeline", None, Some(StageName::BimBuild), Some(json!({"rows": rows})));
    }
    // The door and window rows the sheet answers gave (Q6836), over the rows read.
    let answered_openings = super::sheetanswers::answered_openings(job);
    if !answered_openings.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        let n = super::sheetanswers::merge_openings(&mut sp.schedule, answered_openings);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        progress_line(&format!("  door and window schedules: {n} row(s) given by answers"));
        job.audit("answered_opening_schedules", "pipeline", None, Some(StageName::BimBuild), Some(json!({"rows": n})));
    }
    Ok(())
}

/// The rooms stage's rooms into the drafted spec, each level's region from its architectural
/// floor plan, a roof level where none is planned, the sheets' links and the MEP runs tidied (a
/// step of [`step_spec_drafted`]).
pub(super) fn spec_rooms_and_regions(s: &mut Session, job: &mut GuidedJob) -> Result<()> {
    // The rooms stage's rooms go in too: the drafted spec had none, so the build made no
    // room elements (and every later room read traced the whole print set again).
    let read: Vec<Value> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // How many rooms of a level carry each name: a name several carry is a unit type
    // (every DOUBLE Q of the floor), one a single room carries is that room's (LOBBY).
    let mut named: BTreeMap<(String, String), usize> = BTreeMap::new();
    // And those of the rooms traced on the plan alone (Q6899: a name the room tags no
    // outline was traced round give it too).
    let mut named_traced: BTreeMap<(String, String), usize> = BTreeMap::new();
    for r in &read {
        let level = r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string();
        let name = r.get("name").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        if !super::rooms_stage::untraced_tag(r) {
            *named_traced.entry((level.clone(), name.clone())).or_default() += 1;
        }
        *named.entry((level, name)).or_default() += 1;
    }
    let found: Vec<cadaddy_walk3d::SpecRoom> = read
        .iter()
        .filter_map(|r| {
            let name = r.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let number = r.get("number").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).map(String::from);
            // A numbered room with a unit type for a name goes by its number alone: a type
            // label would claim the first room so named. The traced room takes its name
            // from the labels in its outline.
            let level = r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string();
            let key = (level, name.to_ascii_uppercase());
            let type_name = named.get(&key).is_some_and(|n| *n > 1);
            // A room tag no outline was traced round on the plan: traced on its storey's
            // floor from where the tag is (Q6899). Put there, its name claims no other
            // room of it: it keeps its name. So does a numbered room whose name only those
            // tags print again (its tag's place given too).
            let shared_with_untraced = number.is_some() && type_name && named_traced.get(&key).is_some_and(|n| *n <= 1);
            let at = r
                .get("at")
                .and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?]))
                .filter(|a| a.iter().all(|v| v.is_finite()) && (super::rooms_stage::untraced_tag(r) || shared_with_untraced));
            let name = if number.is_some() && type_name && at.is_none() { String::new() } else { name };
            (!name.is_empty() || number.is_some()).then(|| cadaddy_walk3d::SpecRoom { name, number, at, ..Default::default() })
        })
        .collect();
    if !found.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        for r in found {
            if !sp.rooms.iter().any(|x| x.name == r.name && x.number == r.number) {
                sp.rooms.push(r);
            }
        }
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // Each level's region is its architectural floor plan's view: the draft guessed the
    // upper floors' regions from stray objects (slivers), so their walls weren't built.
    // (Its floor plan where one is titled so, not its finish or furniture plan.)
    let arch: Vec<&SheetRegion> =
        job.sheet_regions.iter().filter(|r| r.kind == "plan" && r.not_built.is_empty() && r.discipline.eq_ignore_ascii_case("A")).collect();
    // Each plan with its place among its level's plans (titled as a floor plan, plainly,
    // how many levels it draws): the one the draft read is the one built (Q6676).
    let arch_plans: Vec<(String, [f64; 4], bool, bool, usize)> = floor_plans_first(job, arch)
        .into_iter()
        .map(|r| {
            let (rect, floor, plain, levels) = plan_rank(job, r);
            (r.level.clone(), rect, floor, plain, levels)
        })
        .collect();
    if !arch_plans.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        let key = |l: &str| {
            let l = l.trim().to_ascii_uppercase();
            let digits: String = l.chars().filter(char::is_ascii_digit).collect();
            if digits.is_empty() { l.trim_start_matches("LEVEL").trim().chars().take(1).collect() } else { digits }
        };
        for level in &mut sp.levels {
            let want = key(&level.name);
            let rects: Vec<([f64; 4], bool, bool, usize)> =
                arch_plans.iter().filter(|(l, ..)| !l.is_empty() && key(l) == want).map(|x| (x.1, x.2, x.3, x.4)).collect();
            if let Some(r) = level_plan_rect(rects) {
                progress_line(&format!("  level {}: region from its architectural plan {:?}", level.name, r.map(|v| v.round())));
                level.region = Some(r);
            }
        }
        // A level without a floor plan (the roof) or with a placeholder region takes the
        // region of the level below: a far-off placeholder put its devices a billion units
        // away and the whole-building view framed a dot.
        let mut below: Option<[f64; 4]> = None;
        for level in &mut sp.levels {
            let placeholder = level.region.is_none_or(|r| r.iter().any(|v| !v.is_finite() || v.abs() > 1.0e8));
            if placeholder && let Some(r) = below {
                progress_line(&format!("  level {}: no plan of its own, uses the region below", level.name));
                level.region = Some(r);
            }
            below = level.region.filter(|r| r.iter().all(|v| v.is_finite() && v.abs() <= 1.0e8)).or(below);
        }
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // A building of storeys and no roof level (a one-storey set whose roof plan shares
    // the floor plan's sheet, so no plan is the roof's) gets one, at the roof the levels
    // stage read: never no roof at all (Q6772).
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let read = job.stage(StageName::Levels).and_then(|st| st.result.as_ref()).and_then(super::exterior::roof_reading);
        if let Some(note) = super::exterior::ensure_roof_level(&mut sp, read) {
            progress_line(&format!("  {note}"));
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
    }
    // Where each sheet of the set sits, so what lies on the other disciplines' sheets
    // is theirs (not "outside every level's region").
    if !job.sheet_regions.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        add_sheet_links(&mut sp, &job.sheet_regions);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // Runs whose size wasn't read: one larger than any size the system's tags give on its
    // level is two unrelated lines measured; it takes the system's usual tagged size. And a
    // run drawn over the same segment again (traced back and forth) is one run.
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let upf = sp.units_per_foot;
        let ducts: BTreeSet<String> = sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Duct).map(|y| y.name.clone()).collect();
        let (sized, dropped) = tidy_runs(&mut sp.mep.runs, upf, &ducts);
        if sized + dropped > 0 {
            progress_line(&format!("  MEP runs tidied: {sized} unread sizes set from the tags, {dropped} repeated runs dropped"));
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
    }
    Ok(())
}

/// The MEP plans' runs, terminals and equipment onto the levels' architectural plans by their
/// sheets' registrations, the building's shells and circulation found first, the drawn MEP
/// tidied, the water and ceilings derived, the scheduled equipment the plans tag built in, what
/// lies outside the building left out (a step of [`step_spec_drafted`]).
pub(super) fn mep_onto_plans(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx {
        placer, placer_log, sheet_views, shells, loop_corners, circulation, left_out, room_view_circuits, no_water_levels, fed_water, ..
    } = cx;
    // The MEP plans' runs, terminals and equipment were read in their own sheet's place
    // (the sheets sit side by side): each is put onto its level's architectural plan by
    // its sheet's registration (shared door and room numbers), so it is in the building.
    // With no architectural plan in the set there is nothing to place onto: the items stay
    // where their sheets draw them.
    // (Or, with no architectural floor plans, onto the plans the floors were taken from.)
    let reference = placement_discipline(job);
    if let Some(reference) = reference.as_deref()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        let shell = shells
            .get_or_insert_with(|| {
                let (shells, found, corners) = building_shells(s, &sp, job);
                *circulation = found;
                *loop_corners = corners;
                shells
            })
            .clone();
        let (place, log) =
            arch_placer(s.doc()?, &sp, &shell, enlarged_fits(job), &sheet_import_scales(job), reference, sheet_views, room_types(&job_rooms(job)));
        let place = answered_placer(job, place, &log);
        *placer_log = Some(log);
        let sim = placer.insert(held_placer(place));
        let (upf_runs, roof_read, dropped, est_left) =
            mep_runs_onto_plans(s, job, &mut sp, &**sim, placer_log, sheet_views, left_out, room_view_circuits)?;
        runs_tidied_and_water_derived(s, job, &mut sp, circulation, upf_runs, no_water_levels, fed_water)?;
        ceilings_and_typical_mech(s, job, &mut sp, circulation, upf_runs)?;
        let (m_pages, mut found) = scheduled_equipment_read(s, job, &mut sp, &**sim)?;
        scheduled_equipment_joined(s, job, &mut sp, &mut found, &m_pages, &roof_read)?;
        // Each roof unit's line set to the indoor unit its schedule row pairs it with.
        let sets = super::schedequip::line_sets(&mut sp);
        if sets > 0 {
            progress_line(&format!("  refrigerant line sets from the roof units to the units they serve: {sets}"));
        }
        // Nothing more than 5' outside its storey's shell: past it, it isn't in the
        // building (site work, or a reading put in the wrong place). Out, and said.
        let before_out = (sp.mep.runs.len(), sp.mep.terminals.len(), sp.mep.equipment.len());
        // What lies on its level's plan outside the walls (a patio, a canopy) is on the floor
        // (Q6679).
        let plan_regions = level_plan_regions(&sp);
        let off = |level: &str, p: [f64; 2]| off_the_floor(&shell, &plan_regions, level, p, upf_runs);
        sp.mep.runs.retain(|r| !r.points.iter().any(|p| off(&r.level, *p)));
        sp.mep.terminals.retain(|t| !off(&t.level, t.at));
        sp.mep.equipment.retain(|e| !off(&e.level, e.min) && !off(&e.level, e.max));
        let out = (before_out.0 - sp.mep.runs.len(), before_out.1 - sp.mep.terminals.len(), before_out.2 - sp.mep.equipment.len());
        if out.0 + out.1 + out.2 > 0 {
            progress_line(&format!(
                "  MEP outside the building (more than {OUTSIDE_SHELL_FT}' past its storey's shell and off its plan), left out: {} runs, {} terminals, {} equipment",
                out.0, out.1, out.2
            ));
            job.add_finding(
                StageName::BimBuild,
                "MEP outside the building",
                &format!(
                    "{} runs, {} terminals and {} pieces of equipment land more than {OUTSIDE_SHELL_FT} ft outside their storey's walls and off its plan (site work, or a sheet placed wrong); they are not in the model",
                    out.0, out.1, out.2
                ),
                2,
                vec!["Check those sheets' registration onto the plans".into()],
                None,
                false,
            );
        }
        if dropped.0 + dropped.1 + dropped.2 > 0 {
            job.add_finding(
                StageName::BimBuild,
                "MEP items not placed",
                &format!(
                    "{} drawn runs, {} terminals and {} pieces of equipment are on sheets that don't line up with an architectural plan; they are not drawn{}",
                    dropped.0,
                    dropped.1,
                    dropped.2,
                    if est_left > 0 { format!(" ({est_left} pieces of estimated circuit routes, drawn on no print, are left out too)") } else { String::new() }
                ),
                2,
                vec!["Register those sheets onto their level's plan".into()],
                None,
                false,
            );
        }
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(())
}

/// The MEP runs, terminals, inverts and equipment put onto their levels' plans by the sheets'
/// registrations, a typical room's plan's runs stamped into its rooms, what can't be placed left
/// out with why (a step of [`mep_onto_plans`]).
pub(super) fn mep_runs_onto_plans(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    sim: &dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
    placer_log: &Option<PlacerLog>,
    sheet_views: &SheetViews,
    left_out: &mut Vec<Value>,
    room_view_circuits: &mut BTreeSet<String>,
) -> Result<(f64, BTreeSet<String>, (usize, usize, usize), usize)> {
    // Architecture is the rule: what can't be put onto the plans isn't drawn (a finding).
    let before = (sp.mep.runs.len(), sp.mep.terminals.len(), sp.mep.equipment.len());
    // Which sheets' runs can't be placed (both ends, or one end off the plan), and how
    // much of them: where a registration is missing.
    let upf_runs = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // By (an estimated route's piece, sheet on level).
    let mut unplaced: BTreeMap<(bool, String), (usize, f64)> = BTreeMap::new();
    // A circuit's estimated route drawn in a view of rooms (a typical-room plan) that
    // can't be placed: each room's own circuits go in instead (with the devices
    // stamped into the rooms), so it isn't a missing registration.
    let estimated = |r: &cadaddy_walk3d::MepRun| r.system == super::printcond::CIRCUIT_SYSTEM;
    let lost: BTreeSet<String> = sp
        .mep
        .runs
        .iter()
        .filter(|r| estimated(r) && r.points.first().is_none_or(|p| sim(*p, &r.level).is_none()))
        .map(|r| sheet_key(&r.source_sheet))
        .collect();
    let views = if lost.is_empty() { BTreeMap::new() } else { room_view_regions(s.doc()?, job, &lost) };
    let mut in_views = 0usize;
    // Each unplaced key's first run: its sheet, level and the point not placed.
    let mut run_miss: BTreeMap<(bool, String), (String, String, [f64; 2])> = BTreeMap::new();
    // The runs no registration places, with what the report says of them: a typical
    // room's plan's go into its rooms below.
    let mut lost_runs: Vec<((bool, String), f64, cadaddy_walk3d::MepRun)> = Vec::new();
    sp.mep.runs.retain_mut(|r| {
        let start = r.points.first().and_then(|p| sim(*p, &r.level));
        let end = start.and_then(|_| r.points.last().and_then(|p| sim(*p, &r.level)));
        match (start, end) {
            (Some(t), Some(_)) => {
                r.points.iter_mut().for_each(|p| *p = t.apply(*p));
                true
            }
            _ if in_room_view(r, &views) => {
                in_views += 1;
                if let Some(c) = super::printcond::circuit_of_run(r) {
                    room_view_circuits.insert(c.to_string());
                }
                false
            }
            _ => {
                let why = if start.is_some() { " one end" } else { "" };
                let ft = r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf_runs;
                // An estimated route's piece is not drawn conduit: said apart, so a
                // count of unplaced runs is never read as drawn work left out.
                let key = (estimated(r), format!("{} on {}{why}", if r.source_sheet.is_empty() { "?" } else { &r.source_sheet }, r.level));
                // The point that wasn't placed, for why (Q6679).
                let miss = if start.is_some() { r.points.last() } else { r.points.first() };
                if let Some(p) = miss
                    && !run_miss.contains_key(&key)
                {
                    run_miss.insert(key.clone(), (r.source_sheet.clone(), r.level.clone(), *p));
                }
                if lost_runs.len() < MAX_STAMPED {
                    lost_runs.push((key, ft, r.clone()));
                } else {
                    let e = unplaced.entry(key).or_default();
                    e.0 += 1;
                    e.1 += ft;
                }
                false
            }
        }
    });
    // A typical room's plan's pipes and ducts (ENLARGED GUESTROOM - SANITARY): into each
    // room of its type, as its devices are.
    let lost: Vec<cadaddy_walk3d::MepRun> = lost_runs.iter().map(|(_, _, r)| r.clone()).collect();
    let typical = if lost.is_empty() { StampedRuns::default() } else { stamp_typical_runs(s.doc()?, job, sp, &lost) };
    for ((key, ft, _), taken) in lost_runs.iter().zip(typical.taken.iter().copied().chain(std::iter::repeat(false))) {
        if !taken {
            let e = unplaced.entry(key.clone()).or_default();
            e.0 += 1;
            e.1 += ft;
        }
    }
    if !typical.runs.is_empty() {
        progress_line(&format!(
            "  MEP runs of typical-room plans stamped into the rooms of their type: {} from {} runs ({:?})",
            typical.runs.len(),
            typical.taken.iter().filter(|t| **t).count(),
            typical.report
        ));
        sp.mep.runs.extend(typical.runs);
    }
    // Why each sheet's drawn runs were left out, once every run was asked (the placer's
    // log names the registrations it made on the way).
    let placer_said: Vec<Value> = placer_log.as_ref().and_then(|l| l.lock().ok().map(|l| l.clone())).unwrap_or_default();
    let sheet_boxes = super::identity::sheets_of(Some(sp));
    let run_why: BTreeMap<(bool, String), String> = run_miss
        .iter()
        .filter(|((est, _), _)| !*est)
        .map(|(k, (sheet, level, p))| {
            let views = s.doc().ok().and_then(|d| {
                let b = sheet_boxes.iter().find(|b| sheet_key(&b.number) == sheet_key(sheet))?;
                Some(own_views_titled(sheet_views, d, &b.rect))
            });
            let sheet = if sheet.is_empty() { "?" } else { sheet.as_str() };
            (k.clone(), unplaced_why(&placer_said, sheet, level, &view_said(sheet, *p, &views.unwrap_or_default())))
        })
        .collect();
    let (lines, out) = unplaced_runs_report(&unplaced, &run_why);
    for l in lines {
        progress_line(&l);
    }
    left_out.extend(out.into_iter().take(MAX_LEFT_OUT));
    if in_views > 0 {
        progress_line(&format!("  estimated circuit routes in typical-room views (each room's own circuits instead): {in_views}"));
    }
    // A circuit some of whose route was placed keeps its tag.
    for r in &sp.mep.runs {
        if let Some(c) = super::printcond::circuit_of_run(r) {
            room_view_circuits.remove(c);
        }
    }
    sp.mep.terminals.retain_mut(|t| match sim(t.at, &t.level) {
        Some(m) => {
            t.at = m.apply(t.at);
            true
        }
        None => false,
    });
    // The plans' invert notes go with their drains (Q6148).
    sp.mep.inverts.retain_mut(|v| match sim(v.at, &v.level) {
        Some(m) => {
            v.at = m.apply(v.at);
            true
        }
        None => false,
    });
    // The units the roof plans read, before their sheets are placed: a tag the floors
    // print once that the roof reads is the roof's unit though its sheet won't line up
    // (Q6897).
    let roof_read = crate::cmd::roofunits::roof_marks(&sp.mep.equipment);
    sp.mep.equipment.retain_mut(|e| match sim(e.min, &e.level) {
        Some(m) => {
            let (a, b) = (m.apply(e.min), m.apply(e.max));
            e.min = [a[0].min(b[0]), a[1].min(b[1])];
            e.max = [a[0].max(b[0]), a[1].max(b[1])];
            true
        }
        None => false,
    });
    // The drawn runs left out (an estimated route's pieces are counted apart: drawn on no
    // print), the terminals and equipment.
    let left = |est: bool| unplaced.iter().filter(|((e, _), _)| *e == est).map(|(_, (n, _))| *n).sum::<usize>();
    let est_left = left(true);
    let dropped = (left(false), before.1.saturating_sub(sp.mep.terminals.len()), before.2.saturating_sub(sp.mep.equipment.len()));
    for (what, n) in [("mep_terminals", dropped.1), ("mep_equipment", dropped.2)] {
        if n > 0 {
            left_out.push(json!({"what": what, "count": n, "why": "no registration puts their sheet's view onto its level's architectural plan: kept out of the model"}));
        }
    }
    progress_line(&format!(
        "  MEP onto the plans: {} runs, {} terminals, {} equipment placed; not placeable (no fit to the architecture): {} drawn runs, {} estimated circuit route pieces (drawn on no print), {} terminals, {} equipment",
        sp.mep.runs.len(),
        sp.mep.terminals.len(),
        sp.mep.equipment.len(),
        dropped.0,
        est_left,
        dropped.1,
        dropped.2
    ));
    Ok((upf_runs, roof_read, dropped, est_left))
}

/// The placed runs drawn twice dropped, the water of levels that draw only their drainage
/// derived or fed, room pipes copied, derived water along drawn pipe cut, runs through hoistways
/// found (a step of [`mep_onto_plans`]).
pub(super) fn runs_tidied_and_water_derived(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    circulation: &[cadaddy_walk3d::Circulation],
    upf_runs: f64,
    no_water_levels: &mut Vec<String>,
    fed_water: &mut BTreeMap<String, (String, String)>,
) -> Result<()> {
    // A pipe or duct both an enlarged plan and the floor's plan draw (or two views of
    // one floor, or one sheet's line read twice) is one: the enlarged plan's stays.
    // Each sheet's reading is placed by its own registration, so this is where two
    // sheets' lines of one run first lie together.
    let enlarged: BTreeSet<String> = job_sheet_refs(job).iter().filter(|r| r.kind == "enlarged_plan").map(|r| sheet_key(&r.number)).collect();
    let pipes: BTreeSet<String> = sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Pipe).map(|y| y.name.clone()).collect();
    let ducts: BTreeSet<String> = sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Duct).map(|y| y.name.clone()).collect();
    let (twice, twice_cut, twice_ft) =
        super::runtidy::drop_drawn_twice(&mut sp.mep.runs, upf_runs, &|r| pipes.contains(&r.system) || ducts.contains(&r.system), &|sheet| {
            u8::from(!enlarged.contains(&sheet_key(sheet)))
        });
    if twice + twice_cut > 0 {
        progress_line(&format!(
            "  pipe and duct runs drawn twice, one kept: {twice} dropped, {twice_cut} cut where a stretch is drawn again ({twice_ft:.0} ft)"
        ));
        job.add_finding(
            StageName::BimBuild,
            "Pipe drawn twice, one kept",
            &format!(
                "{twice} pipe and duct runs lie along another sheet's run of their system (or their own sheet's, traced again) over most of their length and are dropped; {twice_cut} more are drawn again over a stretch, which is cut out, the rest kept: {twice_ft:.1} ft taken out of the takeoff in all. The enlarged plans' runs stay over the floor plans'"
            ),
            1,
            vec!["Check the pipe drawn twice on the plans where the takeoff differs from the plans' own length".into()],
            None,
            false,
        );
    }
    // A water manifold (and its valve) the floor plan and an enlarged plan both draw is
    // one, the enlarged plan's kept as its pipe is (fix-manifolds-not-from-plan-symbols).
    let manifolds_twice =
        super::manifolds::drop_drawn_twice(&mut sp.mep.equipment, upf_runs, &|sheet| u8::from(!enlarged.contains(&sheet_key(sheet))));
    if manifolds_twice > 0 {
        progress_line(&format!("  water manifolds and their valves drawn on two sheets, one kept: {manifolds_twice} dropped"));
    }
    // A valve drawn pictorially on double-line pipe (Q6982) that an enlarged plan and a detail
    // both draw is one, the enlarged plan's kept as its pipe is.
    let pictorial_twice =
        crate::cmd::pictvalves::drop_drawn_twice(&mut sp.mep.equipment, upf_runs, &|sheet| u8::from(!enlarged.contains(&sheet_key(sheet))));
    let pictorial: Vec<&cadaddy_walk3d::MepEquipment> =
        sp.mep.equipment.iter().filter(|e| e.properties.get("READ_BY").is_some_and(|v| v == crate::cmd::pictvalves::READ_BY)).collect();
    if !pictorial.is_empty() || pictorial_twice > 0 {
        let named = pictorial.iter().filter(|e| e.kind != crate::cmd::pictvalves::rules().unknown_kind).count();
        let unpiped = pictorial.iter().filter(|e| !e.properties.contains_key("SYSTEM")).count();
        progress_line(&format!(
            "  valves drawn on double-line pipe: {} built (inferred; {named} of a kind lettered beside them, {unpiped} on no pipe read), {pictorial_twice} drawn on two sheets dropped",
            pictorial.len()
        ));
    }
    // A level whose plans draw its drainage but no water: the plumbers piped it all
    // the same. Over the area where its rooms stack on the floor it is piped like
    // (rules data: the one below, else above), that floor's drawn mains are copied,
    // marked derived; the rest is inferred from its fixtures and its rooms' branches
    // once the fixtures are read. Never passed off as drawn.
    let floor_plan =
        |r: &cadaddy_walk3d::MepRun| !enlarged.contains(&sheet_key(&r.source_sheet)) && super::waterfill::provenance(r) == super::waterfill::DRAWN;
    let roof = |l: &str| super::wallgen::roof_level(&sp.levels, l);
    let missing_water = levels_without_water(&sp.mep.runs, &floor_plan, &roof);
    let layout_rooms = if missing_water.is_empty() { Vec::new() } else { job_rooms(job) };
    let fill = super::waterfill::rules();
    // What the plumbing plans' notes say feeds those floors (Q6738).
    let feed_notes = if missing_water.is_empty() {
        Vec::new()
    } else {
        let mut n = plumbing_feed_notes(s.doc()?, &job.sheet_regions, &fill.feed);
        n.extend(general_feed_notes(job, &fill.feed));
        n
    };
    no_water_levels.clone_from(&missing_water);
    for level in missing_water {
        progress_line(&format!("  {level}: drainage drawn, no domestic water drawn"));
        let key = storey_key(&level);
        let learned = job.rules.iter().find(|r| r.key == format!("{WATER_FEED_RULE}{key}")).map(|r| r.value.clone());
        let derived = match planless_water(sp, &layout_rooms, &level, &feed_notes, learned.as_deref(), &floor_plan, &fill) {
            PlanlessWater::Fed { from, basis } => {
                progress_line(&format!("  {level}: fed from {from}'s water service by the notes: no mains copied ({basis})"));
                fed_water.insert(key.clone(), (from.clone(), basis.clone()));
                job.add_finding(
                    StageName::BimBuild,
                    &format!("{level}'s water is fed from {from}"),
                    &format!(
                        "The plumbing plans draw {level}'s sanitary and vent piping but no domestic water piping, and say {from}'s service feeds it: no water mains are copied onto {level}, and its fixtures' water lines are {from}'s (none inferred on {level}). Basis: {basis}"
                    ),
                    1,
                    vec!["Check the fixtures' connections to the feeding floor's manifolds or riser".into()],
                    None,
                    false,
                );
                continue;
            }
            PlanlessWater::Asked { from } => {
                progress_line(&format!("  {level}: no plan or note says how its water is fed: asked, no mains copied"));
                water_feed_question(job, &level, from.as_deref(), &fill.feed.ask_basis);
                job.add_finding(
                    StageName::BimBuild,
                    &format!("No water plan for {level}: asked how it is fed"),
                    &format!(
                        "The plumbing plans draw {level}'s sanitary and vent piping but no domestic water piping, and no plan or note says whether it repeats {} water mains or is fed from another floor's service. No mains are copied onto it until that is answered. Basis: {}",
                        from.as_deref().map_or_else(|| "another floor's".to_string(), |f| format!("{f}'s")),
                        fill.feed.ask_basis
                    ),
                    2,
                    vec!["Answer the question: a typical floor of the one below, or fed from its service".into()],
                    None,
                    false,
                );
                continue;
            }
            PlanlessWater::Copied { derived, basis } => (derived, basis),
        };
        let (derived, typical_basis) = derived;
        let what = match derived {
            Some(d) => {
                let mut ft: BTreeMap<&str, f64> = BTreeMap::new();
                for r in &d.runs {
                    *ft.entry(r.system.as_str()).or_default() +=
                        r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf_runs;
                }
                let ft: Vec<String> = ft.iter().map(|(k, v)| format!("{k} {v:.0} ft")).collect();
                let line = format!(
                    "{} of its {} rooms stand on a room of their type on {}: its drawn water mains are copied over that area only, marked derived ({} runs: {})",
                    d.stacked,
                    d.rooms,
                    d.from,
                    d.runs.len(),
                    if ft.is_empty() { "none there".to_string() } else { ft.join(", ") }
                );
                progress_line(&format!("  {level}: {line}; rooms that don't stack: {:?}", d.unstacked));
                sp.mep.runs.extend(d.runs);
                format!(
                    "{line}. Where the rooms don't stack ({}), the water is inferred from the level's own fixtures and its rooms' branches (see the inferred-water item). Basis: {}",
                    if d.unstacked.is_empty() { "none".to_string() } else { d.unstacked.join(", ") },
                    typical_basis
                )
            }
            None => {
                progress_line(&format!("  {level}: no floor with drawn water and like rooms to derive it from"));
                "no floor with drawn water has rooms that lay over its own: its water is inferred from its fixtures and its rooms' branches (see the inferred-water item)".to_string()
            }
        };
        job.add_finding(
            StageName::BimBuild,
            &format!("No water plan for {level}: derived where its rooms stack"),
            &format!(
                "The plumbing plans draw {level}'s sanitary and vent piping but no domestic water piping. {what}. None of it is reported as drawn; the engineer may confirm it (optional)"
            ),
            1,
            vec!["Check the derived mains against the riser diagram and enlarged details".into()],
            None,
            false,
        );
    }
    // The guest rooms the plumbing plans don't draw take the pipes of a room of their
    // type that they do, as its fixtures do.
    // (Drawn pipes only: a floor's derived mains are no room's to copy.)
    let (room_pipes, room_pipe_report) =
        copy_room_pipes(s.doc()?, job, &sp.mep.runs, &|r| pipes.contains(&r.system) && super::waterfill::provenance(r) == super::waterfill::DRAWN);
    if !room_pipes.is_empty() {
        let ft = room_pipes.iter().map(|r| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>()).sum::<f64>();
        progress_line(&format!("  pipes laid into the rooms of their type: {} ({:.0} ft; {room_pipe_report:?})", room_pipes.len(), ft / upf_runs));
        sp.mep.runs.extend(room_pipes);
    }
    // A derived main where a room's own drawn pipe now runs along it is that pipe.
    let cut = super::waterfill::clip_derived(&mut sp.mep.runs, upf_runs, &fill);
    if cut > 0.0 {
        progress_line(&format!("  derived water along drawn pipe of its system, taken out: {cut:.0} ft"));
    }
    // An elevator hoistway is closed floor to roof: a duct, pipe or conduit through
    // one is a clash.
    let through = runs_through_hoistways(&sp.mep.runs, circulation, upf_runs);
    if !through.is_empty() {
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for r in through.iter().filter_map(|i| sp.mep.runs.get(*i)) {
            *by.entry(format!("{} on {}", r.system, r.level)).or_default() += 1;
        }
        progress_line(&format!("  MEP runs through an elevator hoistway: {} {by:?}", through.len()));
        job.add_finding(
            StageName::BimBuild,
            "MEP through an elevator hoistway",
            &format!("{} duct, pipe or conduit runs pass through an elevator shaft, which nothing may run through: {by:?}", through.len()),
            3,
            vec!["Route them round the shaft".into()],
            None,
            false,
        );
    }
    Ok(())
}

/// The spec's circulation, its ceilings (reflected ceiling plans, typical rooms' heights, each
/// room's ceiling height settled) and the typical rooms' mechanical (a step of [`mep_onto_plans`]).
pub(super) fn ceilings_and_typical_mech(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    circulation: &[cadaddy_walk3d::Circulation],
    upf_runs: f64,
) -> Result<()> {
    // The reflected ceiling plans set each area's ceiling (a lobby higher, back of
    // house lower): read now the floor's spaces are known, then each run with no
    // height of its own sits over the highest ceiling it passes under, and each
    // diffuser is in its area's ceiling.
    sp.circulation = circulation.to_vec();
    let rcp_sheets: Vec<&SheetRegion> = job.sheet_regions.iter().filter(|r| r.kind == "rcp").collect();
    let traced: Vec<(String, Vec<[f64; 2]>, String)> = job_rooms(job)
        .into_iter()
        .filter_map(|(name, l, outline, n)| {
            let level = sp.level(&l)?.name.clone();
            Some((level, outline.iter().map(|v| [v.x, v.y]).collect(), if n.trim().is_empty() { name } else { n }))
        })
        .collect();
    let (mut areas, read) = rcp_ceiling_areas(s.doc()?, sp, &rcp_sheets, &traced);
    for line in &read {
        progress_line(&format!("  RCP {line}"));
    }
    // And the typical rooms' own ceiling plans, into every room of their type.
    let (typical, tags) = typical_rcp_areas(s.doc()?, sp, job);
    if tags > 0 {
        progress_line(&format!("  RCP typical rooms: {tags} height tags read, {} areas set", typical.len()));
    }
    // A typical room's elevations and sections (measured), by room type.
    let measured = typical_elevation_heights(s.doc()?, job);
    if !measured.is_empty() {
        let said: Vec<String> =
            measured.iter().map(|(w, ft, _)| format!("{} {}", w.iter().cloned().collect::<Vec<_>>().join(" "), ft_in_label(*ft))).collect();
        progress_line(&format!("  ceilings measured on the typical rooms' elevations and sections: {said:?}"));
    }
    // Each room's height by the rule (A-CEILING-HEIGHT, Q6512): its own RCP tag, the
    // unit RCP of its type, its ceiling type's legend, a section or elevation, only
    // then derived (inferred, asked).
    let rule = super::ceilheight::Rule::load();
    let (cands, other_level) = room_ceiling_candidates(sp, &areas, &typical, &measured, job);
    let room_levels = spec_room_levels(sp, job);
    let settled = super::ceilheight::settle(sp, &cands, &rule, &room_levels);
    progress_line(&format!(
        "  room ceiling heights by rule {} ({} rooms): {:?}; {} left at the level's ceiling (no level); {} where a lower source disagrees; {} rooms of an RCP area's name on another level not given its height",
        super::ceilheight::RULE,
        sp.rooms.len(),
        settled.by_source,
        settled.unset,
        settled.disagree.len(),
        other_level
    ));
    job.audit("ceiling_heights", "pipeline", None, Some(StageName::BimBuild), Some(settled.to_json()));
    // Each rejected room asked (Q6898), at its place on the plan.
    let placed: Vec<(String, Option<String>, [f64; 2], String)> = job_rooms(job)
        .into_iter()
        .map(|(name, l, outline, n)| {
            let k = outline.len().max(1) as f64;
            let at = [outline.iter().map(|p| p.x).sum::<f64>() / k, outline.iter().map(|p| p.y).sum::<f64>() / k];
            (name, sp.level(&l).map(|x| x.name.clone()), at, n)
        })
        .collect();
    let at_of = |level: &str, room: &str| -> Option<[f64; 2]> {
        placed
            .iter()
            .find(|(name, l, _, n)| {
                (n.trim().eq_ignore_ascii_case(room) || (n.trim().is_empty() && name.trim().eq_ignore_ascii_case(room)))
                    && l.as_deref().is_none_or(|x| x.eq_ignore_ascii_case(level))
            })
            .map(|(_, _, at, _)| *at)
    };
    let asked = super::ceilheight::raise_rfis(sp, &settled, &rule, &at_of);
    if asked > 0 {
        progress_line(&format!("  room ceiling heights not derived (over a one-storey building's most): {asked} rooms asked"));
    }
    if !settled.rejected.is_empty() {
        let first = settled.rejected.iter().take(12).map(|(_, r, _, _)| r.clone()).collect::<Vec<_>>().join(", ");
        let (most, kept) =
            settled.rejected.iter().fold((0.0f64, f64::NAN), |(m, k), (_, _, ft, left)| (m.max(*ft), if k.is_nan() { *left } else { k }));
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "Ceiling heights not derived for {} rooms: the storey runs up to {} over them, more than a one-storey building's ceiling",
                settled.rejected.len(),
                ft_in_label(most)
            ),
            &format!(
                "No reflected ceiling plan, unit RCP, legend or section gives these rooms a ceiling height ({first}{}), and the underside of what is over them ({} at most) is the roof, parapet or canopy of a one-storey building, not a ceiling: over {} no ceiling is derived where no RCP prints it. They are left at the level's ceiling ({}), marked inferred: {}. The architect should give the heights (optional; alternative: the RCP's heights, or the structure left exposed if the rooms have no ceiling)",
                if settled.rejected.len() > 12 { ", …" } else { "" },
                ft_in_label(most),
                ft_in_label(rule.one_storey_most_ft),
                if kept.is_finite() { ft_in_label(kept) } else { "none".to_string() },
                rule.basis
            ),
            2,
            vec!["Give the rooms' ceiling heights (rcp.read or bspec.set rooms ceiling_ft)".into(), "Confirm the level's ceiling height".into()],
            None,
            false,
        );
    }
    if !settled.derived.is_empty() {
        let mut by: BTreeMap<String, (usize, f64)> = BTreeMap::new();
        for (level, _, ft, _) in &settled.derived {
            let e = by.entry(level.clone()).or_insert((0, *ft));
            e.0 += 1;
        }
        let list: Vec<String> = by.iter().map(|(l, (n, ft))| format!("{l}: {n} rooms at {}", ft_in_label(*ft))).collect();
        let first = settled.derived.iter().take(12).map(|(_, r, _, _)| r.clone()).collect::<Vec<_>>().join(", ");
        job.add_finding(
            StageName::BimBuild,
            &format!("Ceiling heights derived for {} rooms: no RCP, unit RCP, legend or section gives one", settled.derived.len()),
            &format!(
                "The reflected ceiling plans, the typical rooms' ceiling plans, the ceiling legend and the sections and elevations give no ceiling height for these rooms ({first}{}). Each is built at the underside of the assembly over it ({}) and marked inferred: {}. Every ceiling device, sprinkler head, diffuser, duct and pipe in the ceiling hangs off it, so the architect should confirm it (optional; alternative: the height the architect gives)",
                if settled.derived.len() > 12 { ", …" } else { "" },
                list.join("; "),
                rule.basis
            ),
            2,
            vec!["Confirm the ceiling heights with the architect".into(), "Give the heights (rcp.read or bspec.set rooms ceiling_ft)".into()],
            None,
            false,
        );
    }
    areas.extend(typical);
    if !areas.is_empty() {
        let seated = super::mep::seat_in_plenum_under(sp, &areas);
        let levels: BTreeSet<&str> = areas.iter().map(|a| a.level.as_str()).collect();
        progress_line(&format!(
            "  ceilings set per area from the RCPs: {} areas on {levels:?}; {seated} MEP runs and terminals reseated under them",
            areas.len()
        ));
    }
    // The typical rooms' mechanical views: each room's PTAC and exhaust fan (with its
    // duct), in their rooms' ceilings now those are known. A PTAC's face grille read as
    // a return grille isn't one.
    let mech = stamp_typical_mech(s.doc()?, sp, job);
    if !mech.equipment.is_empty() {
        let ptacs: Vec<([f64; 2], [f64; 2], String)> =
            sp.mep.equipment.iter().chain(mech.equipment.iter()).filter(|e| e.kind == "ptac").map(|e| (e.min, e.max, e.level.clone())).collect();
        let reach = PTAC_GRILLE_FT * upf_runs;
        let before = sp.mep.terminals.len();
        sp.mep.terminals.retain(|t| {
            !(t.terminal_kind == "return_grille"
                && ptacs.iter().any(|(lo, hi, lv)| {
                    *lv == t.level && t.at[0] >= lo[0] - reach && t.at[0] <= hi[0] + reach && t.at[1] >= lo[1] - reach && t.at[1] <= hi[1] + reach
                }))
        });
        let mut by: BTreeMap<(String, String), usize> = BTreeMap::new();
        for e in &mech.equipment {
            *by.entry((e.level.clone(), e.kind.clone())).or_default() += 1;
        }
        progress_line(&format!(
            "  typical rooms' mechanical: {} equipment, {} exhaust ducts stamped {by:?}; {} PTAC faces read as return grilles left out ({:?})",
            mech.equipment.len(),
            mech.runs.len(),
            before - sp.mep.terminals.len(),
            mech.report
        ));
        sp.mep.equipment.extend(mech.equipment);
        let (gone, relabelled) = drop_fan_duct_repeats(&mut sp.mep.runs, &sp.mep.systems, &mech.runs, upf_runs);
        if gone > 0 {
            progress_line(&format!(
                "  ducts already laid along an exhaust fan's drawn duct (the same duct, now on the exhaust system): {gone} left out; on the plans as {relabelled:?}"
            ));
        }
        sp.mep.runs.extend(mech.runs);
    }
    Ok(())
}

/// The equipment the mechanical and plumbing schedules list and the plans tag, read and put onto
/// the plans, with the air device schedule (a step of [`mep_onto_plans`]).
pub(super) fn scheduled_equipment_read(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    sim: &dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
) -> Result<(Vec<(String, cadaddy_doc::Drawing)>, super::schedequip::Read)> {
    // The equipment the mechanical schedules list and a plan of a level tags (a roof's
    // heat pumps and outdoor air unit, on their curbs and stands), not built yet (the
    // typical rooms' units are by now): built where its plan tags it, put onto its
    // level's plan by its sheet's registration as the rest of the sheet was (Q6313).
    // Each tag's best place that lines up with its level's plan (a place whose sheet
    // doesn't is passed over for the next, else the tag is said not placeable).
    // The mechanical sheets that aren't plans (schedules, details), when the set has
    // mechanical plans to place anything on.
    let mut m_pages =
        if job_sheet_refs(job).iter().any(|r| r.discipline.eq_ignore_ascii_case("M") && r.builds()) { non_plan_pages(job, "M") } else { Vec::new() };
    // The plumbing schedules too (a plumbing fixture schedule's water heaters and
    // expansion tank), placed by the plumbing plans' tags (Q6316); read with the
    // mechanical ones, then set aside (what follows reads the mechanical sheets).
    let m_count = m_pages.len();
    if job_sheet_refs(job).iter().any(|r| r.discipline.eq_ignore_ascii_case("P") && r.builds()) {
        m_pages.extend(non_plan_pages(job, "P"));
    }
    let found = scheduled_equipment(s, job, sp, &m_pages);
    m_pages.truncate(m_count);
    let mut found = found?;
    // The air device schedule (Q6318): each diffuser, register and grille type by
    // its mark, for the terminals the plans tag with it.
    if !found.air_devices.is_empty() {
        progress_line(&format!(
            "  air device schedule: {} types ({})",
            found.air_devices.len(),
            found.air_devices.iter().take(20).map(|t| t.tag.as_str()).collect::<Vec<_>>().join(", ")
        ));
        sp.mep.air_device_schedule = std::mem::take(&mut found.air_devices);
    }
    // The air devices the plans tag with the schedule's own marks (Q6698): a mark is
    // an air device's by the schedule that lists it, whatever its letters (`S1`,
    // `R1`), so each symbol a mechanical plan tags with one is that device, put onto
    // its level's plan as the rest of its sheet was. One the plans' reading has
    // already (the same place) is kept, given its mark if it had none.
    if !sp.mep.air_device_schedule.is_empty() {
        let marks: Vec<String> = sp.mep.air_device_schedule.iter().map(|t| t.tag.clone()).collect();
        let bottom = sp.mep.band_bottom_ft("terminal").unwrap_or(8.5);
        let read = super::printmep::marked_air_devices(s.doc()?, &job_sheet_refs(job), job_units_per_foot(s), &marks, bottom);
        let upf_t = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        let (mut added, mut had, mut tagged, mut unplaced) = (0usize, 0usize, 0usize, 0usize);
        let mut by_mark: BTreeMap<String, usize> = BTreeMap::new();
        for mut t in read {
            let Some(m) = sim(t.at, &t.level) else {
                unplaced += 1;
                continue;
            };
            t.at = m.apply(t.at);
            let key = cadaddy_mepfix::duct_reader::mark_key(&t.tag);
            let reach = AIR_DEVICE_SAME_FT * upf_t;
            let same =
                sp.mep.terminals.iter_mut().find(|o| {
                    o.level == t.level && (o.at[0] - t.at[0]).hypot(o.at[1] - t.at[1]) <= reach && !o.terminal_kind.starts_with("sprinkler")
                });
            if let Some(o) = same {
                had += 1;
                if o.tag.trim().is_empty() {
                    o.tag.clone_from(&t.tag);
                    o.cfm = o.cfm.or(t.cfm);
                    tagged += 1;
                }
                continue;
            }
            if let Some((kind, sys)) = sp
                .mep
                .air_device_schedule
                .iter()
                .find(|r| cadaddy_mepfix::duct_reader::mark_key(&r.tag) == key)
                .and_then(super::printmep::air_device_duty)
            {
                t.terminal_kind = kind.to_string();
                t.system = sys.to_string();
            }
            *by_mark.entry(t.tag.trim().to_ascii_uppercase()).or_default() += 1;
            sp.mep.terminals.push(t);
            added += 1;
        }
        if added + had + unplaced > 0 {
            progress_line(&format!(
                "  air devices the plans tag with the air device schedule's marks: {added} added {by_mark:?}, {had} read already ({tagged} given their mark), {unplaced} on sheets not placeable"
            ));
        }
    }
    let read_n = found.candidates.len();
    found.choose(|e| match sim(e.min, &e.level) {
        Some(m) => {
            let (a, b) = (m.apply(e.min), m.apply(e.max));
            e.min = [a[0].min(b[0]), a[1].min(b[1])];
            e.max = [a[0].max(b[0]), a[1].max(b[1])];
            true
        }
        None => false,
    });
    if read_n > 0 || !found.unplaced.is_empty() {
        progress_line(&format!("  scheduled equipment the plans tag: {}", found.report()));
        if !found.unplaced.is_empty() {
            let tags: Vec<&str> = found.unplaced.iter().take(20).map(|(t, _)| t.as_str()).collect();
            job.add_finding(
                StageName::BimBuild,
                &format!("{} scheduled piece(s) of equipment no plan places", found.unplaced.len()),
                &format!(
                    "the mechanical or plumbing schedules list them but no plan of a level tags them, so they are not in the model: {}",
                    tags.join(", ")
                ),
                2,
                vec!["Check the plans (a roof plan, an enlarged plan) for these tags".into()],
                None,
                false,
            );
        }
        if !found.not_placeable.is_empty() {
            let tags: Vec<&str> = found.not_placeable.iter().take(20).map(String::as_str).collect();
            job.add_finding(
                StageName::BimBuild,
                &format!("{} scheduled piece(s) of equipment a plan tags but could not be placed", found.not_placeable.len()),
                &format!(
                    "the mechanical or plumbing schedules list them and a plan tags them, but no sheet they are tagged on lines up with its level's plan, so they are not in the model (tag, the sheets): {}",
                    tags.join("; ")
                ),
                2,
                vec!["Check that these sheets are assigned to their level and line up with its plan".into()],
                None,
                false,
            );
        }
    }
    Ok((m_pages, found))
}

/// The scheduled equipment the plans tag, in the spec: joined to the runs ending at them, a tag read
/// twice made one, rooftop units on the roof, boxes sized by their units and submittals, the
/// tags no schedule lists, the typical exhaust risers (a step of [`mep_onto_plans`]).
pub(super) fn scheduled_equipment_joined(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    found: &mut super::schedequip::Read,
    m_pages: &[(String, cadaddy_doc::Drawing)],
    roof_read: &BTreeSet<String>,
) -> Result<()> {
    let from = sp.mep.equipment.len();
    sp.mep.equipment.extend(std::mem::take(&mut found.equipment));
    let joined = super::schedequip::join_runs(sp, from);
    if joined > 0 {
        progress_line(&format!("  scheduled units joined to the drawn runs ending at them: {joined}"));
    }
    // One unit read twice by its tag with and without its number (`AHU` beside
    // `AHU-1`): one, the fuller tag kept (Q6579).
    let merged = super::schedequip::merge_tag_variants(&mut sp.mep.equipment, sp.units_per_foot);
    if !merged.is_empty() {
        progress_line(&format!(
            "  equipment read twice by its tag with and without its number, now one: {} ({})",
            merged.len(),
            merged.iter().take(10).cloned().collect::<Vec<_>>().join(", ")
        ));
    }
    // A rooftop unit a floor plan tags (at its duct drop, by its sensor) is on the roof,
    // never on the floor below: the roof's unit kept, else moved over the tag, its drops
    // built from the floor's drawn ducts (Q6897).
    let roof_units = crate::cmd::roofunits::to_roof(sp, &found.rows, roof_read);
    if !roof_units.is_empty() {
        progress_line(&format!("  rooftop units the floor plans tag: {}", roof_units.to_json()));
        if !roof_units.moved.is_empty() {
            job.add_finding(
                StageName::BimBuild,
                &format!("{} rooftop unit(s) only a floor plan tags, set on the roof over the tag", roof_units.moved.len()),
                &format!(
                    "a rooftop unit stands on the roof over the drops its floor plan tags (M-ROOF-UNIT); no roof plan places these, so each is on the roof over its floor tag (inferred): {}",
                    roof_units.moved.iter().take(20).cloned().collect::<Vec<_>>().join("; ")
                ),
                1,
                vec!["Check each unit's place on the roof plan".into()],
                None,
                false,
            );
        }
    }
    // The equipment built some other way (a typical room's stamped fan) that a
    // schedule row lists or whose kind's row serves its room: that row's type and
    // data on it (Q6316).
    {
        let names: BTreeMap<(String, String), String> = sp
            .rooms
            .iter()
            .filter_map(|r| {
                let n = r.number.clone().filter(|n| !n.trim().is_empty())?;
                Some(((r.level.clone().unwrap_or_default().to_ascii_lowercase(), n.trim().to_ascii_uppercase()), r.name.clone()))
            })
            .collect();
        // The room on its level, else a room of that number given no level.
        let room_name = |level: &str, room: &str| {
            let n = room.trim().to_ascii_uppercase();
            names
                .get(&(level.to_ascii_lowercase(), n.clone()))
                .or_else(|| names.get(&(String::new(), n)))
                .cloned()
                .unwrap_or_else(|| room.to_string())
        };
        let typed = super::schedequip::type_built(&found.rows, &mut sp.mep.equipment, &room_name);
        // A box far bigger than its schedule's (or its kind's usual) size is something
        // else's its tag was read by: that size at its centre (Q6579).
        let fitted = super::schedequip::fit_oversized(&found.rows, &mut sp.mep.equipment, sp.units_per_foot);
        if fitted > 0 {
            progress_line(&format!("  equipment boxes far bigger than the unit, set to its size: {fitted}"));
        }
        // Each unit's own system from its row or its kind, never a run passing it
        // (Q6876: a water heater is hot water, not the return duct ending by it).
        let owned = super::schedequip::own_systems(sp);
        if owned.changed > 0 {
            progress_line(&format!(
                "  equipment given its own system (its schedule row or kind), others' runs taken off: {} ({}); systems added {:?}",
                owned.changed,
                owned.list.iter().take(10).cloned().collect::<Vec<_>>().join("; "),
                owned.added
            ));
        }
        // Each unit's box from its approved submittal (a substitution's too), its
        // roof curb's height from the same; the schedule's size beside it (Q6655).
        let before = super::equipsize::basis_counts(&sp.mep.equipment);
        if let Some((sized, reading)) = super::equipsize::size_spec(sp, &job.submittals) {
            let after = super::equipsize::basis_counts(&sp.mep.equipment);
            progress_line(&format!(
                "  equipment sized by their approved submittals: {} resized, {} confirmed, {} curbs ({} files read, {} sent back); boxes by basis before {:?}, after {:?}",
                sized.resized.len(),
                sized.confirmed,
                sized.curbs,
                reading.read.len(),
                reading.sent_back.len(),
                before,
                after
            ));
            let diffs: Vec<String> = sized
                .resized
                .iter()
                .take(20)
                .map(|r| {
                    if r.row.is_empty() {
                        format!("{}: {} → {} ({})", r.tag, r.was, r.now, r.source)
                    } else {
                        format!("{}: {} → {} ({}, row \"{}\")", r.tag, r.was, r.now, r.source, r.row)
                    }
                })
                .collect();
            if !diffs.is_empty() {
                job.add_finding(
                    StageName::BimBuild,
                    &format!("{} piece(s) of equipment built at their approved submittal's size, not the schedule's or the usual size", sized.resized.len()),
                    &format!(
                        "the field sets the unit the approved submittal shows (M-EQUIP-SUBMITTAL-SIZE); the size it had is kept beside it (the unit, was → built, the page): {}",
                        diffs.join("; ")
                    ),
                    1,
                    vec!["Check clearances and coordination at the units that grew".into()],
                    None,
                    false,
                );
            }
        }
        if typed.by_tag + typed.by_room > 0 || !typed.untold.is_empty() {
            progress_line(&format!(
                "  built equipment given its schedule row: {} by its tag, {} by the row serving its room; {} with no one row ({:?})",
                typed.by_tag,
                typed.by_room,
                typed.untold.len(),
                typed.untold.iter().take(5).collect::<Vec<_>>()
            ));
        }
        if !typed.untold.is_empty() {
            let list: Vec<String> = typed.untold.iter().take(20).map(|(t, can)| format!("{t}: {can}")).collect();
            job.add_finding(
                StageName::BimBuild,
                &format!("{} piece(s) of equipment with no schedule type", typed.untold.len()),
                &format!(
                    "drawn with their kind's mark and no number, and more than one schedule row of that kind could be theirs, so their type, model and electrical data are not set (the equipment, the rows): {}",
                    list.join("; ")
                ),
                2,
                vec!["Check which schedule row each serves".into()],
                None,
                false,
            );
        }
    }
    if !found.unscheduled.is_empty() {
        let tags: Vec<String> = found.unscheduled.iter().take(20).map(|(t, sh)| format!("{t} ({sh})")).collect();
        progress_line(&format!("  equipment tags the plans print that no schedule lists: {}", tags.join(", ")));
        job.add_finding(
            StageName::BimBuild,
            &format!("{} equipment tag(s) the plans print that no schedule lists", found.unscheduled.len()),
            &format!(
                "a plan tags them like the scheduled equipment, but no mechanical or plumbing schedule row lists them, so what they are (type, size, electrical data) is not known (tag, the sheets): {}",
                tags.join("; ")
            ),
            2,
            vec!["Check the schedules for these tags".into()],
            None,
            false,
        );
    }
    // The typical exhaust risers: each typical room's fan duct up its chase to the roof
    // terminal the roof plan places over it, as the riser details draw (Q6496).
    {
        let hoods: BTreeSet<String> =
            sp.mep.equipment.iter().filter(|e| e.kind == "relief_hood").map(|e| e.tag.trim().to_ascii_uppercase()).collect();
        let hoods: Vec<String> = hoods.into_iter().collect();
        let details = super::exhaustrisers::riser_details(m_pages, &hoods);
        if !details.is_empty() {
            let d = s.doc()?;
            // Each mechanical plan's whole sheet (its notes stand beside its views).
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let plans: Vec<cadaddy_doc::Drawing> = job_sheet_refs(job)
                .into_iter()
                .filter(|r| r.discipline.eq_ignore_ascii_case("M") && r.builds() && seen.insert(r.number.clone()))
                .take(MAX_STAMP_SHEETS)
                .map(|r| super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r }))
                .collect();
            let note = super::exhaustrisers::continuous_required(plans.iter().chain(m_pages.iter().map(|(_, p)| p)));
            let stacked = super::exhaustrisers::stack_fan_ducts(sp, &details, note.as_deref());
            progress_line(&format!("  typical exhaust risers: {stacked}"));
        }
    }
    Ok(())
}
