//! MEP runs: MEP read, gear and equipment, feeders, routes, site work and underground.

use super::*;

/// The line-type codes the set's plumbing legends give (Q6872: `—— D —— CONDENSATE LINE (D)`,
/// [`crate::cmd::linelegend`]): read off its plumbing sheets, the plans in the job's drawing and the
/// others read again from their files. None for a set with no plumbing plan.
pub(crate) fn plumbing_line_legend(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> crate::cmd::linelegend::LineLegend {
    if !job_sheet_refs(job).iter().any(|r| r.trade() == Some(cadaddy_walk3d::MepKind::Pipe)) {
        return crate::cmd::linelegend::LineLegend::default();
    }
    let legend = crate::cmd::linelegend::read_pages(&discipline_pages(d, job, "P"));
    if !legend.is_empty() {
        progress_line(&format!("  the plumbing legend's line types: {}", legend.said()));
    }
    legend
}

/// Run the MEP read stage: ducts on each mechanical plan and pipes on each plumbing plan of
/// the set (never on the other sheets), each on its sheet's level; a per-trade summary and a
/// question for each plan that read nothing.
pub(super) fn run_mep_read_stage(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    ensure_sheets_loaded(s, job)?;
    let refs = job_sheet_refs(job);
    let upf = job_units_per_foot(s);
    // The line types the set's plumbing legend letters (Q6872: `—— D —— CONDENSATE LINE (D)`).
    let legend = plumbing_line_legend(s.doc()?, job);
    let read = super::printmep::read_sheets_with(s.doc()?, &refs, upf, None, &legend, None);
    // The plans' drainage read too small to be drainage, built as what it is (Q6872): the log
    // says so, each run keeping what was read beside it.
    for w in read.warnings.iter().filter(|w| read.mep.runs.iter().any(|r| r.corrections.iter().any(|c| c.key == "system" && w.contains(&c.design)))) {
        progress_line(&format!("  {w}"));
    }
    // The electrical plans: drawn conduit, homeruns, panels, and an estimated route for each
    // circuit the devices print (Q6007).
    let cond = super::printcond::read_sheets(s.doc()?, &refs, upf, &job.devices);
    let mut read_sheets: Vec<String> = read.sheets.iter().map(|r| r.sheet.clone()).collect();
    read_sheets.extend(cond.sheets.iter().map(|r| r.sheet.clone()));
    // Fire protection (Q6497): the FP plans of the set and the sprinkler shop drawings among the
    // submittals (a deferred submittal's), each shop-drawing page put onto its floor's plan.
    let fp = {
        let stored = super::bspec::current(s, "mep_read").ok().filter(|(_, stored)| *stored).map(|(sp, _)| sp);
        let ceiling = super::printfp::ceiling_lookup(stored.as_ref());
        super::printfp::read(s.doc()?, &refs, upf, &fp_submittals(job), &job.pdfs_path, &ceiling)
    };
    read_sheets.extend(fp.source_names());
    let mut mep = read.mep.clone();
    for sy in cond.mep.systems.iter().chain(&fp.mep.systems) {
        if !mep.systems.iter().any(|m| m.name == sy.name) {
            mep.systems.push(sy.clone());
        }
    }
    mep.runs.extend(cond.mep.runs.iter().cloned());
    mep.runs.extend(fp.mep.runs.iter().cloned());
    mep.terminals.extend(fp.mep.terminals.iter().cloned());
    // The supervised valves the FP documents call out (Q6811): their switches go on in the build.
    mep.equipment.extend(fp.mep.equipment.iter().cloned());
    // A spec already stored (a re-run) takes the reading now; the BIM build puts it into the
    // spec it drafts in any case.
    if let Ok((mut sp, true)) = super::bspec::current(s, "mep_read") {
        super::printmep::merge_mep(&mut sp, mep.clone(), &read_sheets);
        super::printcond::seat_heights(&mut sp);
        super::mep::seat_in_plenum(&mut sp);
        super::printcond::store_circuits(&mut sp, &cond.circuits);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    job.mep = Some(mep);
    job.circuits = cond.circuits.clone();
    if !cond.unrouted.is_empty() {
        job.add_finding(
            StageName::MepRead,
            &format!("{} circuit(s) have no panel on their level's electrical plans", cond.unrouted.len()),
            "their home runs to the panel are not counted: the panel's tag (PANEL LA, or its name by its box) was not found on the level's plans",
            2,
            vec!["Check the panel tags on the electrical plans".into()],
            None,
            false,
        );
    }
    if cond.no_circuit > 0 {
        job.add_finding(
            StageName::MepRead,
            &format!("{} device(s) on the electrical plans have no circuit printed beside them", cond.no_circuit),
            "no conduit or wire is estimated for a device whose circuit is not known",
            1,
            vec!["Check the circuit numbers beside the devices".into()],
            None,
            false,
        );
    }

    // The air device tags that name no drawn device or duct end (Q6871): never dropped silently.
    let unbuilt: Vec<String> =
        read.sheets.iter().filter(|r| !r.unbuilt_air_tags.is_empty()).map(|r| format!("{}: {}", r.sheet, r.unbuilt_air_tags.join(", "))).collect();
    if !unbuilt.is_empty() {
        let n: usize = read.sheets.iter().map(|r| r.unbuilt_air_tags.len()).sum();
        progress_line(&format!("  air device tags naming no drawn device or duct end, none built for them: {n} ({})", unbuilt.join("; ")));
        job.add_finding(
            StageName::MepRead,
            &format!("{n} air device tag(s) on the mechanical plans name no drawn device"),
            &format!(
                "no outline (solid or dashed) by the tag or at its leader's end and no open duct end by it, so no device is built for it: {}",
                unbuilt.join("; ")
            ),
            1,
            vec!["Check the air devices these tags name on the mechanical plans".into()],
            None,
            false,
        );
    }
    // What the plumbing plans' pipe reading left out as their marks (Q6890).
    let marks = read.marks();
    if marks.total_ft() > 0.0 {
        progress_line(&format!(
            "  plumbing plans' marks left out of their pipe: {:.0} ft (curves and revision clouds {:.0}, {} rings round tags {:.0}, leaders {:.0}, tagged outlines {:.0}, hatching {:.0})",
            marks.total_ft(),
            marks.curves_ft,
            marks.rings,
            marks.rings_ft,
            marks.leaders_ft,
            marks.outlines_ft,
            marks.hatch_ft
        ));
    }
    let duct_ft = read.length_ft("duct");
    let pipe_ft = read.length_ft("pipe");
    let (duct_runs, pipe_runs) = (read.runs("duct"), read.runs("pipe"));
    let terminals = read.mep.terminals.len();
    let equipment = read.mep.equipment.len();
    let m_sheets = read.sheets.iter().filter(|r| r.trade == "duct").count();
    let p_sheets = read.sheets.iter().filter(|r| r.trade == "pipe").count();
    let mut trade_summary = format!(
        "Found {duct_runs} duct run(s), {:.0} ft on {m_sheets} mechanical plan(s); {pipe_runs} pipe run(s), {:.0} ft on {p_sheets} plumbing plan(s); {terminals} terminal(s), {equipment} equipment",
        duct_ft, pipe_ft
    );
    if !cond.sheets.is_empty() {
        trade_summary.push_str(&format!(
            "; {} circuit(s) on {} electrical plan(s): {:.0} ft of conduit ({:.0} ft drawn, {:.0} ft {})",
            cond.circuits.len(),
            cond.sheets.len(),
            cond.drawn_ft() + cond.estimated_ft(),
            cond.drawn_ft(),
            cond.estimated_ft(),
            super::printcond::ESTIMATED
        ));
    }

    if fp.heads() + fp.mep.runs.len() > 0 {
        trade_summary.push_str(&format!(
            "; {} sprinkler head(s) and {:.0} ft of sprinkler pipe from {} fire protection source(s) ({} FP plan(s), {} shop-drawing page(s))",
            fp.heads(),
            fp.pipe_ft(),
            fp.sources.len(),
            fp.fp_sheets,
            fp.sources.iter().filter(|x| x.kind == "shop_drawing").count()
        ));
    }
    if fp.valves > 0 {
        trade_summary.push_str(&format!("; {} supervised sprinkler valve(s) and flow point(s) called out", fp.valves));
    }
    // A sprinklered building with no FP source (Q6739): the input it needs, and the sprinkler shop
    // drawings in the project's folder the job wasn't given, offered.
    let (said, offered) = if fp.missing() {
        (sprinklers_said(job), super::printfp::offered_shop_drawings(&job.pdfs_path, &fp.files))
    } else {
        (SprinklersSaid::Unknown, Vec::new())
    };
    fire_protection_findings(job, &fp, &said, &offered);

    // Per-trade summary question: present the summary and ask if anything was missed.
    if duct_runs + pipe_runs + cond.circuits.len() + cond.mep.runs.len() + fp.heads() > 0 {
        let qid = job.next_qid(StageName::MepRead);
        let q = Question {
            id: qid,
            stage: StageName::MepRead,
            question: format!("{trade_summary} — anything not counted?"),
            why: "per-trade summary of MEP elements found".into(),
            choices: vec!["Looks correct".into(), "Missing items".into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: None,
                at: None,
                values: Some(read.to_json()),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("Looks correct".into()),
            answer_schema: None,
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Completeness,
        };
        if let Some(st) = job.stage_mut(StageName::MepRead) {
            st.questions.push(q);
        }
    }
    if m_sheets + p_sheets == 0 {
        job.add_finding(
            StageName::MepRead,
            "No mechanical or plumbing plans in the set",
            "ducts are read on M plan sheets and pipes on P plan sheets; classify found none",
            2,
            vec!["Check the sheet classification (printset.classify)".into()],
            None,
            false,
        );
    }

    // Each plan that read nothing: a question with the sheet.
    for r in read.sheets.iter().filter(|r| r.runs == 0).take(MAX_QUESTIONS_PER_STAGE) {
        let qid = job.next_qid(StageName::MepRead);
        let q = Question {
            id: qid,
            stage: StageName::MepRead,
            question: format!("{} ({}) read no {} runs — is this expected?", r.sheet, r.level, r.trade),
            why: "zero MEP results on a sheet that should have them".into(),
            choices: vec!["Yes, expected (schedule/detail sheet)".into(), "No, re-check this sheet".into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: Some(r.sheet.clone()),
                at: None,
                values: Some(r.to_json()),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("Yes, expected (schedule/detail sheet)".into()),
            answer_schema: None,
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Doubt,
        };
        if let Some(st) = job.stage_mut(StageName::MepRead) {
            st.questions.push(q);
        }
    }
    job.audit(
        "stage_run",
        "pipeline",
        None,
        Some(StageName::MepRead),
        Some(json!({"duct_runs": duct_runs, "pipe_runs": pipe_runs, "sheets": read_sheets})),
    );

    let mut out = read.to_json();
    out["runs"] = json!(duct_runs + pipe_runs);
    out["length_ft"] = json!(super::printmep::r1(duct_ft + pipe_ft));
    out["fittings"] = json!(0);
    out["conduit"] = cond.to_json();
    out["fire_protection"] = fp.to_json();
    if fp.missing() {
        out["fire_protection"]["sprinklers"] = said.to_json();
        out["fire_protection"]["offered"] = json!(offered);
        if let Some(m) = said.missing_input(&offered) {
            out["fire_protection"]["missing_input"] = m;
        }
    }
    out["trade_summary"] = json!(trade_summary);
    // The requirements a device's own reading can meet, before the build (Q6619).
    out["requirements"] = super::requirements::documents_pass(&job.devices);
    Ok(out)
}

/// The utility's transformer a one-line among `pages` names ([`super::utilityxfmr`]): placed, on
/// its pad, with its service feeder, into `sp`. `Err(None)`: no one-line names it; `Err(Some)`:
/// named, and why it couldn't be placed (a finding).
pub(super) fn utility_service(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    pages: &[(String, cadaddy_doc::Drawing)],
    types: &[super::gearbuild::FeederType],
) -> std::result::Result<super::utilityxfmr::Proposed, Option<String>> {
    let type_tags: Vec<String> = types.iter().map(|t| t.tag.clone()).collect();
    let gear_tag = super::ugplan::slab_level(sp).and_then(|l| super::ugplan::service_gear(sp, &l).map(|g| g.tag.clone())).unwrap_or_default();
    let mut called = None;
    let mut cover = None;
    let mut pad_notes = Vec::new();
    for (number, d) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(d);
        if called.is_none() {
            called = super::utilityxfmr::read(&texts, number, &gear_tag, &type_tags);
        }
        if cover.is_none() {
            cover = super::ugplan::callouts(number, &texts)
                .into_iter()
                .find(|c| c.what == "service_secondary")
                .and_then(|c| c.cover_in.map(|v| (v, format!("{}: {}", c.cite(), c.text.chars().take(120).collect::<String>()))));
        }
        if pad_notes.len() < 3 {
            pad_notes.extend(super::utilityxfmr::pad_notes(number, &texts));
        }
    }
    let called = called.ok_or(None)?;
    let p = super::utilityxfmr::propose(sp, &called, types, cover, &pad_notes).map_err(Some)?;
    sp.mep.equipment.push(p.equipment.clone());
    sp.concrete.pads.push(p.pad.clone());
    if let Some(f) = &p.feeder {
        sp.mep.feeders.push(f.clone());
    }
    Ok(p)
}

/// What [`drawn_gear_onto_plans`] did: the gear it placed (tag, where it was read), the tags whose
/// lettered or proposed place it replaced (built again), and the tags a plan draws but whose sheet
/// lines up with no level's plan.
#[derive(Default)]
pub(super) struct DrawnGearPlaced {
    pub(super) placed: Vec<String>,
    pub(super) tags: BTreeSet<String>,
    pub(super) replaced: BTreeSet<String>,
    pub(super) not_placeable: Vec<String>,
}

/// Gear the electrical plans draw (Q6437): each scheduled panel or switchboard whose label sits on
/// or beside a rectangle of a gear's proportions ([`super::gearbuild::drawn_gear`]) goes there,
/// the rectangle its footprint and the wall it touches the one its back is on, put onto its
/// level's plan by its sheet's registration as the rest of the sheet's reading was. It replaces
/// the place its lettering or its schedule's location gave (and this step's own of a run
/// before); gear placed any other way stays. A schedule's LOCATION then places only the gear no
/// plan draws.
pub(super) fn drawn_gear_onto_plans(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    rooms: &[super::gearbuild::RoomBox],
    gear: &BTreeMap<String, super::gearbuild::SubmittedGear>,
) -> DrawnGearPlaced {
    let mut out = DrawnGearPlaced::default();
    let Some(place) = place else { return out };
    // A place this step may replace: lettering, the layout of an earlier step (in the room the
    // prints call, or proposed), its own of a run before.
    let replaceable = |e: &cadaddy_walk3d::MepEquipment| {
        e.sources.get("position").map(String::as_str) == Some(super::printcond::ROOM_PANEL_POSITION)
            || super::gearbuild::laid_out(e)
            || e.sources.get("footprint").is_some_and(|f| f.starts_with(super::gearbuild::DRAWN_FOOTPRINT))
    };
    let mut todo: Vec<String> = sp
        .mep
        .panel_schedules
        .iter()
        .filter(|p| p.typical_of.is_none() && !super::panelsched::is_alternate(p))
        .map(|p| p.panel.trim().to_string())
        .filter(|t| !t.is_empty() && !sp.mep.equipment.iter().any(|e| e.tag.trim().eq_ignore_ascii_case(t) && !replaceable(e)))
        .collect();
    todo.dedup();
    if todo.is_empty() {
        return out;
    }
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let rule = super::gearbuild::DrawnRule::from_data();
    let mount_top = super::coderules::rules().into_iter().find(|r| r.id == "E-WORKSPACE").and_then(|r| r.mount_top_in).unwrap_or(78.0);
    let refs: Vec<super::printmep::SheetRef> =
        job_sheet_refs(job).into_iter().filter(|r| r.discipline.eq_ignore_ascii_case("E") && r.builds()).take(MAX_STAMP_SHEETS).collect();
    let mut made: Vec<cadaddy_walk3d::MepEquipment> = Vec::new();
    for r in &refs {
        if todo.is_empty() {
            break;
        }
        let sub = super::printmep::sheet_drawing(d, r);
        let su = super::printmep::paper_units_per_foot(&sub, r).unwrap_or(upf);
        let [x0, y0, x1, y1] = r.view.unwrap_or(r.rect);
        let inside = |p: cadaddy_geom::Vec2| p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1);
        let sheet = super::gearbuild::GearSheet {
            number: r.number.clone(),
            texts: cadaddy_mepfix::sheet_facts::texts_with_tags(&sub).into_iter().filter(|t| inside(t.at)).collect(),
            outlines: super::schedequip::plan_outlines(&sub),
            segments: super::gridtable::segments(&sub),
            upf: su,
        };
        // A sheet left at paper size: its reading scaled to the job's units about its corner.
        let k = upf / su;
        let to_drawing = |p: [f64; 2]| [x0 + (p[0] - x0) * k, y0 + (p[1] - y0) * k];
        let mut levels = vec![r.level.clone()];
        for l in &r.levels {
            if !levels.iter().any(|x| x.eq_ignore_ascii_case(l)) {
                levels.push(l.clone());
            }
        }
        for dg in super::gearbuild::drawn_gear(&todo, &sheet, &rule) {
            let (a, b) = (to_drawing(dg.min), to_drawing(dg.max));
            let onto = levels.iter().find_map(|code| {
                let level = super::printmep::level_name(code);
                let sim = place(a, &level)?;
                let (p, q) = (sim.apply(a), sim.apply(b));
                let (min, max) = ([p[0].min(q[0]), p[1].min(q[1])], [p[0].max(q[0]), p[1].max(q[1])]);
                let mid = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
                // The level whose plan it lands on, else the sheet's.
                let by_region = sp.levels.iter().find(|l| {
                    l.region
                        .is_some_and(|g| mid[0] >= g[0].min(g[2]) && mid[0] <= g[0].max(g[2]) && mid[1] >= g[1].min(g[3]) && mid[1] <= g[1].max(g[3]))
                });
                let name =
                    by_region.or_else(|| sp.levels.iter().find(|l| same_level_name(&l.name, &level))).map_or(level.clone(), |l| l.name.clone());
                Some((name, min, max))
            });
            let Some((level, min, max)) = onto else {
                out.not_placeable.push(format!("{} ({})", dg.tag, dg.sheet));
                continue;
            };
            let mid = cadaddy_geom::Vec2::new((min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0);
            let back = super::gearbuild::room_outline_on_plan(rooms, &level, None, mid)
                .and_then(|o| super::gearbuild::back_against(min, max, &o, (max[0] - min[0]).max(max[1] - min[1]).max(upf)));
            let schedule = sp.mep.panel_schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(&dg.tag));
            let g = gear.get(&dg.tag).or_else(|| gear.iter().find(|(k, _)| k.eq_ignore_ascii_case(&dg.tag)).map(|(_, v)| v));
            let e = super::gearbuild::drawn_equipment(&dg, &level, min, max, back, schedule, g, &rule, mount_top);
            out.placed.push(format!("{} ({})", e.tag, e.sources.get("position").cloned().unwrap_or_default()));
            todo.retain(|t| !t.eq_ignore_ascii_case(&dg.tag));
            out.not_placeable.retain(|t| !t.starts_with(&format!("{} (", dg.tag)));
            made.push(e);
        }
    }
    out.tags = made.iter().map(|e| e.tag.trim().to_ascii_uppercase()).collect();
    sp.mep.equipment.retain(|e| {
        let gone = out.tags.contains(&e.tag.trim().to_ascii_uppercase()) && replaceable(e);
        if gone {
            out.replaced.insert(e.tag.trim().to_ascii_uppercase());
        }
        !gone
    });
    sp.mep.equipment.extend(made);
    out
}

/// Where the electrical sheets (`pages`: riser and one-line labels, plan and sheet notes) call
/// each panel the schedules list and the plans don't draw: upper case tag → the calls, in page
/// order ([`super::gearbuild::called_in_texts`]).
pub(super) fn called_gear_locations(
    sp: &cadaddy_walk3d::BuildingSpec,
    pages: &[(String, cadaddy_doc::Drawing)],
) -> BTreeMap<String, Vec<super::gearbuild::CalledAt>> {
    let tags: Vec<String> = sp
        .mep
        .panel_schedules
        .iter()
        .filter(|p| p.typical_of.is_none() && !sp.mep.equipment.iter().any(|e| e.tag.eq_ignore_ascii_case(&p.panel)))
        .map(|p| p.panel.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let mut out: BTreeMap<String, Vec<super::gearbuild::CalledAt>> = BTreeMap::new();
    if tags.is_empty() {
        return out;
    }
    for (number, page) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(page);
        let what = if super::onelinegear::is_diagram(&texts) { "riser or one-line label" } else { "sheet note" };
        for (k, c) in super::gearbuild::called_in_texts(&texts, number, what, &tags) {
            out.entry(k).or_default().push(c);
        }
    }
    out
}

pub(super) fn gear_step(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    result: &mut Value,
) -> crate::Result<()> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    // No panel schedule and no one-line: no gear to build (a one-line alone still has its service).
    if sp.mep.panel_schedules.is_empty() && !pages.iter().any(|(_, d)| super::onelinegear::is_diagram(&cadaddy_mepfix::sheet_facts::texts(d))) {
        return Ok(());
    }
    let (tags, types, unsized_rows, type_tags, incoming, gear, inferred_boxes, rooms) = gear_gear_read(s, job, pages, &mut sp)?;
    let mut rooms = rooms;
    rooms.extend(building_outlines(s.doc()?, &sp));
    // The schedules' breakers left to the one-line (`OL`): the one-line's breaker and feeder.
    let mut feeds: Vec<super::equipsub::OnelineLoad> = Vec::new();
    for (_, d) in pages {
        for f in super::equipsub::oneline_loads(&cadaddy_mepfix::sheet_facts::texts(d), &[], &type_tags) {
            if !feeds.iter().any(|x| x.tag.eq_ignore_ascii_case(&f.tag)) {
                feeds.push(f);
            }
        }
    }
    let from_oneline = super::panelsched::fill_from_oneline(&mut sp, &feeds, &types);
    // Gear the plans draw goes where they draw it (its lettering's or schedule's place replaced).
    let drawn = drawn_gear_onto_plans(s.doc()?, job, &mut sp, place, &rooms, &gear);
    if !drawn.placed.is_empty() || !drawn.not_placeable.is_empty() {
        result["gear_drawn"] = json!({"placed": drawn.placed, "replaced": drawn.replaced, "not_placeable": drawn.not_placeable});
    }
    // Gear the plans already locate takes its box from its submittal.
    let mut resized: BTreeSet<String> = BTreeSet::new();
    {
        let work = super::coderules::rules().into_iter().find(|r| r.id == "E-WORKSPACE").unwrap_or_default();
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        for e in sp.mep.equipment.iter_mut() {
            if let Some(g) = gear.get(&e.tag)
                && super::gearbuild::take_submitted_size(e, g, &work, upf)
            {
                resized.insert(e.tag.to_ascii_uppercase());
            }
        }
    }
    // A panel its lettering put in a crossing wall stands clear of it.
    let mut slid: BTreeSet<String> = drawn.replaced.clone();
    {
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        let (walls, wall_types) = (sp.walls.clone(), sp.wall_types.clone());
        for e in sp.mep.equipment.iter_mut() {
            if super::gearbuild::clear_of_crossing_walls(e, &walls, &wall_types, upf) {
                slid.insert(e.tag.to_ascii_uppercase());
            }
        }
    }
    // Where the electrical sheets call the panels the plans don't draw (riser and one-line
    // labels, notes), after each schedule's own location (Q6513).
    let called = called_gear_locations(&sp, pages);
    let planned = super::gearbuild::plan(&sp, &types, &incoming, &gear, &rooms, &called);
    let mut new_tags: BTreeSet<String> = planned.equipment.iter().map(|e| e.tag.to_ascii_uppercase()).collect();
    new_tags.extend(drawn.tags.iter().cloned());
    new_tags.extend(resized.iter().cloned());
    new_tags.extend(slid.iter().cloned());
    let zones = planned.zones.clone();
    let placed: Vec<String> =
        planned.equipment.iter().map(|e| format!("{} ({})", e.tag, e.sources.get("position").cloned().unwrap_or_default())).collect();
    // Laid out in the room the prints call (the documents' room), and proposed (no print locates it).
    let by_status = |st: &str| -> Vec<String> {
        planned.equipment.iter().filter(|e| e.sources.get("status").is_some_and(|x| x.eq_ignore_ascii_case(st))).map(|e| e.tag.clone()).collect()
    };
    let (located, proposed) = (by_status(super::gearbuild::LOCATED), by_status(super::gearbuild::PROPOSED));
    sp.mep.equipment.extend(planned.equipment);
    // Its gear submittal's catalog parts are each panel's product (Q6591), laid out here or
    // drawn; a typical schedule's on each panel of its type.
    let catalogued = super::gearbuild::take_catalog(&mut sp, &gear);
    if catalogued > 0 {
        result["gear_catalogued"] = json!(catalogued);
    }
    // A panel only lettered or proposed, with no working space where that puts it, takes a face
    // in its room that has it.
    let (refaced, legs_moved) = panels_onto_clear_faces(s.doc()?, &mut sp, &rooms);
    if !refaced.is_empty() {
        let tags: Vec<String> = refaced.iter().take(12).cloned().collect();
        s.echo(format!("  panels moved to a wall face with their working space: {} ({})", refaced.len(), tags.join(", ")));
    }
    if legs_moved > 0 {
        s.echo(format!("  inferred fixture legs moved out of the equipment boxes they stood in: {legs_moved}"));
        result["fixture_legs_moved_off_gear"] = json!(legs_moved);
    }
    slid.extend(refaced.iter().cloned());
    new_tags.extend(refaced);
    // The one-line's feeders replace those read the same way before (a rerun).
    sp.mep.feeders.retain(|f| !f.source.contains("one-line tag"));
    let feeders = planned.feeders.len();
    sp.mep.feeders.extend(planned.feeders);
    // The one-line's own gear (Q6359): meter sockets, disconnects, gutters, transformers,
    // controls and the grounding electrodes, beside the gear they feed, and the feeders between
    // them by their tags. A rerun replaces what an earlier one laid out.
    let old_oneline: BTreeSet<String> =
        sp.mep.equipment.iter().filter(|e| super::onelinegear::is_oneline(e)).map(|e| e.tag.to_ascii_uppercase()).collect();
    sp.mep.equipment.retain(|e| !super::onelinegear::is_oneline(e));
    if let Some(g) = sp.mep.grounding.as_mut() {
        g.electrodes.retain(|e| !super::onelinegear::is_oneline_electrode(e));
    }
    let oneline = super::onelinegear::build_into(&mut sp, pages, &types, &unsized_rows);
    let oneline_tags: BTreeSet<String> = oneline.gear.iter().map(|t| t.to_ascii_uppercase()).collect();
    new_tags.extend(oneline_tags.iter().cloned());
    let feeders = feeders + oneline.feeders;
    // The utility's transformer the one-line names, on its pad outside the building, and its
    // service feeder to the service gear (Q6307); a rerun replaces the earlier one.
    let old_site: BTreeSet<String> = sp.mep.equipment.iter().filter(|e| super::utilityxfmr::is_site(e)).map(|e| e.tag.to_ascii_uppercase()).collect();
    sp.mep.equipment.retain(|e| !super::utilityxfmr::is_site(e));
    sp.concrete.pads.retain(|p| !old_site.contains(&p.equipment.trim().to_ascii_uppercase()));
    let service = utility_service(&mut sp, pages, &types);
    // The utility's service conductors land on the first piece of the service the one-line
    // draws (a CT cabinet, a meter ahead of the service gear), not past it to the gear (Q6359):
    // from there the one-line's own pieces carry the line on.
    if let Some(f) = service.as_ref().ok().and_then(|p| p.feeder.as_ref())
        && let Some((piece, _)) = oneline.entries.iter().find(|(_, t)| t.eq_ignore_ascii_case(&f.tag))
        && let Some(x) = sp.mep.feeders.iter_mut().rev().find(|x| x.tag == f.tag && x.from == f.from && x.to == f.to)
    {
        x.source = format!("{}; lands on {piece}, the first piece of the service the one-line draws (it carries the line on to {})", x.source, x.to);
        x.to = piece.clone();
        x.to_point = "line".into();
    }
    let site_tags: BTreeSet<String> =
        sp.mep.equipment.iter().filter(|e| super::utilityxfmr::is_site(e)).map(|e| e.tag.to_ascii_uppercase()).collect();
    new_tags.extend(site_tags.iter().cloned());
    let feeders = feeders + usize::from(service.as_ref().is_ok_and(|p| p.feeder.is_some()));
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    // The new gear built, then moved as the build moved its level to stack it. What took its
    // submittal's box is built again.
    let (site_pads, review) = gear_built(
        s,
        job,
        &mut sp,
        &drawn,
        feeders,
        from_oneline,
        &gear,
        &incoming,
        &inferred_boxes,
        &located,
        &new_tags,
        &old_oneline,
        &old_site,
        &oneline,
        &placed,
        &planned.unplaced,
        &proposed,
        &resized,
        &rooms,
        &site_tags,
        &slid,
        &type_tags,
        &types,
    )?;
    gear_findings(
        s,
        job,
        result,
        &mut sp,
        &service,
        feeders,
        &inferred_boxes,
        &located,
        &oneline,
        &placed,
        &planned.unplaced,
        &planned.room_issues,
        &proposed,
        &resized,
        &review,
        &rooms,
        &site_pads,
        &slid,
        &zones,
    )?;
    equipment_step(s, job, pages, &types, &tags, result)
}

/// The gear the documents give: the feeder types and their unsized rows, the incoming feeds, the
/// submitted gear, the gear wanted and its boxes inferred, the rooms gear goes in (a step of
/// [`gear_step`]).
fn gear_gear_read(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    sp: &mut cadaddy_walk3d::BuildingSpec,
) -> Result<(
    Vec<String>,
    Vec<super::gearbuild::FeederType>,
    Vec<String>,
    Vec<String>,
    BTreeMap<String, String>,
    BTreeMap<String, super::gearbuild::SubmittedGear>,
    Vec<String>,
    Vec<super::gearbuild::RoomBox>,
)> {
    let tags: Vec<String> = sp.mep.panel_schedules.iter().map(|p| p.panel.clone()).collect();
    let mut types: Vec<super::gearbuild::FeederType> = Vec::new();
    // Rows the feeder schedule prints unsized (`XX`): a feeder tagged so is a review question.
    let mut unsized_rows: Vec<String> = Vec::new();
    // A symbol's tag (a feeder tag the PDF import kept as its attribute) is read as printed.
    for (number, d) in pages {
        let (rows, no_size) = super::gearbuild::feeder_rows(&cadaddy_mepfix::sheet_facts::texts_with_tags(d), number);
        for f in rows {
            if !types.iter().any(|t| t.tag.eq_ignore_ascii_case(&f.tag)) {
                types.push(f);
            }
        }
        for u in no_size {
            if !unsized_rows.iter().any(|x| x.eq_ignore_ascii_case(&u)) {
                unsized_rows.push(u);
            }
        }
    }
    let type_tags: Vec<String> = types.iter().map(|t| t.tag.clone()).collect();
    let mut incoming: BTreeMap<String, String> = BTreeMap::new();
    for (_, d) in pages {
        for (k, v) in super::gearbuild::oneline_incoming(&cadaddy_mepfix::sheet_facts::texts_with_tags(d), &tags, &type_tags) {
            incoming.entry(k).or_insert(v);
        }
    }
    let mut gear: BTreeMap<String, super::gearbuild::SubmittedGear> = BTreeMap::new();
    // The gear submittals read (file, name, text): their drawing pages are read again by position.
    let mut read_files: Vec<(String, String, String)> = Vec::new();
    for f in super::submittals::pdf_files(&job.submittals).into_iter().take(MAX_GEAR_SUBMITTALS) {
        let name = std::path::Path::new(&f).file_stem().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string());
        let up = name.to_ascii_uppercase();
        if !cadaddy_mepfix::wordrules::words("equipment.gear_submittal_words").iter().any(|w| up.contains(w)) {
            continue;
        }
        let Ok(text) =
            crate::readfile::read(&f).map_err(|e| e.to_string()).and_then(|b| super::spec_import::pdf_text(&b, &f).map_err(|e| e.to_string()))
        else {
            continue;
        };
        super::gearbuild::merge_submitted(&mut gear, super::gearbuild::submittal_gear(&text, &tags, &name));
        read_files.push((f.clone(), name, text));
    }
    // Gear the text gives no size for: its elevation drawing (a page naming it and its sections),
    // read by position; else an agent's answer; else a question for the agent.
    let wanted: Vec<String> = sp
        .mep
        .panel_schedules
        .iter()
        .filter(|p| {
            p.typical_of.is_none() && !super::panelsched::is_alternate(p) && !sp.mep.equipment.iter().any(|e| e.tag.eq_ignore_ascii_case(&p.panel))
        })
        .map(|p| p.panel.clone())
        .filter(|t| gear.get(t).is_none_or(|g| g.size_in == [0.0; 3]))
        .collect();
    let read_pdf = super::file::io().and_then(|h| h.read_pdf);
    let mut looked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for tag in &wanted {
        let up = tag.to_ascii_uppercase();
        'files: for (f, name, text) in &read_files {
            for page in text.split("--- page ").skip(1) {
                let n: u32 = page.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0);
                let words: Vec<String> = page.split(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map(str::to_ascii_uppercase).collect();
                if n == 0 || !words.iter().any(|w| w == "SECTION#") || !words.contains(&up) {
                    continue;
                }
                looked.entry(tag.clone()).or_default().push(format!("{name} p.{n}"));
                let Some(read) = read_pdf else { continue };
                let Ok(bytes) = crate::readfile::read(f) else { continue };
                let Ok((d, _)) = read(&bytes, &json!({"page": n, "text": true, "images": false})) else { continue };
                if let Some(e) = super::gearbuild::elevation_at(&cadaddy_mepfix::sheet_facts::texts(&d)) {
                    let g = gear.entry(tag.clone()).or_default();
                    g.size_in = e.size_in;
                    g.top_plate_in = e.top_plate_in;
                    g.bottom_plate_in = e.bottom_plate_in;
                    if g.kind.is_empty() {
                        g.kind = e.kind;
                    }
                    g.source = format!("{name} p.{n} (elevation drawing)");
                    break 'files;
                }
            }
        }
    }
    for tag in &wanted {
        if gear.get(tag).is_some_and(|g| g.size_in != [0.0; 3]) {
            continue;
        }
        // An agent's answer to an earlier question.
        if let Some(a) = job
            .rules
            .iter()
            .find(|r| r.key == format!("gear:{}", tag.to_ascii_uppercase()))
            .and_then(|r| serde_json::from_str::<Value>(&r.value).ok())
        {
            let n = |k: &str| a.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0);
            let pair = |k: &str| a.get(k).and_then(Value::as_array).and_then(|v| Some([v.first()?.as_f64()?, v.get(1)?.as_f64()?]));
            if let (Some(h), Some(w), Some(dp)) = (n("height_in"), n("width_in"), n("depth_in")) {
                let g = gear.entry(tag.clone()).or_default();
                g.size_in = [h, w, dp];
                g.top_plate_in = pair("top_entry_in").or(g.top_plate_in);
                g.bottom_plate_in = pair("bottom_entry_in").or(g.bottom_plate_in);
                if let Some(feed) = a.get("feed").and_then(Value::as_str) {
                    g.feed = feed.to_ascii_lowercase();
                }
                g.source = "an agent's reading of the submittal (job answer)".into();
                continue;
            }
        }
        // A gear submittal the job has may still hold it: asked (the inferred box stands meanwhile).
        if !read_files.is_empty() {
            gear_question(job, tag, looked.get(tag).cloned().unwrap_or_default(), &read_files.iter().map(|(_, n, _)| n.clone()).collect::<Vec<_>>());
        }
    }
    // A panel no submittal sizes is still built (Q6359): its schedule's rating and circuits give
    // the typical enclosure (rules data, inferred); a submittal replaces it.
    let mut inferred_boxes: Vec<String> = Vec::new();
    for tag in &wanted {
        if gear.get(tag).is_some_and(|g| g.size_in.iter().all(|v| *v > 0.0)) {
            continue;
        }
        let Some(b) = sp.mep.panel_schedules.iter().find(|p| p.panel.eq_ignore_ascii_case(tag)).and_then(super::onelinegear::panel_box) else {
            continue;
        };
        let g = gear.entry(tag.clone()).or_default();
        g.size_in = b.size_in;
        if g.kind.is_empty() {
            g.kind = b.kind;
        }
        g.source = b.source;
        inferred_boxes.push(tag.clone());
    }
    let rooms: Vec<super::gearbuild::RoomBox> = {
        let d = s.doc()?;
        let offsets: BTreeMap<cadaddy_doc::Handle, cadaddy_geom::Vec2> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .map(|e| (e.handle, super::bspec::stacked_by(e)))
            .collect();
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        let doors: Vec<(String, cadaddy_geom::Vec2, f64)> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("door"))
            .filter_map(|e| {
                let (lo, hi) = super::fieldview::mesh_box(e)?;
                let at = cadaddy_geom::Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
                Some((super::bspec::made_level(e).unwrap_or_default(), at, (hi[0] - lo[0]).max(hi[1] - lo[1])))
            })
            .take(MAX_DOORS_FOR_GEAR)
            .collect();
        super::bspec::room_elements(d)
            .into_iter()
            .map(|r| super::gearbuild::RoomBox {
                offset: offsets.get(&r.handle).copied().unwrap_or(cadaddy_geom::Vec2::ZERO),
                doors: doors
                    .iter()
                    .filter(|(l, at, _)| l.eq_ignore_ascii_case(&r.level) && super::gearbuild::on_walls(&r.outline, *at, upf))
                    .map(|(_, at, w)| (*at, *w))
                    .collect(),
                level: r.level,
                number: r.number.unwrap_or_default(),
                name: r.name,
                outline: r.outline,
                building: false,
            })
            .collect::<Vec<_>>()
    };
    Ok((tags, types, unsized_rows, type_tags, incoming, gear, inferred_boxes, rooms))
}

/// The gear built into the model: what the step made before taken out, the gear, pads and
/// feeders laid, the progress line and the one-line's findings (a step of [`gear_step`]).
fn gear_built(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    drawn: &DrawnGearPlaced,
    feeders: usize,
    from_oneline: usize,
    gear: &BTreeMap<String, super::gearbuild::SubmittedGear>,
    incoming: &BTreeMap<String, String>,
    inferred_boxes: &[String],
    located: &[String],
    new_tags: &BTreeSet<String>,
    old_oneline: &BTreeSet<String>,
    old_site: &BTreeSet<String>,
    oneline: &super::onelinegear::Outcome,
    placed: &[String],
    planned_unplaced: &[(String, String)],
    proposed: &[String],
    resized: &BTreeSet<String>,
    rooms: &[super::gearbuild::RoomBox],
    site_tags: &BTreeSet<String>,
    slid: &BTreeSet<String>,
    type_tags: &[String],
    types: &[super::gearbuild::FeederType],
) -> Result<(Value, Value)> {
    let d = s.doc_mut()?;
    let stale: Vec<cadaddy_doc::Handle> = d
        .model
        .iter()
        .filter(|e| super::bimlook::made_tag(e, "kind") == Some("equipment"))
        .filter(|e| {
            super::bimlook::made_tag(e, "tag").is_some_and(|t| {
                let t = t.trim().to_ascii_uppercase();
                resized.contains(&t) || slid.contains(&t) || old_site.contains(&t) || site_tags.contains(&t) || old_oneline.contains(&t)
            })
        })
        .map(|e| e.handle)
        .collect();
    for h in &stale {
        d.model.remove(*h);
    }
    super::tradeatoms::drop_hosted(d, &stale);
    // The site gear's pads: the earlier ones go, the new ones are built (the build made the
    // others with the model).
    let pad_ids: BTreeSet<String> = old_site.iter().chain(site_tags).map(|t| format!("PAD-{t}")).collect();
    let old_pads: Vec<cadaddy_doc::Handle> = d
        .model
        .iter()
        .filter(|e| super::bimlook::made_tag(e, "tag").is_some_and(|t| pad_ids.contains(&t.trim().to_ascii_uppercase())))
        .map(|e| e.handle)
        .collect();
    for h in old_pads {
        d.model.remove(h);
    }
    let mut pads_only =
        cadaddy_walk3d::BuildingSpec { units_per_foot: sp.units_per_foot, levels: sp.levels.clone(), ..cadaddy_walk3d::BuildingSpec::default() };
    pads_only.mep.equipment = sp.mep.equipment.iter().filter(|e| super::utilityxfmr::is_site(e)).cloned().collect();
    pads_only.mep.feeders = sp.mep.feeders.iter().filter(|f| site_tags.contains(&f.from.trim().to_ascii_uppercase())).cloned().collect();
    pads_only.concrete.pads = sp.concrete.pads.iter().filter(|p| site_tags.contains(&p.equipment.trim().to_ascii_uppercase())).cloned().collect();
    let top = d.model.iter().map(|e| e.handle.0).max().unwrap_or(0);
    let site_pads = if pads_only.concrete.pads.is_empty() { Value::Null } else { super::concrete::build(d, &pads_only) };
    let pad_parts: Vec<cadaddy_doc::Handle> = d.model.iter().filter(|e| e.handle.0 > top).map(|e| e.handle).collect();
    let mut built = super::mep::build_equipment(d, &sp, Some(&new_tags));
    built.extend(pad_parts);
    for h in built {
        let level = d.model.iter().find(|e| e.handle == h).and_then(|e| super::bspec::made_level(e));
        let off = level.and_then(|l| rooms.iter().find(|r| r.level.eq_ignore_ascii_case(&l)).map(|r| r.offset)).unwrap_or(cadaddy_geom::Vec2::ZERO);
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            let _ = d.modify_entity(h, |e| {
                e.kind.transform(&m);
                e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
            });
        }
    }
    s.touch();
    // Pipe and duct through the dedicated space of the gear laid out or moved here: offset past
    // it as the build does for the rest, those runs built again.
    gear_space_after_layout(s, job, sp, &new_tags)?;
    // The gear checked against what lands on it; each failure an RFI.
    let review = s.execute("gear.review", &json!({})).unwrap_or_else(|e| json!({"error": e.to_string()}));
    let findings: Vec<&Value> = review.get("findings").and_then(Value::as_array).into_iter().flatten().collect();
    let line = format!(
        "  electrical gear: feeder types {} ({}); one-line feeds {}; schedule circuits given the one-line's breaker/feeder {from_oneline}; gear submittals give {} panels; at their plan symbols {}: {}; laid out {} ({} where the prints call them, {} proposed): {}; feeders {feeders}; unplaced {:?}; gear review: {} findings",
        types.len(),
        type_tags.join(", "),
        incoming.len(),
        gear.len(),
        drawn.placed.len(),
        drawn.placed.join("; "),
        placed.len(),
        located.len(),
        proposed.len(),
        placed.join("; "),
        planned_unplaced,
        findings.len()
    );
    report_progress(s, json!({"step": "electrical gear"}), &line);
    s.echo(line);
    if !inferred_boxes.is_empty() || !oneline.sheets.is_empty() {
        let kinds: Vec<String> = oneline.by_kind.iter().map(|(k, n)| format!("{k} {n}")).collect();
        let l = format!(
            "  gear without a submittal: {} panels boxed by their rating and circuits (inferred: {}); one-line gear ({}): {} pieces ({}), {} feeders ({} carrying the conductors coming in), {} connections unsized ({} built by code for their gear's rating), {} for review; labels on no line of the one-line, not built: {:?}",
            inferred_boxes.len(),
            inferred_boxes.join(", "),
            oneline.sheets.join(", "),
            oneline.gear.len() + oneline.electrodes.len(),
            kinds.join(", "),
            oneline.feeders,
            oneline.continued,
            oneline.no_size.len(),
            oneline.code_sized.len(),
            oneline.review.len(),
            oneline.skipped
        );
        report_progress(s, json!({"step": "electrical gear"}), &l);
        s.echo(l);
    }
    if !oneline.no_size.is_empty() {
        let list: Vec<String> = oneline
            .no_size
            .iter()
            .take(12)
            .map(|(f, t, tag)| {
                let printed = if tag.is_empty() { format!("{f} to {t} (no tag)") } else { format!("{f} to {t} (tagged {tag})") };
                match oneline.code_sized.iter().find(|c| c.0 == *f && c.1 == *t) {
                    Some(c) => format!("{printed}, built by code as {} (inferred)", c.3),
                    None => format!("{printed}, not built: no rating to size it by, or more than one set of the code tables carries (the engineer sizes parallel sets)"),
                }
            })
            .collect();
        let r = super::onelinegear::rules();
        let basis = if oneline.code_sized.is_empty() { r.unsized_source.clone() } else { format!("{}; {}", r.unsized_source, r.code_size_source) };
        job.add_finding(
            StageName::BimBuild,
            &format!("{} feeders on the one-line are unsized: {}", oneline.no_size.len(), list.join("; ")),
            &basis,
            2,
            vec!["Confirm each one built by code, or give its conductors, ground and conduit (a feeder schedule row for its tag)".into()],
            None,
            false,
        );
    }
    if !oneline.review.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("One-line gear not placed: {}", oneline.review.iter().take(8).cloned().collect::<Vec<_>>().join("; ")),
            "the one-line calls for it but no plan draws it and the model has no gear to set it beside: it is listed, not built at a stand-in place (fix-unplaced-equipment-parked-outside)",
            2,
            vec!["Locate it on the plans (or add the gear it stands beside), then build again".into()],
            None,
            false,
        );
    }
    Ok((site_pads, review))
}

/// The utility service and the gear's findings: resized and slid gear, the review's entry and
/// working-space checks, the zones, the electrodes, and the step's result (a step of
/// [`gear_step`]).
fn gear_findings(
    s: &mut Session,
    job: &mut GuidedJob,
    result: &mut Value,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    service: &std::result::Result<super::utilityxfmr::Proposed, Option<String>>,
    feeders: usize,
    inferred_boxes: &[String],
    located: &[String],
    oneline: &super::onelinegear::Outcome,
    placed: &[String],
    planned_unplaced: &[(String, String)],
    planned_room_issues: &[String],
    proposed: &[String],
    resized: &BTreeSet<String>,
    review: &Value,
    rooms: &[super::gearbuild::RoomBox],
    site_pads: &Value,
    slid: &BTreeSet<String>,
    zones: &[super::gearbuild::Zone],
) -> Result<()> {
    // The review's findings (read again from the review the build made).
    let findings: Vec<&Value> = review.get("findings").and_then(Value::as_array).into_iter().flatten().collect();
    match &service {
        Ok(p) => {
            let e = &p.equipment;
            let feeder = p.feeder.as_ref().map_or_else(
                || format!("no service feeder: {}", p.no_feeder.clone().unwrap_or_default()),
                |f| {
                    format!(
                        "service feeder {} {}→{}: ({}) {}\" with {} x {} {} each",
                        f.tag,
                        f.from,
                        f.to,
                        f.conduits,
                        f.conduit_in,
                        f.phases + f.neutrals,
                        f.size,
                        f.material
                    )
                },
            );
            s.echo(format!(
                "  utility transformer: {} on {} (proposed outside the building, {}), {}; pad {}; {feeder}",
                e.tag,
                e.level,
                e.properties.get("SERVICE LENGTH").cloned().unwrap_or_default(),
                e.properties.get("KVA").map(|k| k.split(" (").next().unwrap_or_default().to_string()).unwrap_or_default(),
                if site_pads.is_null() {
                    "not built".to_string()
                } else {
                    format!("built ({} element)", site_pads.get("concrete").cloned().unwrap_or(Value::Null))
                }
            ));
            result["utility_transformer"] = json!({
                "tag": e.tag, "level": e.level, "kva": e.properties.get("KVA"), "service_ft": p.service_ft,
                "feeder": p.feeder.as_ref().map(|f| json!({"tag": f.tag, "conduits": f.conduits, "conduit_in": f.conduit_in, "size": f.size, "material": f.material})),
                "no_feeder": p.no_feeder,
            });
            if let Some(why) = &p.no_feeder {
                job.add_finding(
                    StageName::BimBuild,
                    &format!(
                        "Service from {} to {}: conduits and conductors not read",
                        e.tag,
                        e.properties.get("FEEDS").cloned().unwrap_or_default()
                    ),
                    why,
                    2,
                    vec!["Give the service entrance conductors and conduits (the feeder schedule's row for the one-line's tag)".into()],
                    None,
                    false,
                );
            }
        }
        Err(Some(why)) => {
            s.echo(format!("  utility transformer: called by the one-line but not placed: {why}"));
            job.add_finding(
                StageName::BimBuild,
                "The utility transformer the one-line calls is not in the model",
                why,
                2,
                vec!["Place the service gear on the slab level (or locate the transformer) and run the job again".into()],
                None,
                false,
            );
        }
        Err(None) => {}
    }
    if !resized.is_empty() {
        s.echo(format!("  gear the plans locate, its box from its submittal: {}", resized.iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    if !slid.is_empty() {
        s.echo(format!("  panels slid clear of a crossing wall: {} ({})", slid.len(), slid.iter().take(12).cloned().collect::<Vec<_>>().join(", ")));
    }
    if !planned_room_issues.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Electrical rooms the proposed gear layout can't satisfy",
            &planned_room_issues.join("; "),
            2,
            vec!["Change the room or the gear: the layout is proposed".into()],
            None,
            false,
        );
    }
    for f in findings.iter().take(MAX_QUESTIONS_PER_STAGE) {
        let msg = f.get("message").and_then(Value::as_str).unwrap_or_default();
        let fix = f.get("fix").and_then(Value::as_str).unwrap_or_default();
        job.add_finding(
            StageName::BimBuild,
            &format!("Gear {}: {msg}", f.get("gear").and_then(Value::as_str).unwrap_or_default()),
            "gear.check against the feeders that land on it",
            2,
            vec![fix.to_string()],
            None,
            false,
        );
    }
    // Raceways a can's plate can't take: a wireway built over it (proposed), its basis on it.
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let space_rule = super::coderules::rules().into_iter().find(|r| r.sets == "working_space").unwrap_or_default();
    let mut wireways = Vec::new();
    for f in findings.iter().filter(|f| f.get("check").and_then(Value::as_str) == Some("entry")) {
        let gear_tag = f.get("gear").and_then(Value::as_str).unwrap_or_default();
        let sq_in =
            |v: Option<&str>| v.and_then(|t| t.split(',').next_back()).and_then(|t| t.trim().trim_end_matches("sq in").trim().parse::<f64>().ok());
        let message = f.get("message").and_then(Value::as_str).unwrap_or_default();
        let need = sq_in(f.get("needed").and_then(Value::as_str));
        let usable = message.split("sq in usable").next().and_then(|t| t.rsplit(',').next()).and_then(|t| t.trim().parse::<f64>().ok());
        let g = sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(gear_tag));
        if let (Some(g), Some(need), Some(usable)) = (g, need, usable)
            && let Some(mut w) = super::gearbuild::wireway_for(g, need, usable, upf, &space_rule)
        {
            super::gearbuild::wireway_clear_of_walls(&mut w, g, &sp.walls, &sp.wall_types, upf);
            job.add_finding(
                StageName::BimBuild,
                &format!("Gear {gear_tag}: {} built above it (proposed)", w.properties.get("CORRECTED_VALUE").cloned().unwrap_or_default()),
                &format!("{} [{}]", w.properties.get("CORRECTION_REASON").cloned().unwrap_or_default(), space_rule.wireway_cite),
                2,
                vec!["Or a larger enclosure, a pull section, or splitting the feed: the design value is on the object".into()],
                None,
                false,
            );
            wireways.push(w);
        }
    }
    // The working spaces and wireways drawn, moved as the build moved their level.
    let wireway_tags: BTreeSet<String> = wireways.iter().map(|w| w.tag.to_ascii_uppercase()).collect();
    sp.mep.equipment.retain(|e| !wireway_tags.contains(&e.tag.to_ascii_uppercase()));
    sp.mep.equipment.extend(wireways);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    let d = s.doc_mut()?;
    let offset_of = |l: &str| rooms.iter().find(|r| r.level.eq_ignore_ascii_case(l)).map_or(cadaddy_geom::Vec2::ZERO, |r| r.offset);
    for h in super::mep::build_equipment(d, &sp, Some(&wireway_tags)) {
        let off =
            d.model.iter().find(|e| e.handle == h).and_then(|e| super::bspec::made_level(e)).map_or(cadaddy_geom::Vec2::ZERO, |l| offset_of(&l));
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            let _ = d.modify_entity(h, |e| {
                e.kind.transform(&m);
                e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
            });
        }
    }
    const ZONE_LAYER: &str = "3D-Working-Space";
    if !zones.is_empty() {
        super::mep::ensure_layer(d, ZONE_LAYER, 4);
    }
    for z in zones {
        let Some(level) = sp.level(&z.level) else { continue };
        let off = offset_of(&z.level);
        let (z0, z1) = (level.elevation_ft * upf, (level.elevation_ft + z.height_ft) * upf);
        let mid = (z.min[1] + z.max[1]) / 2.0 + off.y;
        let (a, b) = (cadaddy_geom::Vec2::new(z.min[0] + off.x, mid), cadaddy_geom::Vec2::new(z.max[0] + off.x, mid));
        let mut m = super::wallgen::empty_mesh();
        super::wallgen::add_box(&mut m, a, b, z.max[1] - z.min[1], z0, z1);
        if !m.faces.is_empty() {
            let common = cadaddy_doc::Common { layer: ZONE_LAYER.into(), ..cadaddy_doc::Common::default() };
            d.add(&cadaddy_doc::Space::Model, common, cadaddy_doc::EntityKind::Mesh(m))?;
        }
    }
    s.touch();
    // The one-line's electrodes' conductors routed from the service gear.
    if !oneline.electrodes.is_empty() {
        match s.execute("grounding.route", &json!({})) {
            Ok(v) => result["gear_grounding"] = v,
            Err(e) => result["gear_grounding_error"] = json!(e.to_string()),
        }
    }
    result["gear"] = json!({
        "placed": placed, "located": located, "proposed": proposed, "feeders": feeders, "unplaced": planned_unplaced, "review": review,
        "inferred_boxes": inferred_boxes,
        "oneline": {
            "sheets": oneline.sheets, "gear": oneline.gear, "electrodes": oneline.electrodes, "by_kind": oneline.by_kind,
            "feeders": oneline.feeders, "continued": oneline.continued,
            "unsized": oneline.no_size.iter().map(|(f, t, tag)| json!({"from": f, "to": t, "tag": tag})).collect::<Vec<_>>(),
            "sized_by_code": oneline.code_sized.iter().map(|(f, t, tag, m)| json!({"from": f, "to": t, "tag": tag, "makeup": m, "provenance": "inferred"})).collect::<Vec<_>>(),
            "review": oneline.review, "skipped": oneline.skipped,
        },
    });
    Ok(())
}

/// The load calculation (Q6194, [`super::loadcalc`]): the model's loads per circuit, panel,
/// feeder and service by the code sheet's occupancy, checked against the panel schedules and the
/// documents' load summaries; its CSV and text report beside the job's drawing.
pub(super) fn load_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) -> crate::Result<()> {
    match super::bspec::current(s, "bim_build") {
        Ok((sp, true)) if !sp.mep.panel_schedules.is_empty() => {}
        _ => return Ok(()),
    }
    let mut params = json!({"force": true});
    if let Some((number, words)) = code_sheet(job) {
        // The code sheet's occupancies kept with the spec: a later calculation uses them too.
        let groups = super::valueeng::occupancies(&words);
        if let (Some((_, text)), Ok((mut sp, true))) = (groups.first(), super::bspec::current(s, "bim_build")) {
            sp.mep.occupancy = groups.iter().map(|g| g.0.as_str()).collect::<Vec<_>>().join(", ");
            sp.mep.occupancy_source = format!("{number}: {text}");
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
        params["code_texts"] = json!(words);
        params["code_sheet"] = json!(number);
    }
    if let Some(ck) = job.checkpoint.clone().filter(|_| job.checkpoint_given) {
        let p = std::path::Path::new(&ck);
        let stem = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "job".into());
        params["csv"] = json!(p.with_file_name(format!("{stem}-loadcalc.csv")).to_string_lossy().to_string());
        params["text"] = json!(p.with_file_name(format!("{stem}-loadcalc.txt")).to_string_lossy().to_string());
    }
    let v = s.execute("bim.loadcalc", &params)?;
    let by = v["by_rule"].as_object().map(|m| m.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ")).unwrap_or_default();
    let svc = &v["service"];
    // How many circuits took their load from the schedules and how many from the model, over every panel.
    let used = |k: &str| v["panels"].as_array().into_iter().flatten().filter_map(|p| p["used_from"][k].as_u64()).sum::<u64>();
    progress_line(&format!(
        "  load calculation ({}): {} panels; service {} demand {} VA = {} A (rated {}); findings {} ({by}); circuits' loads from the schedules {}, the model {}; the model's devices first: {} VA = {} A",
        v["occupancy"]["name"].as_str().unwrap_or("?"),
        v["panels"].as_array().map_or(0, Vec::len),
        svc["panel"].as_str().unwrap_or("-"),
        svc["demand_va"],
        svc["demand_a"],
        svc["rating_a"],
        v["findings_total"],
        used("schedule"),
        used("model"),
        svc["model"]["demand_va"],
        svc["model"]["demand_a"]
    ));
    result["load_calc"] = json!({
        "occupancy": v["occupancy"], "service": {"panel": svc["panel"], "demand_va": svc["demand_va"], "demand_a": svc["demand_a"], "rating_a": svc["rating_a"],
                                                 "model": {"demand_va": svc["model"]["demand_va"], "demand_a": svc["model"]["demand_a"]}},
        "panels": v["panels"].as_array().map_or(0, Vec::len), "findings": v["findings_total"], "by_rule": v["by_rule"], "csv": v["csv"], "text": v["text"],
    });
    Ok(())
}

/// Value engineering (Q6154, [`super::valueeng`]): the building's code-analysis sheet (the
/// general sheets', else the architectural ones': the first that gives a construction type), the
/// specs' wiring-methods tables, each alternative tiered, priced with its manpower and modelled;
/// one needing an RFI gets its draft (and its sketch beside the job's drawing).
pub(super) fn value_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) -> crate::Result<()> {
    if !matches!(super::bspec::current(s, "bim_build"), Ok((_, true))) {
        return Ok(());
    }
    let specs = job_specs(job);
    let code = code_sheet(job);
    // Its files beside the job's own drawing.
    let beside = job.checkpoint.clone().filter(|_| job.checkpoint_given).map(|ck| {
        let p = std::path::Path::new(&ck);
        let stem = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "job".into());
        (
            p.with_file_name(format!("{stem}-ve")).to_string_lossy().to_string(),
            p.with_file_name(format!("{stem}-ve-prices.csv")).to_string_lossy().to_string(),
        )
    });
    let mut params = json!({"specs": specs, "force": true});
    if let Some((number, words)) = &code {
        params["code_texts"] = json!(words);
        params["code_sheet"] = json!(number);
    }
    if let Some(db) = job.cost_db.as_ref().filter(|p| !p.trim().is_empty()) {
        params["cost_db"] = json!(db);
        if let Some((_, book)) = &beside {
            params["price_book"] = json!(book);
        }
    }
    if let Some((dir, _)) = &beside {
        params["sketches"] = json!(dir);
    }
    let v = s.execute("ve.study", &params)?;
    let scenarios = v["scenarios"].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    let mut rfis = Vec::new();
    for sc in &scenarios {
        let tier = sc["tier"].as_str().unwrap_or_default();
        let name = sc["name"].as_str().unwrap_or_default();
        let q = &sc["quantity"];
        let over = if sc["kind"] == "feeder" {
            format!("{} feeders, {:.0} ft", q["feeders"], q["feet"].as_f64().unwrap_or(0.0))
        } else {
            format!("{} circuits and {} homeruns, {:.0} ft", q["circuits"], q["homeruns"], q["feet"].as_f64().unwrap_or(0.0))
        };
        let unpriced: Vec<&str> = sc["unpriced"].as_array().map(|u| u.iter().filter_map(Value::as_str).take(6).collect()).unwrap_or_default();
        let money = match (sc["saves"]["cost"].as_f64(), sc["saves"]["man_hours"].as_f64()) {
            (Some(c), Some(h)) => format!(
                "; saves ${c:.0} and {h:.0} man-hours ({:.1} crew-days) over {over}{}",
                sc["saves"]["crew_days"].as_f64().unwrap_or(0.0),
                if sc["saves"]["complete"].as_bool() == Some(false) {
                    format!(" (of what is priced; no price for {})", unpriced.join(", "))
                } else {
                    String::new()
                }
            ),
            _ if sc["as_designed"].is_object() => format!(
                "; over {over}: savings not priced (no price for {}); of what is priced, as designed ${:.0} and {:.0} man-hours, the alternative ${:.0} and {:.0} man-hours",
                unpriced.join(", "),
                sc["as_designed"]["cost"].as_f64().unwrap_or(0.0),
                sc["as_designed"]["man_hours"].as_f64().unwrap_or(0.0),
                sc["alternative"]["cost"].as_f64().unwrap_or(0.0),
                sc["alternative"]["man_hours"].as_f64().unwrap_or(0.0),
            ),
            _ => String::new(),
        };
        let why = sc["why"].as_str().map(|w| format!(" ({w})")).unwrap_or_default();
        lines.push(format!("{name}: {tier}{why}{money}"));
        if let Some(id) = sc["rfi"]["id"].as_str() {
            rfis.push(id.to_string());
        }
        if !matches!(tier, "allowed_now" | "needs_rfi") {
            continue;
        }
        job.add_finding(
            StageName::BimBuild,
            &format!("Value engineering ({}): {name}{money}", tier.replace('_', " ")),
            "a wiring method the code allows saves material and labor; the model stays as designed until approved (ve.scenario shows it)",
            3,
            vec![if tier == "needs_rfi" { "Send the drafted RFI".into() } else { "Price it into the bid as allowed".into() }],
            None,
            false,
        );
    }
    let f = &v["facts"];
    let line = format!(
        "  value engineering: construction type {}; sprinklered {}; occupancies {}; {} wiring-method applications read; {}",
        code.as_ref()
            .and(f["construction_type"]["value"].as_str())
            .map(|c| format!("{c} ({})", code.as_ref().map(|c| c.0.as_str()).unwrap_or_default()))
            .unwrap_or_else(|| "not found".into()),
        f["sprinklered"]["value"].as_bool().map_or("not said", |b| if b { "yes" } else { "no" }),
        f["occupancies"]
            .as_array()
            .map(|o| o.iter().filter_map(|x| x["value"].as_str()).collect::<Vec<_>>().join(", "))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "not said".into()),
        v["applications"].as_array().map_or(0, Vec::len),
        lines.join("; ")
    );
    report_progress(s, json!({"step": "value engineering"}), &line);
    s.echo(line);
    result["value_engineering"] = json!({"facts": v["facts"], "groups": v["groups"], "scenarios": scenarios, "rfis": rfis, "pricing": v["pricing"], "price_book": v["price_book"]});
    Ok(())
}

/// The specification's wiring-methods tables (26 05 19), its minimum raceway size and the
/// circuits a homerun may share, stored in the drawing for the router (Q6152).
pub(super) fn route_methods_step(s: &mut Session, job: &GuidedJob, docs: &[super::scope::Doc]) {
    let specs = job_specs(job);
    let mut m = super::conduitroute::Methods::default();
    let b2b = &super::mepatoms::rules().box_clear.back_to_back;
    // The remedy for boxes back to back in a rated wall (Q6488): the pads wherever a document
    // names them, else a separation one names.
    let mut remedy: Option<(super::mepatoms::boxclear::Remedy, String)> = None;
    let mut take = |found: Option<(super::mepatoms::boxclear::Remedy, String)>, at: &str| {
        if let Some((r, line)) = found
            && remedy
                .as_ref()
                .is_none_or(|(have, _)| *have != super::mepatoms::boxclear::Remedy::Putty && r == super::mepatoms::boxclear::Remedy::Putty)
        {
            remedy = Some((r, format!("{at}: {line}")));
        }
    };
    // Where the documents forbid back-to-back devices (Q6553): the first note, keynote or
    // specification that does; one naming any wall over one naming fire-rated walls only.
    let mut forbid: Option<(super::mepatoms::boxclear::Forbid, String)> = None;
    let mut forbids = |found: Option<super::mepatoms::boxclear::Forbid>, at: &str| {
        if let Some(f) = found
            && forbid.as_ref().is_none_or(|(have, _)| have.rated_only && !f.rated_only)
        {
            forbid = Some((f, at.to_string()));
        }
    };
    for (section, text) in super::valueeng::spec_texts(&specs) {
        take(b2b.remedy_in(&text), &format!("spec {}", section.trim()));
        forbids(b2b.forbid_in(&text), &format!("spec {}", section.trim()));
        m.applications.extend(super::valueeng::wiring_applications(&text, &section).into_iter().map(|a| super::conduitroute::MethodApp {
            section: a.section,
            item: a.item,
            application: a.application,
            methods: a.methods,
        }));
        super::conduitroute::spec_limits(&text, &section, &mut m);
        m.places.merge(super::mepatoms::place::spec_places(&text, &section, super::mepatoms::rules()));
    }
    for doc in docs.iter().take(10_000) {
        for p in doc.paras.iter().take(10_000) {
            take(b2b.remedy_in(&p.text), &format!("{} {}", doc.name.trim(), p.at.trim()));
            forbids(b2b.forbid_in(&p.text), &format!("{} {}", doc.name.trim(), p.at.trim()));
        }
    }
    if let Some((r, src)) = remedy {
        m.rated_box_remedy = r.as_str().to_string();
        m.rated_box_remedy_source = src;
    }
    if let Some((f, at)) = forbid {
        m.back_to_back_forbidden = format!("{at}: {}", f.line);
        m.back_to_back_forbidden_rated_only = f.rated_only;
        progress_line(&format!(
            "  back-to-back devices forbidden in {} ({}): every pair separated",
            if f.rated_only { "fire-rated walls" } else { "every wall" },
            m.back_to_back_forbidden
        ));
    }
    progress_line(&format!(
        "  rated-wall boxes back to back: {}",
        if m.rated_box_remedy.is_empty() {
            "no document names the remedy (the rules' default)".to_string()
        } else {
            format!("{} ({})", m.rated_box_remedy, m.rated_box_remedy_source)
        }
    ));
    progress_line(&format!(
        "  raceway by place: outdoors {}; whips {} dry, {} wet{}",
        if m.places.outdoor.is_empty() {
            "not said (the rules' default)".to_string()
        } else {
            format!("{} ({})", m.places.outdoor.join("/"), m.places.outdoor_source)
        },
        if m.places.whip_dry.is_empty() { "not said".to_string() } else { m.places.whip_dry.join("/") },
        if m.places.whip_wet.is_empty() { "not said".to_string() } else { m.places.whip_wet.join("/") },
        m.places.whip_max_ft.map_or_else(String::new, |v| format!("; longest whip {v} ft"))
    ));
    progress_line(&format!(
        "  wiring methods for routing: {} application(s) from {} spec file(s); minimum raceway {}; circuits per homerun {}",
        m.applications.len(),
        specs.len(),
        m.min_size_in.map_or_else(|| "not said".to_string(), |v| format!("{v} in")),
        m.max_circuits.map_or_else(|| "not said".to_string(), |v| v.to_string())
    ));
    if let Ok(d) = s.doc_mut() {
        m.store(d);
    }
}

/// The documents' low-voltage pathways (Q6203): every note, legend note and specification
/// paragraph that names a pathway for the low-voltage outlets (the scope reading's documents,
/// and the sheets whose title names the low-voltage systems whatever their number's prefix, read
/// as that trade's), stored for the router.
pub(super) fn lv_pathways_step(s: &mut Session, job: &GuidedJob, docs: &[super::scope::Doc]) {
    let t0 = web_time::Instant::now();
    let mut all: Vec<super::scope::Doc> = docs.to_vec();
    let mut lv_sheets: Vec<String> = Vec::new();
    let read_pdf = super::file::io().and_then(|h| h.read_pdf);
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |c: &Value, k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let wanted: BTreeSet<usize> = super::conduitroute::lv::lv_sheets(&classified).into_iter().collect();
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (i, c) in classified.iter().enumerate().take(5_000) {
        let number = text(c, "number");
        if number.is_empty() || !wanted.contains(&i) || lv_sheets.len() >= MAX_LEGEND_SHEETS * 2 {
            continue;
        }
        let name = number.split('/').next().unwrap_or("").to_string();
        // Read already (its discipline's sheets): it speaks for the low-voltage trade.
        if let Some(d) = all.iter_mut().find(|d| d.name == name) {
            d.trade = Some("low voltage".into());
            lv_sheets.push(name);
            continue;
        }
        let Some(read) = read_pdf else { continue };
        if let Ok(page) = sheet_page(job, c, &mut files, read) {
            let mut doc = super::scope::sheet_doc(&name, &cadaddy_mepfix::sheet_facts::texts(&page));
            doc.trade = Some("low voltage".into());
            all.push(doc);
            lv_sheets.push(name);
        }
    }
    let lv = super::conduitroute::lv::read(&all);
    progress_line(&format!(
        "  low-voltage pathways: {} statement(s) from {} document(s) (low-voltage sheets {}); minimum size {}; firestop by {}; {:.1} s",
        lv.statements.len(),
        lv.docs_read,
        if lv_sheets.is_empty() { "none".to_string() } else { lv_sheets.join(", ") },
        lv.min_size_in.map_or_else(|| "not said".to_string(), |v| format!("{v} in")),
        if lv.firestop_by.is_empty() { "not said" } else { lv.firestop_by.as_str() },
        t0.elapsed().as_secs_f64()
    ));
    // The fire alarm wiring method the same documents state (Q6503: a raceway below a height,
    // plenum cable, Class A), for the router.
    let fa = super::conduitroute::fa::read_documents(&all);
    if fa != super::conduitroute::fa::WiringDocs::default() {
        progress_line(&format!(
            "  fire alarm wiring: raceway {}, plenum cable {}, Class A {}",
            fa.raceway
                .as_ref()
                .map_or_else(|| "not said".to_string(), |(m, b, _)| b.map_or_else(|| format!("{m} throughout"), |b| format!("{m} below {b} ft"))),
            if fa.plenum.is_some() { "said" } else { "not said" },
            if fa.class_a.is_some() { "said" } else { "not said" },
        ));
    }
    if let Ok(d) = s.doc_mut() {
        lv.store(d);
        fa.store(d);
    }
}

/// What routing the circuits found (Q6152): its line, the clashes by trade pair and level, the
/// entry windows the submittals don't give (a question), the windows too small, the boxes
/// overfilled; the takeoff written beside the job's drawing.
pub(super) fn route_report_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) {
    let Some(r) = s.doc().ok().and_then(super::conduitroute::stored_report) else { return };
    if r["routed"] == json!(false) || r["routed_circuits"].as_u64().unwrap_or(0) == 0 {
        return;
    }
    let n = |k: &str| r[k].as_array().map_or(0, Vec::len);
    let pairs: Vec<String> = r["clashes_by_pair_level"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(pair, levels)| {
            let per: Vec<String> = levels.as_object().into_iter().flatten().map(|(l, c)| format!("{l} {c}")).collect();
            format!("{pair}: {}", per.join(", "))
        })
        .collect();
    let line = format!(
        "  conduit routed: {} circuits, {} homeruns ({} by corridor, {} circuits sharing), {} ft (the estimate was {} ft) {}; clashes {} [{}]; entry conflicts {}; rated penetrations {}; boxes overfilled {} of {}; conductors upsized {}; unrouted {}",
        r["routed_circuits"],
        r["homeruns"],
        r["homeruns_by_corridor"],
        r["grouped_circuits"],
        r["routed_ft"],
        r["estimated_ft_before"],
        r["ft_by_method_size"],
        n("clashes"),
        pairs.join("; "),
        n("conflicts"),
        n("penetrations"),
        r["box_fill"]["over"].as_array().map_or(0, Vec::len),
        r["box_fill"]["checked"],
        n("conductors_upsized"),
        n("unrouted"),
    );
    progress_line(&line);
    if n("clashes") > 0 {
        // Corrected for the field (Q6216): each the ceiling space can take is offset under (else
        // over) the obstacle, the design height kept beside the installed one.
        // Holes too close in one member: bored as one for both raceways (`E-BORE-SHARE`).
        let offsets = r["clashes_corrected"].as_u64().unwrap_or(0) as usize;
        let shared = r["clashes"].as_array().map_or(0, |a| a.iter().filter(|c| c["corrected"]["rule"] == "E-BORE-SHARE").count());
        let fixed = offsets + shared;
        job.add_conflict(
            StageName::BimBuild,
            &format!(
                "{} conduit clash(es) the router could not route around: {offsets} built with a field offset, {shared} holes bored as one for two raceways, {} left: {}",
                n("clashes"),
                n("clashes").saturating_sub(fixed),
                pairs.join("; ")
            ),
            "each offset keeps the routed height as its design value beside the installed one (bim.provenance {corrections: true}); each left is a review item of kind clash with both objects, the spot, the clearance needed and a fix (conduit.route {section: \"clashes\"})",
            2,
            vec!["Coordinate each clash left with the other trade (a sleeve, a move)".into()],
            n("clashes"),
            fixed,
        );
    }
    // Conductors the routing upsized for voltage drop: corrected, the design conductors kept on
    // each circuit's tag (Q6216).
    if n("conductors_upsized") > 0 {
        job.add_conflict(
            StageName::BimBuild,
            &format!("{} circuit(s) too long for their conductors: built with the next size, the design conductors kept", n("conductors_upsized")),
            "each circuit keeps its design conductors beside the installed ones (conduit.route {section: \"conductors_upsized\"}): the documents' length table or 3% voltage drop",
            2,
            vec!["Check the upsized conductors against the circuits' loads".into()],
            n("conductors_upsized"),
            n("conductors_upsized"),
        );
    }
    if n("conflicts") > 0 {
        // Corrected for the field (Q6216, `E-ENTRY-PULLBOX`): a panel whose entry window can't
        // take its raceways gets a pull box over (under) it that they land in, inferred.
        let fixed = entry_pull_boxes(s, &r);
        job.add_conflict(
            StageName::BimBuild,
            &format!(
                "{} panel entry conflict(s): the raceways don't fit the allowed entry window: {fixed} land in a pull box built at their panel",
                n("conflicts")
            ),
            "the router never squeezes raceways outside a gear's allowed conduit area (conduit.route {section: \"conflicts\"}); the field sets a pull box on the panel that the raceways land in, sized for them (tradepractice.json E-ENTRY-PULLBOX), built inferred; a panel with no entry data stays a question",
            2,
            vec!["Check each pull box against the panel's submittal; a gutter or a larger can is the alternative".into()],
            n("conflicts"),
            fixed,
        );
    }
    let unknown: Vec<String> = r["entry_unknown"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    if !unknown.is_empty() {
        let qid = job.next_qid(StageName::BimBuild);
        let q = Question {
            id: qid,
            stage: StageName::BimBuild,
            question: format!(
                "Where may the branch raceways enter these panels? Their submittals give no conduit area: {}",
                unknown.iter().take(12).cloned().collect::<Vec<_>>().join(", ")
            ),
            why: "the router lands each homerun in its panel's allowed entry window; without one it centres them on the top (derived)".into(),
            choices: vec!["Top, centred (as routed)".into(), "Give the conduit areas".into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: None,
                at: None,
                values: Some(json!({"panels": unknown})),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("Top, centred (as routed)".into()),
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
    let over = r["box_fill"]["over"].as_array().map_or(0, Vec::len);
    if over > 0 {
        // Corrected for the field (Q6216): each box the next box holds is built with it, its design
        // box kept beside it; only one no box of the rules holds stays open.
        let fixed = r["box_fill"]["corrected"].as_u64().unwrap_or(0) as usize;
        let left = over.saturating_sub(fixed);
        job.add_conflict(
            StageName::BimBuild,
            &format!(
                "{over} box(es) over their NEC 314.16 fill (or short of NEC 314.28 for #4 and larger) with the conductors the pieces put in them: {fixed} built with a bigger box, {left} left"
            ),
            &format!(
                "each corrected box keeps its design box beside the installed one (bim.provenance {{corrections: true}}); {}{}",
                r["box_fill"]["rule"].as_str().unwrap_or_default(),
                if left > 0 {
                    "; nothing in the box rules holds the rest: fewer raceways into them, or a larger pull box (conduit.route {section: \"box_fill\"})"
                } else {
                    ""
                }
            ),
            2,
            vec!["Check the larger boxes; move a raceway to a junction box where one is preferred".into()],
            over,
            fixed,
        );
    }
    // The takeoff beside the job's own drawing.
    if job.checkpoint_given
        && let Some(ck) = job.checkpoint.clone()
    {
        let p = std::path::Path::new(&ck);
        let stem = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "job".into());
        let file = p.with_file_name(format!("{stem}-conduit-takeoff.csv")).to_string_lossy().to_string();
        match s.execute("conduit.takeoff", &json!({"group_by": ["level", "area", "circuit"], "file": file, "force": true})) {
            Ok(v) => {
                progress_line(&format!("  conduit takeoff: {} lines, {} firestop; written to {}", v["line_count"], v["firestop"], file));
                result["conduit_takeoff"] = json!({"file": file, "lines": v["line_count"], "totals": v["totals"]});
            }
            Err(e) => result["conduit_takeoff_error"] = json!(e.to_string()),
        }
    }
    result["conduit_route"] = json!({
        "circuits": r["routed_circuits"], "homeruns": r["homeruns"], "routed_ft": r["routed_ft"],
        "clashes": n("clashes"), "conflicts": n("conflicts"), "penetrations": n("penetrations"), "unrouted": n("unrouted"),
    });
}

/// A spare circuit of the nearest electrical panel on `level` to `at` (sheet units): the panel,
/// the circuit (the schedule's spares, then its spaces, else a new breaker `X1`…) and what the
/// breaker is. `taken`: how many each panel gave already. `None`: no panel on that level.
pub(super) fn spare_on_nearest_panel(
    sp: &cadaddy_walk3d::BuildingSpec,
    level: &str,
    at: [f64; 2],
    taken: &mut BTreeMap<String, usize>,
) -> Option<(String, String, String)> {
    let kinds = &super::conduitroute::rules().gear.kinds;
    let panel = sp
        .mep
        .equipment
        .iter()
        .filter(|e| same_level_name(&e.level, level))
        .filter(|e| {
            let k = format!("{} {}", e.kind, e.title).to_ascii_lowercase();
            kinds.iter().any(|w| k.contains(w.as_str()))
        })
        .map(|e| {
            let c = [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0];
            ((c[0] - at[0]).abs() + (c[1] - at[1]).abs(), e)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?
        .1;
    let (spare, space) = super::conduitroute::gap::spare_circuits(sp, &panel.tag);
    let free: Vec<String> = spare.into_iter().chain(space).collect();
    let n = taken.entry(panel.tag.to_ascii_uppercase()).or_default();
    let got = match free.get(*n) {
        Some(c) => (panel.tag.clone(), c.clone(), format!("spare {c}")),
        None => (panel.tag.clone(), format!("X{}", n.saturating_sub(free.len()) + 1), "no spare listed: a new breaker".to_string()),
    };
    *n += 1;
    Some(got)
}

/// The pull boxes the field sets on panels whose entry window can't take their raceways (the
/// routing's entry `conflicts` with a raceway count): one per panel and side, as wide as the panel
/// or the raceways need (`E-ENTRY-PULLBOX`: NEC 314.28(A)(2) for an angle pull, six times the
/// largest raceway plus the others), built inferred over (under) the panel. The conflicts they
/// settle.
pub(super) fn entry_pull_boxes(s: &mut Session, report: &Value) -> usize {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return 0 };
    let rule = super::provenance::rule("E-ENTRY-PULLBOX");
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // By panel, level and side: the raceways that don't fit and the most the window holds.
    let mut by: BTreeMap<(String, String, String), (usize, usize, usize)> = BTreeMap::new();
    for c in report["conflicts"].as_array().into_iter().flatten().take(10_000) {
        let (Some(gear), Some(level)) = (c["gear"].as_str(), c["level"].as_str()) else { continue };
        let Some(raceways) = c["raceways"].as_u64() else { continue };
        let e = by.entry((gear.to_string(), level.to_string(), c["side"].as_str().unwrap_or("top").to_string())).or_default();
        e.0 += 1;
        e.1 = e.1.max(raceways as usize);
        e.2 = e.2.max(c["holds"].as_u64().unwrap_or(0) as usize);
    }
    let mut new_equipment: BTreeSet<String> = BTreeSet::new();
    let mut settled = 0usize;
    for ((gear, level, side), (n, raceways, holds)) in by {
        // A build run again: the box an earlier run set is there already.
        if sp
            .mep
            .equipment
            .iter()
            .any(|e| e.kind == "pull_box" && e.tag.eq_ignore_ascii_case(&format!("{gear}-PB")) && same_level_name(&e.level, &level))
        {
            settled += n;
            continue;
        }
        let Some(g) = sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(&gear) && same_level_name(&e.level, &level)).cloned() else {
            continue;
        };
        let largest = rule.default_size_in.max(0.5);
        let need_in = 6.0 * largest + (raceways.saturating_sub(1) as f64) * largest;
        let gear_w_in = ((g.max[0] - g.min[0]).abs().max((g.max[1] - g.min[1]).abs())) / upf * 12.0;
        let w = gear_w_in.max(need_in);
        let (cx, cy) = ((g.min[0] + g.max[0]) / 2.0, (g.min[1] + g.max[1]) / 2.0);
        // As wide as it needs along the panel's long side, 6" deep (else the panel's depth).
        let along_x = (g.max[0] - g.min[0]).abs() >= (g.max[1] - g.min[1]).abs();
        let depth = (if along_x { g.max[1] - g.min[1] } else { g.max[0] - g.min[0] }).abs().max(0.5 * upf);
        let (hw, hd) = if along_x { (w / 24.0 * upf, depth / 2.0) } else { (depth / 2.0, w / 24.0 * upf) };
        let height_ft = rule.reach_ft.max(1.0);
        let bottom = if side == "bottom" { (g.bottom_ft - height_ft).max(0.0) } else { g.bottom_ft + g.height_ft };
        let tag = format!("{gear}-PB");
        let mut props: BTreeMap<String, String> = BTreeMap::new();
        props.insert("STATUS".into(), "inferred".into());
        props.insert("BASIS".into(), rule.basis_for(&format!("{raceways} raceways into {gear}'s {side}, whose window holds {holds}")));
        props.insert("FEEDS".into(), gear.clone());
        props.insert("SIZE".into(), format!("{w:.0}\" x {:.0}\" x 6\"", height_ft * 12.0));
        props.insert("DESIGN".into(), format!("{raceways} raceways straight into the panel's {side} window ({holds} fit)"));
        let mut sources = BTreeMap::new();
        sources.insert("position".to_string(), format!("on {gear}'s {side} (trade practice)"));
        sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
            tag: tag.clone(),
            kind: "pull_box".into(),
            level: g.level.clone(),
            min: [cx - hw, cy - hd],
            max: [cx + hw, cy + hd],
            bottom_ft: bottom,
            height_ft,
            systems: vec!["E-BRANCH".into()],
            title: format!("Pull box (inferred: {})", rule.id),
            properties: props,
            sources,
            confidence: 0.5,
            ..Default::default()
        });
        new_equipment.insert(tag.to_ascii_uppercase());
        settled += n;
    }
    if new_equipment.is_empty() || build_new_mep(s, sp, Vec::new(), &new_equipment).is_err() {
        return 0;
    }
    settled
}

/// The sheet numbers of the generated underground plans, by trade.
pub(super) const UNDERGROUND_SHEETS: [(&str, &str, &str); 2] =
    [("E", "E-UG", "ELECTRICAL UNDERGROUND PLAN (GENERATED)"), ("P", "P-UG", "PLUMBING UNDERGROUND PLAN (GENERATED)")];
/// RFIs the underground proposals add, at most.
pub(super) const MAX_UG_RFIS: usize = 60;

/// Each site plan laid by its site whose building outline is stale, asked: what the sheet's
/// outline says against the building's walls and the civil sheets' site lines, and the placement
/// kept (the site's). Returns each item's line.
pub(super) fn stale_outline_rfis(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    slab: &str,
    stale: &[(String, super::sitework::Fit)],
    upf: f64,
) -> Vec<String> {
    let mut out = Vec::new();
    for (sheet, fit) in stale.iter().take(MAX_SITE_RFIS) {
        let Some(c) = fit.site.as_ref() else { continue };
        let off = c.outline_off_in.unwrap_or(0.0);
        // Where the outline strays most from the footprint's edge.
        let fp = super::ugplan::slab_box(sp, slab);
        let edge_d = |p: [f64; 2]| fp.map_or(0.0, |b| super::sitework::dist(p, super::ugplan::nearest_edge(b, p).0));
        let worst = fit.outline.iter().copied().max_by(|a, b| edge_d(*a).total_cmp(&edge_d(*b)));
        let ob = super::sitework::bbox_of(&fit.outline);
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in sheet.to_ascii_uppercase().bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-SO{:08x}", h as u32);
        let refs = c.refs.join(", ");
        let shift = c
            .outline_reg
            .as_ref()
            .map(|o| {
                fit.sheet_outline.iter().map(|p| super::sitework::dist(o.to_project(*p), fit.reg.to_project(*p))).fold(0.0, f64::max) / upf * 12.0
            })
            .unwrap_or(0.0);
        let issue = format!(
            "{sheet} prints a building outline up to {off:.0} in off the building's walls, while the site lines it shares with {refs} ({} lines, {:.0} ft) agree with them within {:.1} in: its outline is an older footprint than the building's.",
            c.features, c.matched_ft, c.residual_in
        );
        let assumed = format!(
            "The site work on {sheet} is placed by its site lines (as {refs} lay it); its outline is not used. Laid by the outline alone ({}), it would stand up to {shift:.0} in away.",
            c.outline_method
        );
        let mut rfi = cadaddy_walk3d::Rfi::new(
            cadaddy_walk3d::RfiKind::Conflict,
            slab,
            worst.unwrap_or([0.0, 0.0]),
            format!("site plan {sheet}: building outline"),
            issue,
            assumed,
        );
        rfi.id = id.clone();
        rfi.topic = "site: building outline".into();
        rfi.extent = Some([[ob[0], ob[1]], [ob[2], ob[3]]]).filter(|e| e.iter().flatten().all(|v| v.is_finite()));
        rfi.sheets = std::iter::once(sheet.clone()).chain(c.refs.iter().cloned()).chain(std::iter::once(fit.reg.reference.clone())).collect();
        rfi.sides = vec![
            cadaddy_walk3d::RfiSide { document: sheet.clone(), says: format!("its building outline, up to {off:.0} in off the building's walls") },
            cadaddy_walk3d::RfiSide { document: refs.clone(), says: format!("the site lines {sheet} shares, within {:.1} in", c.residual_in) },
            cadaddy_walk3d::RfiSide { document: fit.reg.reference.clone(), says: "the building's walls".into() },
        ];
        rfi.proposed = Some(format!("Reissue {sheet} on the current building footprint; the site work stays where its site lines put it"));
        let line = format!(
            "{id}: {sheet} outline {off:.0} in off the walls, site lines within {:.1} in of {refs}; outline alone up to {shift:.0} in away",
            c.residual_in
        );
        let room = sp.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS;
        match sp.rfis.iter_mut().find(|r| r.id == id) {
            Some(old) => *old = rfi,
            None if room => sp.rfis.push(rfi),
            None => continue,
        }
        out.push(line);
    }
    out
}

/// The trades' plans of the site built (Q6358): each site plan an electrical or MEP set issues (or,
/// when the set has none, a site sheet carrying a trade's content), laid onto the slab level by
/// the building outline it draws; its pole lights on their poles and bases, its site equipment
/// where it is drawn (the gear step's transformer moved there), the runs drawn or called between
/// them, buried, and each site circuit's home run. The panel schedules' site loads no site plan
/// carries are asked about. A rerun replaces what an earlier one built.
/// The pole lights a sheet's labels mark (`labels`: label → heads), at its heads
/// ([`super::sitework::photometric_poles`]; `upf` the sheet's units a foot), none in its luminaire
/// table (the table's own sample symbols).
pub(super) fn pole_lights_drawn(
    page: &cadaddy_doc::Drawing,
    number: &str,
    area: [f64; 4],
    labels: &BTreeMap<String, usize>,
    upf: f64,
) -> Vec<super::sitework::Light> {
    let texts = cadaddy_mepfix::sheet_facts::texts(page);
    let tables: Vec<[f64; 4]> = luminaire_schedules(&texts, || super::gridtable::segments(page), number, true).iter().map(|t| t.extent).collect();
    let in_table =
        |p: [f64; 2]| tables.iter().any(|t| p[0] >= t[0].min(t[2]) && p[0] <= t[0].max(t[2]) && p[1] >= t[1].min(t[3]) && p[1] <= t[1].max(t[3]));
    super::sitework::photometric_poles(page, area, labels, upf, &in_table)
}

/// Photometric plans of the site read for their pole lights, at most.
pub(super) const MAX_PHOTOMETRIC_SHEETS: usize = 4;
/// A page scaled to its printed scale by at most this (1" = 100' in inches is 1,200).
pub(super) const MAX_PAGE_FACTOR: f64 = 100_000.0;

/// The photometric plans of the site (Q6787): each sheet a luminaire table labelling site pole
/// lights was read from (`sp.mep.pole_lights`' sources) that is none of the site sheets read
/// (`done`, upper case), read again off its file, scaled from paper size to its printed scale (its
/// scale note) and laid on the slab level by the building it draws (the civil sheets' site lines,
/// `site_refs`). Only the pole
/// lights its labels mark are taken: the table's own sample symbols left out, its other linework
/// the site's base drawing (no runs, no equipment). Not laid on the building: its labels are not
/// used, and said so (`lines`).
pub(super) fn photometric_site_reads(
    job: &GuidedJob,
    sp: &cadaddy_walk3d::BuildingSpec,
    slab: &str,
    lum_types: &BTreeSet<String>,
    done: &BTreeSet<String>,
    site_refs: &[super::sitereg::SiteRef],
    lines: &mut Vec<String>,
) -> Vec<(String, super::sitework::SiteRead, super::sitework::Fit)> {
    use super::sitework;
    let labels: BTreeMap<String, usize> =
        sp.mep.pole_lights.iter().filter(|p| !p.label.is_empty()).map(|p| (p.label.clone(), usize::try_from(p.heads).unwrap_or(1))).collect();
    let sources: BTreeSet<String> = sp
        .mep
        .pole_lights
        .iter()
        .filter_map(|p| p.source.split_whitespace().next())
        .map(|n| n.trim().to_ascii_uppercase())
        .filter(|n| !n.is_empty() && !done.contains(n))
        .collect();
    if sources.is_empty() || labels.is_empty() {
        return Vec::new();
    }
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let pages = pages_where(job, &|number, _, _, _| sources.contains(&number.trim().to_ascii_uppercase()));
    let mut out = Vec::new();
    for (number, mut page) in pages.into_iter().take(MAX_PHOTOMETRIC_SHEETS) {
        // Read at its printed scale (its scale note): its building outline is then laid by its
        // size, its site lines by the civil sheets'. The page comes in at paper size.
        let printed = cadaddy_mepfix::sheet_facts::sheet_plan_print_scale(&page)
            .map(|(k, _)| (k, "its plan view's scale note".to_string()))
            .or_else(|| cadaddy_mepfix::sheet_reader::scale_note(&page).map(|(t, k)| (k, format!("its scale note {t}"))));
        let per_foot = printed.as_ref().map(|(k, _)| k * super::perceive::units_per_inch(&page)).filter(|u| u.is_finite() && *u > 0.0);
        let Some((per_foot, how)) = per_foot.zip(printed.map(|(_, how)| how)) else {
            lines.push(format!("{number} (photometric plan): no scale note to read it at its printed scale: its pole light labels are not used"));
            continue;
        };
        let factor = upf / per_foot;
        if !(factor.is_finite() && factor > 1.0 && factor <= MAX_PAGE_FACTOR) {
            continue;
        }
        let m = cadaddy_geom::Mat3::scale(factor, factor);
        for h in page.model.handles() {
            let _ = page.modify_entity(h, |e| e.kind.transform(&m));
        }
        let b = page.extents(&cadaddy_doc::Space::Model);
        if b.is_empty() {
            continue;
        }
        let area = [b.min.x, b.min.y, b.max.x, b.max.y];
        let imported = SheetScale { sheet: number.clone(), kind: String::new(), scale: factor, source: how, plan_scale: None, paper: None };
        let (mut read, fit) = sitework::read_laid(&number, &page, area, lum_types, sp, slab, Some(&imported), site_refs);
        // Its pole lights where its labels mark their heads.
        read.lights = pole_lights_drawn(&page, &number, area, &labels, upf);
        read.equipment.clear();
        read.tags.clear();
        read.notes.clear();
        read.segs.clear();
        if !fit.fitted() {
            lines.push(format!("{number} (photometric plan): not laid on the building ({}): its pole light labels are not used", fit.why));
            continue;
        }
        if read.lights.is_empty() {
            lines.push(format!("{number} (photometric plan, {}): no pole light its table labels is drawn on it", fit.method));
            continue;
        }
        lines.push(format!("{number} (photometric plan, {}; {}): {} pole light(s) labelled", fit.method, fit.why, read.lights.len()));
        out.push((number, read, fit));
    }
    out
}

pub(crate) fn site_work_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) -> crate::Result<()> {
    use super::sitework;
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let Some(slab) = super::ugplan::slab_level(&sp) else { return Ok(()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let rules = sitework::rules();
    // The luminaire types the set's fixture schedule lists (a number alone is no type), and the
    // labels its luminaire tables give its site pole lights (`SA 2@180`, Q6787).
    let mut lum_types: BTreeSet<String> = sp
        .mep
        .fixture_schedule
        .iter()
        .map(|f| f.tag.clone())
        .chain(job.luminaire_types.iter().cloned())
        .map(|t| super::lightsched::type_of(&t))
        .filter(|t| !t.is_empty() && t.len() <= 8 && t.chars().any(|c| c.is_ascii_alphabetic()))
        .collect();
    lum_types.extend(sp.mep.pole_lights.iter().map(|p| p.label.clone()).filter(|l| !l.is_empty()));
    // The site sheets: a trade's by its number or title; when the set has none, a site sheet its
    // content makes a trade's.
    let refs = job_sheet_refs(job);
    // A job classified before site work (a checkpoint's): its trade site plans by their number
    // and title, as the import marks them now.
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let title_of = |n: &str| {
        classified
            .iter()
            .find(|c| c.get("number").and_then(Value::as_str).is_some_and(|x| x.split('/').next().unwrap_or(x).trim().eq_ignore_ascii_case(n)))
            .and_then(|c| c.get("title").and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    // An existing-conditions or demolition site plan (its sheet's or view's title) draws what is
    // there already: no new site work is read off it (Q6710).
    let existing_plan =
        |r: &SheetRegion| sitework::existing_sheet(&title_of(&r.number)) || r.view.as_ref().is_some_and(|v| sitework::existing_sheet(&v.title));
    let mut existing_plans: Vec<String> = Vec::new();
    for r in job.sheet_regions.iter_mut() {
        if r.not_built == "site/civil" && sitework::trade_site_sheet(&r.discipline, &title_of(&r.number)) && !existing_plan(r) {
            r.not_built = sitework::SITE_WORK.to_string();
            r.level = sitework::SITE_LEVEL.to_string();
        }
    }
    let mut picked: Vec<usize> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (i, r) in job.sheet_regions.iter().enumerate() {
        if matches!(r.not_built.as_str(), sitework::SITE_WORK | "site/civil") && existing_plan(r) {
            if !existing_plans.contains(&r.number) {
                existing_plans.push(r.number.clone());
            }
            continue;
        }
        if r.not_built == sitework::SITE_WORK && seen.insert(r.number.to_ascii_uppercase()) {
            picked.push(i);
        }
    }
    let mut promoted: Vec<String> = Vec::new();
    if picked.is_empty() {
        let d = s.doc()?;
        for (i, r) in job.sheet_regions.iter().enumerate() {
            if r.not_built != "site/civil"
                || seen.contains(&r.number.to_ascii_uppercase())
                || picked.len() >= rules.max_sheets.max(1)
                || existing_plan(r)
            {
                continue;
            }
            let Some(sh) = refs.get(i) else { continue };
            let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            let area = r.area.unwrap_or(r.rect);
            let texts: Vec<cadaddy_mepfix::sheet_facts::TextItem> = cadaddy_mepfix::sheet_facts::texts_with_tags(&page)
                .into_iter()
                .filter(|t| {
                    t.at.x >= area[0].min(area[2])
                        && t.at.x <= area[0].max(area[2])
                        && t.at.y >= area[1].min(area[3])
                        && t.at.y <= area[1].max(area[3])
                })
                .collect();
            if let Some(why) = sitework::trade_content(&texts, &lum_types) {
                seen.insert(r.number.to_ascii_uppercase());
                picked.push(i);
                promoted.push(format!("{}: {why}", r.number));
            }
        }
        for i in &picked {
            if let Some(r) = job.sheet_regions.get_mut(*i) {
                r.not_built = sitework::SITE_WORK.to_string();
                r.level = sitework::SITE_LEVEL.to_string();
            }
        }
    }
    // What an earlier pass built goes (the spec's and the model's).
    let forgot = sitework::forget(&mut sp);
    {
        let d = s.doc_mut()?;
        let stale: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).is_some() && cadaddy_doc::props::read(&e.common.xdata).get(sitework::MARK).is_some())
            .map(|e| e.handle)
            .collect();
        for h in stale {
            d.model.remove(h);
        }
    }
    // The civil sheets, each read once and laid on the slab level by the building it draws: their
    // site lines (mains, property lines, curbs) lay the trades' site plans (Q6785), and their
    // services are built below (Q6597).
    let texts_in = |page: &cadaddy_doc::Drawing, area: [f64; 4]| -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
        cadaddy_mepfix::sheet_facts::texts_with_tags(page)
            .into_iter()
            .filter(|t| {
                t.at.x >= area[0].min(area[2]) && t.at.x <= area[0].max(area[2]) && t.at.y >= area[1].min(area[3]) && t.at.y <= area[1].max(area[3])
            })
            .collect()
    };
    type CivilRead = (sitework::SiteRead, Vec<cadaddy_mepfix::sheet_facts::TextItem>, sitework::Fit);
    let mut civil_read: BTreeMap<usize, CivilRead> = BTreeMap::new();
    let mut civil_lines: Vec<String> = Vec::new();
    let mut site_refs: Vec<super::sitereg::SiteRef> = Vec::new();
    site_civil_read(s, job, &mut sp, &texts_in, &mut civil_lines, &mut civil_read, &lum_types, &picked, &refs, &mut site_refs, &slab, upf)?;
    let mut seq = sitework::Seq::default();
    let mut all = sitework::Built::default();
    let mut lines: Vec<String> = Vec::new();
    let mut unfitted: Vec<String> = Vec::new();
    let mut stale_outlines: Vec<(String, sitework::Fit)> = Vec::new();
    let mut reads: Vec<(String, sitework::SiteRead, sitework::Fit)> = Vec::new();
    let pole_labels: BTreeMap<String, usize> =
        sp.mep.pole_lights.iter().filter(|p| !p.label.is_empty()).map(|p| (p.label.clone(), usize::try_from(p.heads).unwrap_or(1))).collect();
    let pole_sources: BTreeSet<String> =
        sp.mep.pole_lights.iter().filter_map(|p| p.source.split_whitespace().next()).map(|n| n.trim().to_ascii_uppercase()).collect();
    site_sheets_read(
        s,
        job,
        &mut sp,
        &texts_in,
        &title_of,
        &mut lines,
        &lum_types,
        &picked,
        &pole_labels,
        &pole_sources,
        &mut reads,
        &refs,
        rules,
        &site_refs,
        &slab,
    )?;
    // A sheet that is a photometric plan whole beside another sheet's site plan: laid onto that
    // site plan by the poles both draw, its poles that site plan's (fix-site-poles-followup).
    let mut merged: BTreeSet<usize> = BTreeSet::new();
    for j in 0..reads.len() {
        let Some((number, photo, _)) = reads.get(j).filter(|(_, x, _)| x.photometric_view).map(|(n, x, f)| (n.clone(), x.clone(), f.clone())) else {
            continue;
        };
        let Some(i) = reads.iter().position(|(n, x, _)| !x.photometric_view && !n.eq_ignore_ascii_case(&number)) else { continue };
        let Some((site_number, site_read, _)) = reads.get_mut(i) else { continue };
        if let Some((shift, matched, added)) = sitework::merge_view(site_read, &photo, &number) {
            lines.push(format!(
                "{number} (photometric plan): laid on {site_number}'s site plan by the poles both draw (moved {:.0} ft, {:.0} ft): {matched} pole(s) the same, {added} only it draws added ({})",
                shift[0] / site_read.upf.max(1e-9),
                shift[1] / site_read.upf.max(1e-9),
                rules.views_source
            ));
            merged.insert(j);
        }
    }
    let reads: Vec<(String, sitework::SiteRead, sitework::Fit)> =
        reads.into_iter().enumerate().filter(|(j, _)| !merged.contains(j)).map(|(_, x)| x).collect();
    // The photometric plans of the site (Q6787): the sheet of a luminaire table labelling its
    // pole lights, read for where it labels them. A site plan's pole there is that pole light (its
    // type, heads and heights); one no site plan draws is built where the photometric plan puts it.
    let site_numbers: BTreeSet<String> = reads.iter().map(|(n, ..)| n.to_ascii_uppercase()).collect();
    let photometric = photometric_site_reads(job, &sp, &slab, &lum_types, &site_numbers, &site_refs, &mut lines);
    let mut spots: Vec<([f64; 2], String, String)> = Vec::new();
    for (number, read, fit) in &photometric {
        seq.photometric.insert(number.clone());
        for l in read.lights.iter().filter(|l| !l.existing && !l.mark.is_empty()).take(sitework::MAX_ITEMS) {
            spots.push((fit.to_model(l.at), l.mark.clone(), number.clone()));
        }
    }
    seq.assigned = sitework::assign_labels(&sp, &reads, &spots);
    seq.claimed = seq.assigned.values().filter_map(|(.., si)| spots.get(*si).map(|x| x.0)).collect();
    site_built(&mut sp, &mut all, &mut lines, &photometric, &reads, &mut seq, &slab, &mut stale_outlines, &mut unfitted, upf)?;
    // The site loads the panel schedules name that no site plan carries: each out of its panel to
    // the site, proposed (Q6348: generated where the documents draw no route; where the load
    // stands is still asked).
    let carried: BTreeSet<String> = all.circuits.keys().map(|k| k.to_ascii_uppercase()).collect();
    let loads = sitework::site_loads(&sp, &carried);
    let (load_runs, load_lines) = sitework::proposed_site_loads(&sp, &slab, &loads);
    all.runs.extend(load_runs);
    // Each buried circuit's conductors and raceway by them, its tag in the spec (Q6348).
    let minimum = super::ugcircuit::spec_minimum(s.doc()?);
    let sized = super::ugcircuit::assign(&mut sp, &mut all.runs, minimum);
    // Into the spec.
    let new_tags: BTreeSet<String> =
        all.equipment.iter().map(|e| e.tag.to_ascii_uppercase()).chain(all.moved.iter().map(|m| m.0.to_ascii_uppercase())).collect();
    for (tag, lo, hi, why) in &all.moved {
        if let Some(e) = sp.mep.equipment.iter_mut().find(|e| e.tag.eq_ignore_ascii_case(tag)) {
            let was = e.sources.get("position").cloned().unwrap_or_default();
            e.min = *lo;
            e.max = *hi;
            e.sources.insert("position".into(), format!("drawn: {why}"));
            e.sources.insert("status".into(), "drawn".into());
            e.properties.insert("PLACEMENT".into(), format!("drawn: {why}"));
            if !was.is_empty() {
                e.properties.insert("RULE PLACEMENT".into(), was);
            }
        }
    }
    sp.tags.extend(all.tags.iter().cloned());
    sp.mep.equipment.extend(all.equipment.iter().cloned());
    sp.concrete.elements.extend(all.concrete.iter().cloned());
    sp.concrete.pads.extend(all.pads.iter().cloned());
    if !all.runs.is_empty() && !sp.mep.systems.iter().any(|y| y.name.eq_ignore_ascii_case(super::ugplan::E_UG)) {
        sp.mep.systems.push(cadaddy_walk3d::MepSystem {
            name: super::ugplan::E_UG.into(),
            layer: super::ugplan::E_UG.into(),
            kind: cadaddy_walk3d::MepKind::Conduit,
            size_in: [1.0, 0.0],
            bottom_ft: -2.0,
            show: true,
            duct_type: None,
            color_index: 1,
        });
    }
    // The site loads the panel schedules name that no site plan carries: the breakers' review
    // item for each row asks where it is (its feed runs underground once it is located).
    let asked: Vec<String> = loads.iter().take(MAX_SITE_RFIS).map(|l| format!("{}-{} {}", l.panel, l.number, l.description)).collect();
    // A site plan whose building outline is an older footprint than the building's (its site
    // lines agree with the civil sheets, its outline doesn't with the walls): asked, the site's
    // placement kept (Q6785).
    let stale_asked = stale_outline_rfis(&mut sp, &slab, &stale_outlines, upf);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    // Built: the luminaires, then the concrete and the gear and runs, moved as the build moved
    // the slab level to stack it; each element marked as site work. Only this step's own
    // devices (Q6439): the building's were corrected on the model just before (lights at their
    // RCP spots, boxes at their ceilings, keynotes' boxes raised), not in the spec, and a whole
    // rebuild would put them back where the plans read them while the report kept the moves.
    if !all.tags.is_empty() || forgot > 0 {
        let mine = |t: &cadaddy_walk3d::tags::ElementTag| t.fields.contains_key(sitework::MARK);
        super::propfill::rebuild_devices_where(s, "bim_build", Some(&mine))?;
    }
    let before: BTreeSet<cadaddy_doc::Handle> = s.doc()?.model.handles().into_iter().collect();
    site_tags_into_spec(s, &mut sp, &all, &new_tags, &slab)?;
    // The civil utility plans' services into the building (Q6597): each site/civil sheet that
    // labels a water, fire, sewer or gas service, laid on the slab level by the building it
    // draws; the services carried to the wall, joined to the building's entries and split at the
    // point of connection. The sheet labelling the most first: a line two sheets draw is built once.
    let mut civil_runs: Vec<cadaddy_walk3d::MepRun> = Vec::new();
    let mut civil_findings: Vec<String> = Vec::new();
    let mut civil_feet: BTreeMap<String, f64> = BTreeMap::new();
    site_civil_built(job, &mut sp, &mut civil_feet, &mut civil_findings, &mut civil_lines, &civil_read, &mut civil_runs, &slab, upf)?;
    super::civilsvc::systems(&mut sp, &civil_runs);
    let mut runs = all.runs.clone();
    runs.extend(civil_runs.iter().cloned());
    if !runs.is_empty() || !new_tags.is_empty() {
        let _ = build_new_mep(s, sp, runs, &new_tags)?;
    }
    {
        let d = s.doc_mut()?;
        let fresh: Vec<cadaddy_doc::Handle> = d.model.handles().into_iter().filter(|h| !before.contains(h)).collect();
        for h in fresh {
            let _ = d.modify_entity(h, |e| {
                let mut store = cadaddy_doc::props::read(&e.common.xdata);
                store.set(sitework::MARK, cadaddy_doc::props::Prop::new("site plan", cadaddy_doc::props::Source::computed()));
                e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &store).into();
            });
        }
    }
    s.touch();
    site_findings(
        &lines,
        &promoted,
        &unfitted,
        job,
        &all,
        &asked,
        &stale_asked,
        &civil_lines,
        &civil_findings,
        result,
        &existing_plans,
        &load_lines,
        &sized,
        rules,
        &civil_runs,
        &civil_feet,
    )?;
    Ok(())
}

/// The site work's lines, findings (unfitted sheets, the built objects', the stale outlines', the civil runs') and its result (a step of [`site_work_step`]).
fn site_findings(
    lines: &[String],
    promoted: &[String],
    unfitted: &[String],
    job: &mut GuidedJob,
    all: &crate::cmd::sitework::Built,
    asked: &[String],
    stale_asked: &[String],
    civil_lines: &[String],
    civil_findings: &[String],
    result: &mut Value,
    existing_plans: &[String],
    load_lines: &[String],
    sized: &[Value],
    rules: &crate::cmd::sitework::Rules,
    civil_runs: &[cadaddy_walk3d::MepRun],
    civil_feet: &BTreeMap<String, f64>,
) -> Result<()> {
    // Said: what was built, how each sheet was placed, what is asked.
    for l in lines {
        progress_line(&format!("  site work: {l}"));
    }
    if !promoted.is_empty() {
        progress_line(&format!("  site work: site sheets that are a trade's by their content: {}", promoted.join("; ")));
    }
    if !unfitted.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} site plan(s) not laid on the building by its outline", unfitted.len()),
            &unfitted.join("; "),
            3,
            vec!["Check where the site work stands against the building; give the site plan's scale or the building's outline".into()],
            None,
            false,
        );
    }
    if !all.findings.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("Site work: {} item(s) to check", all.findings.len()),
            &all.findings.iter().take(20).cloned().collect::<Vec<_>>().join("; "),
            2,
            vec!["review.list {}".into()],
            None,
            false,
        );
    }
    if !asked.is_empty() {
        progress_line(&format!("  site work: site loads no site plan carries (the breakers' review asks where each is): {}", asked.join("; ")));
    }
    if !stale_asked.is_empty() {
        progress_line(&format!("  site work: site plans laid by their site, their building outlines stale (asked): {}", stale_asked.join("; ")));
        job.add_finding(
            StageName::BimBuild,
            &format!("{} site plan(s) print an older building outline", stale_asked.len()),
            &stale_asked.join("; "),
            2,
            vec!["review.list {}".into()],
            None,
            false,
        );
    }
    for l in civil_lines {
        progress_line(&format!("  site services: {l}"));
    }
    if !civil_findings.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("Site services: {} item(s) to check", civil_findings.len()),
            &civil_findings.iter().take(20).cloned().collect::<Vec<_>>().join("; "),
            2,
            vec!["review.list {}".into()],
            None,
            false,
        );
    }
    result["site_work"] = json!({
        "sheets": lines,
        "promoted": promoted,
        "unfitted": unfitted,
        "luminaires": all.tags.len(),
        "poles": all.equipment.iter().filter(|e| e.kind == "pole").count(),
        "existing_plans": existing_plans,
        "existing_left_out": all.existing,
        "on_building_by_mount": all.lights_mounted_on_building,
        "equipment": all.equipment.iter().filter(|e| e.kind != "pole").count(),
        "moved": all.moved.iter().map(|m| m.0.clone()).collect::<Vec<_>>(),
        "runs": all.runs.iter().filter(|r| r.points.len() >= 2).count(),
        "stub_ups": all.runs.iter().filter(|r| r.top_ft.is_some()).count(),
        "circuits": all.circuits,
        "site_loads_asked": asked,
        "stale_outlines": stale_asked,
        "site_loads_proposed": load_lines,
        "buried_circuits": sized,
        "findings": all.findings,
        "basis": [rules.trade_source.clone(), rules.register.source.clone(), rules.line_source.clone()],
        "civil_services": {
            "sheets": civil_lines,
            "runs": civil_runs.len(),
            "feet": civil_feet,
            "findings": civil_findings,
            "basis": [super::civilsvc::rules().line_source.clone(), super::civilsvc::rules().scope_source.clone()],
        },
    });
    Ok(())
}

/// The civil sheets read for the site's utilities, each fitted onto the site plan (a step of
/// [`site_work_step`]).
fn site_civil_read(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    texts_in: &dyn Fn(&cadaddy_doc::Drawing, [f64; 4]) -> Vec<cadaddy_mepfix::sheet_facts::TextItem>,
    civil_lines: &mut Vec<String>,
    civil_read: &mut BTreeMap<usize, (super::sitework::SiteRead, Vec<cadaddy_mepfix::sheet_facts::TextItem>, super::sitework::Fit)>,
    lum_types: &BTreeSet<String>,
    picked: &[usize],
    refs: &[super::printmep::SheetRef],
    site_refs: &mut Vec<super::sitereg::SiteRef>,
    slab: &str,
    upf: f64,
) -> Result<()> {
    {
        let d = s.doc()?;
        let mut civil_seen: BTreeSet<String> = BTreeSet::new();
        for (i, r) in job.sheet_regions.iter().enumerate() {
            if r.not_built != "site/civil" || picked.contains(&i) || !civil_seen.insert(r.number.to_ascii_uppercase()) {
                continue;
            }
            if civil_read.len() >= MAX_CIVIL_SHEETS_READ {
                break;
            }
            let Some(sh) = refs.get(i) else { continue };
            let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            let area = r.area.unwrap_or(r.rect);
            let texts = texts_in(&page, area);
            // Read whole only when a trade's site plan may be laid by it, or it labels services.
            let services = super::civilsvc::is_utility_plan(&texts);
            if picked.is_empty() && services == 0 {
                civil_lines.push(format!("{}: {services} service label(s)", r.number));
                continue;
            }
            let sheet_real = job
                .sheet_scales
                .iter()
                .find(|x| x.sheet.split('/').next().unwrap_or(&x.sheet).trim().eq_ignore_ascii_case(&r.number))
                .is_some_and(|x| x.scale > 1.0);
            let read = sitework::read(&r.number, &page, area, &lum_types, upf);
            let fit = sitework::register(&read, &sp, &slab, sheet_real);
            // A building outline drawn in pieces (no closed line its size): by its linework.
            let fit = if fit.fitted() { fit } else { super::civilsvc::register_by_linework(&read, &texts, &sp, &slab, sheet_real).unwrap_or(fit) };
            if site_refs.len() < super::sitereg::rules().max_ref_sheets.max(1)
                && let Some(x) = super::sitereg::site_ref(&read, &fit, &sp, &slab)
            {
                site_refs.push(x);
            }
            civil_read.insert(i, (read, texts, fit));
        }
    }
    Ok(())
}

/// Each site sheet's poles, luminaires and runs read and fitted, with their labels and sources (a
/// step of [`site_work_step`]).
fn site_sheets_read(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    texts_in: &dyn Fn(&cadaddy_doc::Drawing, [f64; 4]) -> Vec<cadaddy_mepfix::sheet_facts::TextItem>,
    title_of: &dyn Fn(&str) -> String,
    lines: &mut Vec<String>,
    lum_types: &BTreeSet<String>,
    picked: &[usize],
    pole_labels: &BTreeMap<String, usize>,
    pole_sources: &BTreeSet<String>,
    reads: &mut Vec<(String, super::sitework::SiteRead, super::sitework::Fit)>,
    refs: &[super::printmep::SheetRef],
    rules: &'static super::sitework::Rules,
    site_refs: &[super::sitereg::SiteRef],
    slab: &str,
) -> Result<()> {
    {
        let d = s.doc()?;
        for i in picked.iter().take(rules.max_sheets.max(1)) {
            let (Some(r), Some(sh)) = (job.sheet_regions.get(*i), refs.get(*i)) else { continue };
            let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            let area = r.area.unwrap_or(r.rect);
            let imported = job.sheet_scales.iter().find(|x| x.sheet.split('/').next().unwrap_or(&x.sheet).trim().eq_ignore_ascii_case(&r.number));
            // A sheet printing its site plan beside its photometric plan: each view read and laid
            // by itself, the site plan first (fix-site-poles-followup); else the sheet whole.
            let views = sitework::site_views(&page, area, &lum_types);
            // A sheet that is a photometric plan whole (its title, or its views' titles all name
            // one): laid on another sheet's site plan below.
            let sheet_photometric = sitework::photometric_title(&title_of(&r.number)) || {
                let texts = texts_in(&page, area);
                let titled: Vec<String> =
                    cadaddy_mepfix::sheet_facts::view_titles(&page, &texts).into_iter().filter(|v| v.region.is_some()).map(|v| v.title).collect();
                !titled.is_empty() && titled.iter().all(|t| sitework::photometric_title(t))
            };
            let areas: Vec<([f64; 4], bool)> = if views.is_empty() { vec![(area, sheet_photometric)] } else { views };
            let first = reads.len();
            let has_site_view = areas.iter().any(|(_, p)| !*p);
            for (view_area, photometric_view) in areas {
                let (mut read, fit) = sitework::read_laid(&r.number, &page, view_area, &lum_types, &sp, &slab, imported, &site_refs);
                read.photometric_view = photometric_view;
                // A photometric plan beside the site plan: laid onto the site plan's view by the
                // poles both draw, its poles that site plan's (else laid by itself below).
                if photometric_view
                    && has_site_view
                    && let Some((_, site_read, _)) = reads.get_mut(first)
                    && let Some((shift, matched, added)) = sitework::merge_view(site_read, &read, &format!("{} photometric view", r.number))
                {
                    lines.push(format!(
                        "{}: its photometric view laid on its site plan view by the poles both draw (moved {:.0} ft, {:.0} ft): {matched} pole(s) the same, {added} only it draws added ({})",
                        r.number,
                        shift[0] / read.upf.max(1e-9),
                        shift[1] / read.upf.max(1e-9),
                        rules.views_source
                    ));
                    continue;
                }
                // A site plan that is a luminaire table's photometric plan: its pole lights at the
                // heads its labels mark (Q6787).
                if pole_sources.contains(&r.number.split('/').next().unwrap_or(&r.number).trim().to_ascii_uppercase()) {
                    let drawn = pole_lights_drawn(&page, &r.number, view_area, &pole_labels, read.upf);
                    if !drawn.is_empty() {
                        read.lights.retain(|l| !pole_labels.contains_key(&l.mark));
                        read.lights.extend(drawn);
                    }
                }
                reads.push((r.number.clone(), read, fit));
            }
            // A type whose tags on this sheet print one mounting height (`S1 @ 25'`) has it on the
            // tags that print none (the site plan's beside the photometric plan's).
            let mut heights: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
            for (_, read, _) in reads.iter().skip(first) {
                for l in read.lights.iter().filter(|l| !l.mark.is_empty()) {
                    if let Some(m) = l.mount_ft {
                        heights.entry(l.mark.clone()).or_default().insert((m * 12.0).round() as i64);
                    }
                }
            }
            for (_, read, _) in reads.iter_mut().skip(first) {
                for l in read.lights.iter_mut().filter(|l| l.mount_ft.is_none()) {
                    if let Some([inches]) = heights.get(&l.mark).map(|s| s.iter().copied().collect::<Vec<_>>()).as_deref() {
                        l.mount_ft = Some(*inches as f64 / 12.0);
                        l.mount_from = Some(format!("{}'s tags of type {}", r.number, l.mark));
                    }
                }
            }
        }
    }
    Ok(())
}

/// The site reads built: poles, bases, luminaires, runs, the photometric copies and the stale
/// outlines (a step of [`site_work_step`]).
fn site_built(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    all: &mut super::sitework::Built,
    lines: &mut Vec<String>,
    photometric: &[(String, super::sitework::SiteRead, super::sitework::Fit)],
    reads: &Vec<(String, super::sitework::SiteRead, super::sitework::Fit)>,
    seq: &mut super::sitework::Seq,
    slab: &str,
    stale_outlines: &mut Vec<(String, super::sitework::Fit)>,
    unfitted: &mut Vec<String>,
    upf: f64,
) -> Result<()> {
    {
        for (number, read, fit) in reads.iter().chain(photometric.iter()) {
            let built = sitework::plan(&sp, read, fit, &slab, seq);
            if !fit.fitted() {
                unfitted.push(format!("{number}: {}", fit.why));
            }
            if fit.site.as_ref().is_some_and(|c| c.stale) {
                stale_outlines.push((number.clone(), fit.clone()));
            }
            let ug_ft: f64 = built
                .runs
                .iter()
                .filter(|x| x.points.len() >= 2)
                .map(|x| {
                    x.points
                        .windows(2)
                        .filter_map(|w| match w {
                            [a, b] => Some((a[0] - b[0]).hypot(a[1] - b[1])),
                            _ => None,
                        })
                        .sum::<f64>()
                })
                .sum::<f64>()
                / upf;
            lines.push(format!(
                "{} ({}): {} luminaire(s) ({} luminaire(s) and {} equipment on the building left to its plans, {} of the luminaires mounted on it), {} pole(s) and base(s) carrying {} head(s), {} existing left out, {} site equipment ({} moved to where it is drawn; {} box mark(s) read: {} box(es) built one per drawn symbol, {} at an outline no box symbol's size and {} with no symbol by them not built, {} in a legend or note), {} drawn run(s), {} called, {} inferred, {:.0} ft of buried conduit; circuits {:?}; sizes on the sheet {}",
                number,
                fit.method,
                built.tags.len(),
                built.lights_on_building,
                built.equipment_on_building,
                built.lights_mounted_on_building,
                built.poles,
                built.heads,
                built.existing,
                built.equipment.iter().filter(|e| e.kind != "pole").count() + built.moved.len(),
                built.moved.len(),
                read.boxes.read,
                read.boxes.built,
                read.boxes.refused,
                read.boxes.bare,
                read.boxes.legend,
                built.drawn_runs,
                built.called_runs,
                built.inferred_runs,
                ug_ft,
                built.circuits,
                read.feet
            ));
            all.tags.extend(built.tags);
            all.equipment.extend(built.equipment);
            all.moved.extend(built.moved);
            all.concrete.extend(built.concrete);
            all.pads.extend(built.pads);
            all.runs.extend(built.runs);
            for (k, v) in built.circuits {
                *all.circuits.entry(k).or_default() += v;
            }
            all.findings.extend(built.findings);
            all.existing += built.existing;
            all.lights_mounted_on_building += built.lights_mounted_on_building;
            all.heads += built.heads;
        }
    }
    Ok(())
}

/// The site's built objects into the spec by their tags (a step of [`site_work_step`]).
fn site_tags_into_spec(
    s: &mut Session,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    all: &super::sitework::Built,
    new_tags: &BTreeSet<String>,
    slab: &str,
) -> Result<()> {
    {
        let d = s.doc_mut()?;
        // The moved gear and its pad come down from where the gear step built them.
        let old: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| {
                super::bimlook::made_tag(e, "tag").is_some_and(|t| {
                    let t = t.trim().to_ascii_uppercase();
                    all.moved.iter().any(|m| m.0.eq_ignore_ascii_case(&t) || format!("PAD-{}", m.0).eq_ignore_ascii_case(&t))
                })
            })
            .map(|e| e.handle)
            .collect();
        for h in old {
            d.model.remove(h);
        }
        let mut part =
            cadaddy_walk3d::BuildingSpec { units_per_foot: sp.units_per_foot, levels: sp.levels.clone(), ..cadaddy_walk3d::BuildingSpec::default() };
        part.mep.equipment = sp.mep.equipment.iter().filter(|e| new_tags.contains(&e.tag.to_ascii_uppercase())).cloned().collect();
        part.concrete.elements = all.concrete.clone();
        part.concrete.pads = sp.concrete.pads.iter().filter(|p| new_tags.contains(&p.equipment.trim().to_ascii_uppercase())).cloned().collect();
        let top = d.model.iter().map(|e| e.handle.0).max().unwrap_or(0);
        if !part.concrete.elements.is_empty() || !part.concrete.pads.is_empty() {
            let _ = super::concrete::build(d, &part);
        }
        let made: Vec<cadaddy_doc::Handle> = d.model.iter().filter(|e| e.handle.0 > top).map(|e| e.handle).collect();
        let off = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .find(|e| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(&slab)))
            .map(|e| super::bspec::stacked_by(e))
            .unwrap_or(cadaddy_geom::Vec2::ZERO);
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            for h in made {
                let _ = d.modify_entity(h, |e| {
                    e.kind.transform(&m);
                    e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
                });
            }
        }
    }
    Ok(())
}

/// The civil utilities' runs built, their feet and findings (a step of [`site_work_step`]).
fn site_civil_built(
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    civil_feet: &mut BTreeMap<String, f64>,
    civil_findings: &mut Vec<String>,
    civil_lines: &mut Vec<String>,
    civil_read: &BTreeMap<usize, (super::sitework::SiteRead, Vec<cadaddy_mepfix::sheet_facts::TextItem>, super::sitework::Fit)>,
    civil_runs: &mut Vec<cadaddy_walk3d::MepRun>,
    slab: &str,
    upf: f64,
) -> Result<()> {
    {
        use super::civilsvc;
        let mut candidates: Vec<(usize, usize)> = Vec::new();
        for (i, (_, texts, _)) in civil_read {
            let Some(r) = job.sheet_regions.get(*i) else { continue };
            let n = civilsvc::is_utility_plan(texts);
            if n > 0 {
                candidates.push((n, *i));
            }
            civil_lines.push(format!("{}: {n} service label(s)", r.number));
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, i) in candidates.into_iter().take(civilsvc::rules().max_sheets.max(1)) {
            let (Some(r), Some((read, texts, fit))) = (job.sheet_regions.get(i), civil_read.get(&i)) else { continue };
            let built = civilsvc::runs(&sp, read, texts, fit, &slab);
            civil_lines.push(format!("{}: laid on {slab} by {} ({}); {} run(s)", r.number, fit.method, fit.why, built.runs.len()));
            // A line an earlier sheet built (the same service on two sheets) once.
            let earlier = civil_runs.len();
            for run in built.runs {
                if !civil_runs.iter().take(earlier).any(|x| civilsvc::same_service(x, &run, 2.0 * upf)) {
                    civil_runs.push(run);
                }
            }
            for (k, v) in built.feet {
                *civil_feet.entry(k).or_default() += v;
            }
            civil_lines.extend(built.lines);
            civil_findings.extend(built.findings);
        }
    }
    Ok(())
}

/// The buried runs outside the building laid to finished grade (Q6786): the site's grades read
/// off the civil and site sheets that print them (a grading plan's spot grades and contour
/// labels), each sheet laid on the model by its own fit, the printed finished floor their datum;
/// every buried run on the slab level re-laid at its cover below grade along the run, its stub-ups
/// carried down to it, and its model objects built again. No grade read: the runs stay as laid
/// from the floor, marked unsure, and the job says so.
pub(crate) fn grade_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) -> crate::Result<()> {
    use super::{civilsvc, sitegrade, sitework};
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let Some(slab) = super::ugplan::slab_level(&sp) else { return Ok(()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // Nothing buried on the slab level: nothing to lay.
    let buried = |r: &cadaddy_walk3d::MepRun| {
        r.level.eq_ignore_ascii_case(&slab) && (r.system.eq_ignore_ascii_case(super::ugplan::E_UG) || civilsvc::is_service_system(&r.system))
    };
    // Nor a site pole to stand on grade (Q6787).
    let poles = sp.mep.equipment.iter().any(|e| e.kind == "pole" && e.level.eq_ignore_ascii_case(&slab) && super::utilityxfmr::is_site(e));
    if !sp.mep.runs.iter().any(buried) && !poles {
        return Ok(());
    }
    let refs = job_sheet_refs(job);
    let texts_in = |page: &cadaddy_doc::Drawing, area: [f64; 4]| -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
        cadaddy_mepfix::sheet_facts::texts_with_tags(page)
            .into_iter()
            .filter(|t| {
                t.at.x >= area[0].min(area[2]) && t.at.x <= area[0].max(area[2]) && t.at.y >= area[1].min(area[3]) && t.at.y <= area[1].max(area[3])
            })
            .collect()
    };
    // Each civil or site sheet: its finished floor, and on a grading sheet its grades laid on the
    // model.
    let mut lines: Vec<String> = Vec::new();
    let mut floors: Vec<(String, f64, String)> = Vec::new();
    let mut graded: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>, sitework::Fit, Option<(f64, String)>)> = Vec::new();
    {
        let d = s.doc()?;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (i, r) in job.sheet_regions.iter().enumerate() {
            if !matches!(r.not_built.as_str(), sitework::SITE_WORK | "site/civil") || !seen.insert(r.number.to_ascii_uppercase()) {
                continue;
            }
            // An existing-conditions plan's grades are not the finished ones.
            if r.view.as_ref().is_some_and(|v| sitework::existing_sheet(&v.title)) {
                continue;
            }
            let Some(sh) = refs.get(i) else { continue };
            let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            let area = r.area.unwrap_or(r.rect);
            let texts = texts_in(&page, area);
            if let Some((v, t)) = civilsvc::finished_floor(&texts, &[]) {
                floors.push((r.number.clone(), v, t));
            }
            let words = sitegrade::grading_words(&texts);
            if words.is_empty() {
                continue;
            }
            let sheet_real = job
                .sheet_scales
                .iter()
                .find(|x| x.sheet.split('/').next().unwrap_or(&x.sheet).trim().eq_ignore_ascii_case(&r.number))
                .is_some_and(|x| x.scale > 1.0);
            let read = sitework::read(&r.number, &page, area, &BTreeSet::new(), upf);
            let fit = sitework::register(&read, &sp, &slab, sheet_real);
            let fit = if fit.fitted() { fit } else { civilsvc::register_by_linework(&read, &texts, &sp, &slab, sheet_real).unwrap_or(fit) };
            if !(fit.fitted() || fit.method == "building linework") {
                lines.push(format!(
                    "{}: grading words ({}) but not laid on the building ({}): its grades not used",
                    r.number,
                    words.join(", "),
                    fit.why
                ));
                continue;
            }
            let ff = civilsvc::finished_floor(&texts, &fit.sheet_outline);
            // The grades are read once the datum is known (below).
            graded.push((r.number.clone(), texts, fit, ff));
        }
    }
    // The datum: the grading sheet's own finished floor (the one by its building), else another
    // site sheet's.
    let mut pts: Vec<[f64; 3]> = Vec::new();
    let mut used: Vec<String> = Vec::new();
    let mut datum_text = String::new();
    for (number, texts, fit, ff) in &graded {
        let Some((datum, dt)) = ff.clone().or_else(|| floors.first().map(|(n, v, t)| (*v, format!("{t} ({n})")))) else {
            lines.push(format!("{number}: grades printed but no finished floor on any site sheet to tie them to the building"));
            continue;
        };
        let got = sitegrade::read(texts, datum);
        if got.samples.len() < sitegrade::rules().min_samples.max(1) {
            lines.push(format!("{number}: {} grade(s) read: too few for a surface", got.samples.len()));
            continue;
        }
        let spots = got.samples.iter().filter(|x| x.kind == "spot").count();
        lines.push(format!(
            "{number} ({}): {} spot grade(s), {} contour label(s), datum {dt} = the floor of {slab}",
            fit.method,
            spots,
            got.samples.len() - spots
        ));
        for x in &got.samples {
            let p = fit.to_model(x.at);
            pts.push([p[0], p[1], x.elevation_ft - datum]);
        }
        used.push(number.clone());
        if datum_text.is_empty() {
            datum_text = format!("finished floor {dt}");
        }
    }
    let grade = (!pts.is_empty()).then(|| sitegrade::Grade::new(pts, upf, used.clone(), datum_text.clone()));
    // The runs re-laid in the spec, and their model objects built again.
    let done = sitegrade::regrade(&mut sp, &slab, grade.as_ref());
    // The site poles, their bases and heads on grade (Q6787).
    let poles = sitegrade::poles_on_grade(&mut sp, &slab, grade.as_ref());
    let changed: Vec<cadaddy_walk3d::MepRun> = done.changed.iter().filter_map(|i| sp.mep.runs.get(*i).cloned()).collect();
    let bases: BTreeSet<String> = changed.iter().map(super::mep::run_base).collect();
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    if !poles.moved.is_empty() {
        rebuild_site_poles(s, &sp, &slab, &poles.moved)?;
    }
    if !bases.is_empty() {
        let d = s.doc_mut()?;
        let of_run = |id: &str| bases.iter().any(|b| id.strip_prefix(b.as_str()).is_some_and(|rest| rest.starts_with('/') || rest.starts_with('#')));
        let old: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(&slab)))
            .filter(|e| super::bimlook::made_tag(e, "mepid").is_some_and(of_run))
            .map(|e| e.handle)
            .collect();
        for h in old {
            d.model.remove(h);
        }
        // Every run of the spec those objects were made for (two runs may share a name).
        let again: Vec<cadaddy_walk3d::MepRun> =
            sp.mep.runs.iter().filter(|r| r.level.eq_ignore_ascii_case(&slab) && bases.contains(&super::mep::run_base(r))).cloned().collect();
        let _ = build_runs(s, &sp, again, &BTreeSet::new())?;
    }
    for l in &lines {
        progress_line(&format!("  finished grade: {l}"));
    }
    progress_line(&format!(
        "  buried runs to finished grade: {} run(s) re-laid, {} stub-up(s) carried down; outside the building {} segment(s) short of cover before, {} after; above grade {} before, {} after",
        done.changed.len(),
        done.risers,
        done.before.short_segments,
        done.after.short_segments,
        done.before.above_segments,
        done.after.above_segments
    ));
    if !done.after.short.is_empty() {
        progress_line(&format!("  buried runs still short of cover: {}", Value::Array(done.after.short.clone())));
    }
    if poles.laid + poles.unsure > 0 {
        progress_line(&format!(
            "  site poles on finished grade: {} laid on the grade read ({} moved), {} with no grade near (on the floor of {slab}, unsure)",
            poles.laid,
            poles.moved.len(),
            poles.unsure
        ));
    }
    if grade.is_none() && done.unsure > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} buried run(s) outside the building at a depth from the floor, not finished grade", done.unsure),
            &format!(
                "No grading plan's grades (spot grades or contour labels with the finished floor) were read{}; their cover below finished grade is not known",
                if lines.is_empty() { String::new() } else { format!(": {}", lines.join("; ")) }
            ),
            2,
            vec!["Check the site's finished grade along the buried runs (the grading plan), or give it".into()],
            None,
            false,
        );
    } else if done.unsure > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} buried run(s) partly outside the grades read: their depth there is unsure", done.unsure),
            &format!("Finished grade read from {}: no grade near part of each run", used.join(", ")),
            1,
            vec!["Check the finished grade along those runs".into()],
            None,
            false,
        );
    }
    let mut report = done.json();
    if let Some(o) = report.as_object_mut() {
        o.insert("sheets".into(), json!(lines));
        o.insert("grades".into(), json!(grade.as_ref().map_or(0, |g| g.pts.len())));
        o.insert("grades_left_out".into(), json!(grade.as_ref().map_or(0, |g| g.dropped)));
        o.insert("datum".into(), json!(datum_text));
        o.insert("basis".into(), json!([sitegrade::rules().source.clone(), sitegrade::rules().spot_source.clone()]));
        o.insert("poles".into(), json!({"laid": poles.laid, "moved": poles.moved.len(), "unsure": poles.unsure}));
    }
    result["finished_grade"] = report;
    s.touch();
    Ok(())
}

/// The site poles `tags` names (upper case) built again from `sp` after they were laid on
/// grade (Q6787): their heads (devices), their bases (concrete) and the poles, each moved as the
/// build moved the slab level to stack it and marked as site work.
pub(super) fn rebuild_site_poles(s: &mut Session, sp: &cadaddy_walk3d::BuildingSpec, slab: &str, tags: &BTreeSet<String>) -> crate::Result<()> {
    use super::sitework;
    let heads = |t: &cadaddy_walk3d::tags::ElementTag| {
        t.fields.contains_key(sitework::MARK) && t.fields.get("pole").is_some_and(|v| tags.contains(&v.value.trim().to_ascii_uppercase()))
    };
    super::propfill::rebuild_devices_where(s, "bim_build", Some(&heads))?;
    let bases: Vec<cadaddy_walk3d::ConcreteElement> =
        sp.concrete.elements.iter().filter(|c| c.kind == "pole_base" && tags.contains(&c.equipment.trim().to_ascii_uppercase())).cloned().collect();
    let ids: BTreeSet<String> = bases.iter().map(|c| c.id.trim().to_ascii_uppercase()).collect();
    let before: BTreeSet<cadaddy_doc::Handle> = s.doc()?.model.handles().into_iter().collect();
    {
        let d = s.doc_mut()?;
        let old: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(slab)))
            .filter(|e| super::wallgen::made_as(e).as_deref() != Some("device"))
            .filter(|e| {
                super::bimlook::made_tag(e, "tag").is_some_and(|t| {
                    let t = t.trim().to_ascii_uppercase();
                    tags.contains(&t) || ids.contains(&t)
                })
            })
            .map(|e| e.handle)
            .collect();
        for h in old {
            d.model.remove(h);
        }
        let off = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .find(|e| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(slab)))
            .map(|e| super::bspec::stacked_by(e))
            .unwrap_or(cadaddy_geom::Vec2::ZERO);
        let part = cadaddy_walk3d::BuildingSpec {
            units_per_foot: sp.units_per_foot,
            levels: sp.levels.clone(),
            concrete: cadaddy_walk3d::Concrete { elements: bases, ..cadaddy_walk3d::Concrete::default() },
            ..cadaddy_walk3d::BuildingSpec::default()
        };
        let top = d.model.iter().map(|e| e.handle.0).max().unwrap_or(0);
        if !part.concrete.elements.is_empty() {
            let _ = super::concrete::build(d, &part);
        }
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            let made: Vec<cadaddy_doc::Handle> = d.model.iter().filter(|e| e.handle.0 > top).map(|e| e.handle).collect();
            for h in made {
                let _ = d.modify_entity(h, |e| {
                    e.kind.transform(&m);
                    e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
                });
            }
        }
    }
    let _ = build_runs(s, sp, Vec::new(), tags)?;
    let d = s.doc_mut()?;
    let fresh: Vec<cadaddy_doc::Handle> = d.model.handles().into_iter().filter(|h| !before.contains(h)).collect();
    for h in fresh {
        let _ = d.modify_entity(h, |e| {
            if super::wallgen::made_as(e).as_deref() == Some("device") {
                return;
            }
            let mut store = cadaddy_doc::props::read(&e.common.xdata);
            store.set(sitework::MARK, cadaddy_doc::props::Prop::new("site plan", cadaddy_doc::props::Source::computed()));
            e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &store).into();
        });
    }
    s.touch();
    Ok(())
}

/// The trades' plans of the site built as site work, as `E-001: built as site work: 2
/// luminaires, …` (the report's).
pub(super) fn site_work_sheets(s: &Session, job: &GuidedJob) -> Vec<String> {
    let mut numbers: Vec<&str> = Vec::new();
    for r in job.sheet_regions.iter().filter(|r| r.not_built == super::sitework::SITE_WORK) {
        if !numbers.iter().any(|n| n.eq_ignore_ascii_case(&r.number)) {
            numbers.push(&r.number);
        }
    }
    if numbers.is_empty() {
        return Vec::new();
    }
    let sp = super::bspec::current(s, "job.report").ok().map(|(sp, _)| sp).unwrap_or_default();
    numbers
        .iter()
        .take(MAX_QUESTIONS_PER_STAGE)
        .map(|n| {
            let of = |v: &str| {
                v.eq_ignore_ascii_case(n)
                    || v.starts_with(&format!("{n} "))
                    || v.eq_ignore_ascii_case(&format!("{}{n}", super::sitework::SOURCE_PREFIX))
            };
            let lights = sp
                .tags
                .iter()
                .filter(|t| t.fields.contains_key(super::sitework::MARK) && t.fields.get("sheet").is_some_and(|f| of(&f.value)))
                .count();
            let equipment = sp.mep.equipment.iter().filter(|e| e.sources.get(super::sitework::MARK).is_some_and(|v| of(v)));
            let (poles, other) = equipment.fold((0usize, 0usize), |a, e| if e.kind == "pole" { (a.0 + 1, a.1) } else { (a.0, a.1 + 1) });
            let runs = sp.mep.runs.iter().filter(|r| r.points.len() >= 2 && of(&r.source_sheet)).count();
            format!("{n}: built as site work: {lights} luminaire(s), {poles} pole(s), {other} site equipment, {runs} buried run(s)")
        })
        .collect()
}

pub(super) fn underground_step(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    result: &mut Value,
) -> crate::Result<()> {
    use super::ugplan::{self, Callout};
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let Some(slab) = ugplan::slab_level(&sp) else { return Ok(()) };
    // (a) What the documents call for, and whether the set issues each trade's plan.
    // The slab level's reference plan: its registration's, else its architectural sheet (the
    // registrations are made later in the build).
    let slab_sheets: Vec<&cadaddy_walk3d::levels::SheetLink> =
        sp.sheets.iter().filter(|l| l.level.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(&slab))).collect();
    let reference = slab_sheets
        .iter()
        .find_map(|l| l.registration.as_ref().map(|r| r.reference.clone()))
        .or_else(|| slab_sheets.iter().find(|l| l.discipline.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("A"))).map(|l| l.number.clone()));
    let mut issued: BTreeMap<&str, String> = BTreeMap::new();
    let mut callouts: Vec<Callout> = Vec::new();
    // The level's plan's scale: its reference plan's view title (an architectural sheet).
    let mut scale: Option<String> = reference.as_deref().and_then(|rf| {
        let d = s.doc().ok()?;
        let want = cadaddy_mepfix::printlinks::norm_sheet(rf);
        let sh = job_sheet_refs(job)
            .into_iter()
            .find(|r| cadaddy_mepfix::printlinks::norm_sheet(r.number.split('/').next().unwrap_or_default()) == want)?;
        plan_scale(&cadaddy_mepfix::sheet_facts::texts(&super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh })))
    });
    let mut scale_from_reference = scale.is_some();
    let mut scale_sheet: Option<String> = if scale.is_some() { reference.clone() } else { None };
    let plumbing = s.doc().map(|d| discipline_pages(d, job, "P")).unwrap_or_default();
    underground_pages_read(
        pages,
        &plumbing,
        &mut issued,
        &mut callouts,
        &slab_sheets,
        &reference,
        &mut scale,
        &mut scale_from_reference,
        &mut scale_sheet,
    )?;
    // The documents route the slab level's branch homeruns below the slab (Q6348): kept with the
    // wiring methods, so every routing carries them under the floor.
    let homeruns_below = callouts
        .iter()
        .find(|c| c.trade == "E" && c.what == "branch_below" && c.said_buried)
        .map(|c| format!("{}: {}", c.cite(), c.text.trim().chars().take(160).collect::<String>()))
        .unwrap_or_default();
    let homeruns_changed = {
        let d = s.doc_mut()?;
        let mut m = super::conduitroute::Methods::stored(d);
        let changed = m.below_slab_homeruns != homeruns_below;
        if changed {
            m.below_slab_homeruns.clone_from(&homeruns_below);
            m.store(d);
        }
        changed
    };
    // A rerun: what this step built before goes.
    sp.mep.runs.retain(|r| !ugplan::made_here(r));
    // (c) The called work CADaddy can locate. A keynote's buried conduit is the keynotes step's.
    let keynote_built = |c: &Callout| {
        super::sitework::built_callout(&sp, c)
            || c.from == "keynote"
                && c.mark.as_ref().is_some_and(|m| {
                    let key = format!("{} keynote {m} ", c.sheet);
                    // Or a floor box's circuit took it on as its own buried raceway (its routing).
                    sp.mep.runs.iter().any(|r| {
                        (r.system == ugplan::E_UG && r.height_source.contains(&key))
                            || (r.system == super::conduitroute::BRANCH_SYSTEM && r.size_source.contains(&key))
                    })
                })
    };
    let rooms: Vec<ugplan::Room> = {
        let d = s.doc()?;
        let offsets: BTreeMap<cadaddy_doc::Handle, cadaddy_geom::Vec2> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .map(|e| (e.handle, super::bspec::stacked_by(e)))
            .collect();
        super::bspec::room_elements(d)
            .into_iter()
            .take(20_000)
            .map(|r| {
                let off = offsets.get(&r.handle).copied().unwrap_or(cadaddy_geom::Vec2::ZERO);
                let name = match &r.number {
                    Some(n) => format!("{} {n}", r.name.to_ascii_uppercase()),
                    None => r.name.to_ascii_uppercase(),
                };
                // The names other trades give it, and its function's (Q6180).
                let tag = |k: &str| d.model.get(r.handle).and_then(|e| super::bspec::room_tag(e, k)).filter(|v| !v.is_empty()).map(str::to_string);
                let function = tag("function:");
                let aka = [tag("other_name:"), function.as_deref().and_then(super::traderooms::function_rule).map(|f| f.label.clone())]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("; ")
                    .to_ascii_uppercase();
                ugplan::Room { level: r.level.clone(), name, outline: r.outline.iter().map(|p| [p.x - off.x, p.y - off.y]).collect(), aka, function }
            })
            .collect()
    };
    let (mut called_runs, fates) = ugplan::place(&sp, &rooms, &callouts, &keynote_built);
    // The called site circuits' conductors and raceway by them (Q6348).
    let minimum = super::ugcircuit::spec_minimum(s.doc()?);
    let buried_circuits = super::ugcircuit::assign(&mut sp, &mut called_runs, minimum);
    let vent_below = callouts.iter().any(|c| c.trade == "P" && c.what == "vent");
    let bases = ugplan::stack_bases(&sp, vent_below);
    // (d) What else should be underground.
    let (framing, method) = {
        let d = s.doc()?;
        (ugplan::framing_above(d, &sp), ugplan::below_method(d))
    };
    let proposals = ugplan::weigh(&sp, framing.as_ref(), method.as_deref());
    let proposed_runs: Vec<cadaddy_walk3d::MepRun> = proposals.iter().flat_map(|p| ugplan::proposal_runs(&sp, p)).collect();
    let mut rfis = Vec::new();
    underground_proposals_built(&proposals, &mut rfis, &mut sp, &slab)?;
    // (c) Called work the model has nowhere to put (the room its note names isn't in the model):
    // asked, never guessed.
    let room_left = cadaddy_walk3d::rfi::MAX_RFIS.saturating_sub(sp.rfis.len());
    let mut unplaced: Vec<(String, String)> = Vec::new();
    for rfi in ugplan::unplaced_rfis(&sp, &callouts, &fates, MAX_UG_RFIS.min(room_left)) {
        unplaced.push((rfi.id.clone(), rfi.issue.clone()));
        match sp.rfis.iter_mut().find(|r| r.id == rfi.id) {
            Some(old) => {
                old.issue = rfi.issue;
                old.assumed = rfi.assumed;
            }
            None => sp.rfis.push(rfi),
        }
    }
    // (e) Into the model, below the slab at their depths, their systems' own.
    for r in called_runs.iter().chain(&bases).chain(&proposed_runs) {
        if !sp.mep.systems.iter().any(|y| y.name.eq_ignore_ascii_case(&r.system)) {
            let pipe = r.system.to_ascii_uppercase().starts_with(&format!("{}-", ugplan::P_UG));
            sp.mep.systems.push(cadaddy_walk3d::MepSystem {
                name: r.system.clone(),
                layer: r.system.clone(),
                kind: if pipe { cadaddy_walk3d::MepKind::Pipe } else { cadaddy_walk3d::MepKind::Conduit },
                size_in: [r.size_in[0], 0.0],
                bottom_ft: r.bottoms_ft.first().copied().unwrap_or(-1.5),
                show: true,
                duct_type: None,
                color_index: if pipe { 3 } else { 1 },
            });
        }
    }
    let new_runs: Vec<cadaddy_walk3d::MepRun> = called_runs.iter().chain(&bases).chain(&proposed_runs).cloned().collect();
    let n_called = called_runs.len();
    let n_bases = bases.len();
    let n_proposed_runs = proposed_runs.len();
    build_new_mep(s, sp, new_runs, &BTreeSet::new())?;
    // The homeruns routed again under the slab (or back overhead) where the documents' word on them
    // changed.
    let homeruns_rerouted = if homeruns_changed && s.doc().is_ok_and(|d| d.model.iter().any(|e| super::mepatoms::is_atom(e))) {
        match super::conduitroute::reroute(s) {
            Ok(_) => true,
            Err(e) => {
                result["underground_reroute_error"] = json!(e.to_string());
                false
            }
        }
    } else {
        false
    };
    // (b) Each trade with buried work and no plan of its own gets its generated sheet.
    let check = s.execute("ugsheets.check", &json!({}))?;
    // The required services the drawings don't show become RFIs (review items), not silent
    // errors; the proposed routes too close to another trade's buried line are coordination items
    // for those proposals (Q6653).
    let reviewed = s.execute("ugsheets.review", &json!({})).unwrap_or(Value::Null);
    let review_rfis: Vec<Value> = reviewed["rfis"].as_array().cloned().unwrap_or_default();
    let mut trades = serde_json::Map::new();
    let mut lines: Vec<String> = Vec::new();
    let mut built_sheets: Vec<String> = Vec::new();
    underground_sheets_read(&callouts, &check, &issued, &fates, &proposals, &slab, &scale, s, &mut built_sheets, &mut lines, &mut trades)?;
    if lines.is_empty() {
        return Ok(());
    }
    let under: Vec<&ugplan::Proposal> = proposals.iter().filter(|p| p.decision == "under_slab").collect();
    let n_cross =
        |sev: &str| check["findings"].as_array().map_or(0, |a| a.iter().filter(|f| f["check"] == "crossing" && f["severity"] == sev).count());
    lines.push(format!(
        "crossings with other trades' buried lines: {} too close (errors), {} proposed routes too close (coordination items with their routes), {} to pothole (warnings); {} new RFIs",
        n_cross("error"),
        n_cross("review"),
        n_cross("warning"),
        review_rfis.len()
    ));
    lines.push(format!(
        "proposed under the slab: {} of {} feeds weighed ({}); {} RFIs",
        under.len(),
        proposals.len(),
        under.iter().map(|p| p.subject.as_str()).take(12).collect::<Vec<_>>().join("; "),
        rfis.len()
    ));
    for line in &lines {
        let l = format!("  underground: {line}");
        report_progress(s, json!({"step": "underground"}), &l);
        s.echo(l);
    }
    for (id, ask) in &unplaced {
        let l = format!("  underground: not placed, asked ({id}): {ask}");
        report_progress(s, json!({"step": "underground"}), &l);
        s.echo(l);
    }
    if !unplaced.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "underground: {} called item(s) not placed, the model has nowhere to put them: {}",
                unplaced.len(),
                unplaced.iter().map(|(_, a)| a.as_str()).take(6).collect::<Vec<_>>().join(" | ")
            ),
            "the documents call for the work but the room or gear it goes to isn't in the model; CADaddy doesn't guess a place",
            2,
            unplaced.iter().map(|(id, _)| format!("Send {id} to the engineer, or add the missing room/gear to the model and rerun")).collect(),
            None,
            false,
        );
    }
    if !built_sheets.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &lines.join(" | "),
            "work the documents call for under the slab or in the ground needs a plan before the pour; the set issues none for these trades",
            2,
            vec![format!("Have the engineer review the generated sheet(s) {} and answer the underground RFIs", built_sheets.join(", "))],
            None,
            false,
        );
    }
    result["underground"] = json!({
        "slab_level": slab,
        "trades": trades,
        "sheets": built_sheets,
        "called_runs": n_called,
        "buried_circuits": buried_circuits,
        "homeruns_below_slab": homeruns_below,
        "homeruns_rerouted": homeruns_rerouted,
        "by_kind": check["takeoff"]["E"]["by_kind"].clone(),
        "stack_bases": n_bases,
        "proposed_runs": n_proposed_runs,
        "proposals": proposals.iter().map(ugplan::Proposal::json).collect::<Vec<_>>(),
        "framing_above": framing.as_ref().map(|f| json!({"kind": f.kind, "item": f.item, "members": f.members, "source": f.source})),
        "below_slab_method": method,
        "scale": scale,
        "scale_sheet": scale_sheet,
        "rfis": rfis,
        "review_rfis": review_rfis,
        "coordination": reviewed["coordination"].as_array().map_or(0, Vec::len),
        "unplaced_rfis": unplaced.iter().map(|(id, ask)| json!({"id": id, "issue": ask})).collect::<Vec<_>>(),
        "sleeves": check["sleeves"].as_array().map_or(0, Vec::len),
        "findings": check["findings"].as_array().map(|a| a.iter().filter(|f| f["check"] == "bearing_plane" || f["check"] == "stub_undimensioned").cloned().collect::<Vec<_>>()),
    });
    // Kept with the drawing for `ugsheets.plan` (and Validate).
    if let Ok(b) = serde_json::to_vec(&result["underground"]) {
        s.doc_mut()?.embedded.insert(super::ugsheets::PLAN_FILE.into(), std::sync::Arc::new(b));
    }
    Ok(())
}

/// Each plumbing and underground page read for its under-slab runs, inverts and callouts (a step of [`underground_step`]).
fn underground_pages_read(
    pages: &[(String, cadaddy_doc::Drawing)],
    plumbing: &[(String, cadaddy_doc::Drawing)],
    issued: &mut BTreeMap<&str, String>,
    callouts: &mut Vec<crate::cmd::ugplan::Callout>,
    slab_sheets: &[&cadaddy_walk3d::levels::SheetLink],
    reference: &Option<String>,
    scale: &mut Option<String>,
    scale_from_reference: &mut bool,
    scale_sheet: &mut Option<String>,
) -> Result<()> {
    for (number, sub) in pages.iter().chain(plumbing) {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        // A view title: short, taller than the sheet's usual text, naming buried work and a plan.
        let mut hs: Vec<f64> = texts.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
        hs.sort_by(f64::total_cmp);
        let usual = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
        for t in &texts {
            let up = t.value.to_ascii_uppercase();
            if t.height > usual * 1.2
                && up.len() <= 60
                && super::keynotes::buried(&up)
                && up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "PLAN")
            {
                let trades: Vec<&str> = ugplan::plan_title_trade(number, &up).map_or_else(|| vec!["E", "P"], |t| vec![t]);
                for tr in trades {
                    issued.entry(tr).or_insert_with(|| number.clone());
                }
            }
        }
        for c in ugplan::callouts(number, &texts) {
            if callouts.len() < 400 && !callouts.iter().any(|o| o.text == c.text) {
                callouts.push(c);
            }
        }
        // The level's plan's scale: a sheet registered to the slab level (its reference first).
        let norm = cadaddy_mepfix::printlinks::norm_sheet(number);
        let on_slab = slab_sheets.iter().any(|l| cadaddy_mepfix::printlinks::norm_sheet(&l.number) == norm);
        let is_reference = reference.as_deref().is_some_and(|r| cadaddy_mepfix::printlinks::norm_sheet(r) == norm);
        if ((scale.is_none() && on_slab) || (is_reference && !*scale_from_reference))
            && let Some(sc) = plan_scale(&texts)
        {
            *scale = Some(sc);
            *scale_from_reference = is_reference;
            *scale_sheet = Some(number.clone());
        }
    }
    Ok(())
}

/// Each under-slab proposal built as a run of its system with its fittings (a step of [`underground_step`]).
fn underground_proposals_built(
    proposals: &[crate::cmd::ugplan::Proposal],
    rfis: &mut Vec<String>,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    slab: &str,
) -> Result<()> {
    for p in proposals.iter().filter(|p| p.decision == "under_slab") {
        let issue = format!("Confirm underground routing for {}: {}.", p.subject, p.reasons.join("; "));
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in p.subject.bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-UG{:08x}", h as u32);
        if rfis.len() >= MAX_UG_RFIS || sp.rfis.len() >= cadaddy_walk3d::rfi::MAX_RFIS {
            break;
        }
        let at = sp
            .mep
            .equipment
            .iter()
            .find(|e| e.tag.eq_ignore_ascii_case(&p.from))
            .map_or([0.0, 0.0], |e| [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0]);
        let kind = cadaddy_walk3d::RfiKind::PourHold;
        let rfi = cadaddy_walk3d::Rfi {
            id: id.clone(),
            kind: Some(kind),
            severity: kind.severity(),
            level: slab.to_string(),
            at,
            about: format!("underground routing: {}", p.subject),
            issue,
            assumed: format!("Shown dashed (proposed) on the generated underground sheet until answered; alternative: {}.", p.alternative),
            proposed: Some(format!("Route it under the slab ({} ft) as shown, stubbed up at each end", p.under_ft.round())),
            ..cadaddy_walk3d::Rfi::default()
        };
        match sp.rfis.iter_mut().find(|r| r.id == id) {
            Some(old) => {
                old.issue = rfi.issue;
                old.assumed = rfi.assumed;
            }
            None => sp.rfis.push(rfi),
        }
        rfis.push(id);
    }
    Ok(())
}

/// Each underground sheet the set holds read for its runs, structures and notes (a step of [`underground_step`]).
fn underground_sheets_read(
    callouts: &[crate::cmd::ugplan::Callout],
    check: &Value,
    issued: &BTreeMap<&str, String>,
    fates: &[crate::cmd::ugplan::Fate],
    proposals: &[crate::cmd::ugplan::Proposal],
    slab: &str,
    scale: &Option<String>,
    s: &mut Session,
    built_sheets: &mut Vec<String>,
    lines: &mut Vec<String>,
    trades: &mut serde_json::Map<String, Value>,
) -> Result<()> {
    use super::ugplan::{self, Callout};
    for (trade, number, title) in UNDERGROUND_SHEETS {
        let mine: Vec<&Callout> = callouts.iter().filter(|c| c.trade == trade).collect();
        let take = &check["takeoff"][trade];
        let work = take["ft_called"].as_f64().unwrap_or(0.0) + take["ft_proposed"].as_f64().unwrap_or(0.0) + take["stub_ups"].as_f64().unwrap_or(0.0);
        if mine.is_empty() && work <= 0.0 {
            continue;
        }
        let plan = issued.get(trade).cloned();
        let placed: Vec<&ugplan::Fate> = fates.iter().filter(|f| callouts.get(f.callout).is_some_and(|c| c.trade == trade)).collect();
        let sources: Vec<Value> = mine
            .iter()
            .filter(|c| c.from != "legend")
            .map(|c| {
                let fate = fates.iter().zip(0..).find(|(f, _)| callouts.get(f.callout).is_some_and(|x| std::ptr::eq(x, *c))).map(|(f, _)| f);
                let status = fate.map_or_else(|| "listed".to_string(), |f| format!("{} - {}", f.status.replace('_', " "), f.how));
                json!({"sheet": c.cite(), "text": format!("{} [{}]", c.text, status.to_ascii_uppercase())})
            })
            .collect();
        let line_types: Vec<Value> = mine
            .iter()
            .filter(|c| c.from == "legend")
            .map(|c| json!({"sheet": c.sheet, "text": format!("{} {}", c.mark.clone().unwrap_or_default(), c.text)}))
            .collect();
        let alternatives: Vec<Value> = if trade == "E" {
            proposals
                .iter()
                .filter(|p| p.decision == "under_slab" && p.routed_over && !p.routed_under && p.path.len() >= 2)
                .map(|p| json!({"subject": p.subject, "points": p.path, "size_in": p.size_in, "conduits": p.conduits}))
                .collect()
        } else {
            Vec::new()
        };
        let mut sheet = Value::Null;
        if plan.is_none() {
            let mut params = json!({"trade": trade, "number": number, "title": title, "level": slab, "sources": sources, "line_types": line_types, "alternatives": alternatives});
            if let Some(sc) = &scale {
                params["scale"] = json!(sc);
            }
            let built = s.execute("ugsheets.build", &params);
            let _ = s.execute("layout.set", &json!({"name": "Model"}));
            match built {
                Ok(b) => {
                    sheet = b["sheets"][0].clone();
                    built_sheets.push(number.to_string());
                }
                Err(e) => sheet = json!({"error": e.to_string()}),
            }
        }
        let n_placed = placed.iter().filter(|f| f.status != "not_placed").count();
        let line = format!(
            "{trade}: {} underground callouts, {}; {n_placed} placed, {} not placed; {} ft called, {} ft proposed, {} stub-ups, trench {} ft, {} sleeves",
            mine.len(),
            match &plan {
                Some(p) => format!("underground plan issued ({p})"),
                None => format!("no underground plan (generated {number})"),
            },
            placed.iter().filter(|f| f.status == "not_placed").count(),
            take["ft_called"].as_f64().unwrap_or(0.0).round(),
            take["ft_proposed"].as_f64().unwrap_or(0.0).round(),
            take["stub_ups"],
            take["trench_ft"].as_f64().unwrap_or(0.0).round(),
            take["sleeves"],
        );
        lines.push(line);
        trades.insert(
            trade.into(),
            json!({
                "callouts": mine.iter().map(|c| c.json()).collect::<Vec<_>>(),
                "plan_issued": plan,
                "sheet": sheet,
                "placed": placed.iter().map(|f| json!({"callout": callouts.get(f.callout).map(Callout::cite), "status": f.status, "runs": f.runs, "how": f.how})).collect::<Vec<_>>(),
                "takeoff": take,
            }),
        );
    }
    Ok(())
}

/// The feeders' conduit ([`super::gearbuild::feeder_runs`]): proposed routes gear to gear, built.
pub(super) fn feeder_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) -> crate::Result<()> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    if sp.mep.feeders.is_empty() {
        return Ok(());
    }
    // A rerun: the feeders' earlier routes go (their 3D with them when the whole model rebuilds).
    sp.mep.runs.retain(|r| !super::ugplan::is_feeder_run(r));
    // A feeder that is a branch circuit of its panel (to a load: a charger, a sign, a pole) is
    // sized and routed as one (Q6749): the schedule's wire, never under its breaker's.
    let branch = super::branchfeed::correct(&mut sp);
    if !branch.is_empty() {
        let fixed = branch.iter().filter(|r| r.get("corrected").is_some()).count();
        s.echo(format!("  branch circuits laid as feeders: {} ({fixed} corrected to their schedule's wire and breaker)", branch.len()));
        result["branch_feeders"] = json!(branch);
    }
    let (runs, left) = super::gearbuild::feeder_runs(&sp);
    let routed: BTreeSet<String> = runs.iter().map(|r| r.source_sheet.clone()).collect();
    let feet: f64 = runs
        .iter()
        .map(|r| {
            let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
            let flat: f64 = r.points.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt() / upf).sum();
            flat + r.top_ft.map_or(0.0, |t| (t - r.bottoms_ft.first().copied().unwrap_or(t)).abs())
        })
        .sum();
    let line = format!(
        "  feeder routes (proposed): {} feeders routed, {} conduit runs, {feet:.0} ft of conduit; not routed {}: {}",
        routed.len(),
        runs.len(),
        left.len(),
        super::gearbuild::tally(&left).into_iter().take(6).collect::<Vec<_>>().join("; ")
    );
    let short: Vec<String> = super::gearbuild::typical_placed(&sp)
        .into_iter()
        .filter(|(_, placed, of)| *placed < *of as usize)
        .map(|(tag, placed, of)| format!("{tag}: {placed} of the {of} its schedule is typical of are placed"))
        .collect();
    let line = if short.is_empty() { line } else { format!("{line}; {}", short.join("; ")) };
    // Each typical panel's copy records its feed: the plan's breaker label's, else proposed (Q6436).
    let fed = super::gearbuild::record_typical_feeds(&mut sp);
    let line = if fed.by_label + fed.proposed + fed.recorded + fed.unfed == 0 {
        line
    } else {
        format!(
            "{line}; typical panels' copies fed: {} by the plans' breaker labels, {} proposed by the nearest stack, {} as recorded on them, {} unfed{}",
            fed.by_label,
            fed.proposed,
            fed.recorded,
            fed.unfed,
            if fed.notes.is_empty() { String::new() } else { format!(" ({})", fed.notes.iter().take(6).cloned().collect::<Vec<_>>().join("; ")) }
        )
    };
    result["typical_feeds"] =
        json!({"by_label": fed.by_label, "proposed": fed.proposed, "recorded": fed.recorded, "unfed": fed.unfed, "notes": fed.notes});
    let n = runs.len();
    build_new_mep(s, sp, runs, &BTreeSet::new())?;
    report_progress(s, json!({"step": "feeder routes"}), &line);
    s.echo(line);
    if !left.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} feeders not routed: {}", left.len(), super::gearbuild::tally(&left).into_iter().take(10).collect::<Vec<_>>().join("; ")),
            "a feeder is routed gear to gear when each end is one placed piece of gear",
            3,
            vec!["Route them from the riser diagram, or name the panel each one feeds".into()],
            None,
            false,
        );
    }
    result["feeder_routes"] = json!({"routed": routed.len(), "runs": n, "feet": feet, "not_routed": left});
    Ok(())
}

/// New MEP runs and equipment into the spec and built (the rest of the model kept), moved as the
/// build moved their level to stack it.
pub(super) fn build_new_mep(
    s: &mut Session,
    mut sp: cadaddy_walk3d::BuildingSpec,
    runs: Vec<cadaddy_walk3d::MepRun>,
    new_equipment: &BTreeSet<String>,
) -> crate::Result<Vec<cadaddy_doc::Handle>> {
    for name in runs.iter().map(|r| r.system.clone()).collect::<BTreeSet<_>>() {
        if !sp.mep.systems.iter().any(|y| y.name == name) {
            sp.mep.systems.push(cadaddy_walk3d::MepSystem {
                name: name.clone(),
                layer: name,
                kind: cadaddy_walk3d::MepKind::Conduit,
                size_in: [1.0, 0.0],
                bottom_ft: 9.0,
                show: true,
                duct_type: None,
                color_index: 0,
            });
        }
    }
    sp.mep.runs.extend(runs.iter().cloned());
    // Gravity drains laid now (the underground plan's, the site's) fall toward their outlets
    // too (Q6760).
    let runs = super::plumbing::settle_new_falls(&mut sp, runs.len(), &same_storey).unwrap_or(runs);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    build_runs(s, &sp, runs, new_equipment)
}

/// `runs` (and the equipment `new_equipment` names) of `sp` built into the model after its
/// build, moved as the build moved their levels to stack them. The handles made.
pub(super) fn build_runs(
    s: &mut Session,
    sp: &cadaddy_walk3d::BuildingSpec,
    runs: Vec<cadaddy_walk3d::MepRun>,
    new_equipment: &BTreeSet<String>,
) -> crate::Result<Vec<cadaddy_doc::Handle>> {
    use cadaddy_geom::Vec2;
    let offsets: BTreeMap<String, Vec2> = {
        let d = s.doc()?;
        let mut m = BTreeMap::new();
        for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("room")) {
            if let Some(l) = super::bspec::made_level(e) {
                m.entry(l.to_ascii_lowercase()).or_insert_with(|| super::bspec::stacked_by(e));
            }
        }
        m
    };
    let d = s.doc_mut()?;
    let before: BTreeSet<cadaddy_doc::Handle> = d.model.handles().into_iter().collect();
    if !new_equipment.is_empty() {
        let _ = super::mep::build_equipment(d, sp, Some(new_equipment));
    }
    let mut part = sp.clone();
    part.mep.runs = runs;
    part.mep.terminals.clear();
    part.mep.equipment.clear();
    let _ = super::mep::build(d, &part);
    let made: Vec<cadaddy_doc::Handle> = d.model.handles().into_iter().filter(|h| !before.contains(h)).collect();
    for &h in &made {
        let level = d.model.iter().find(|e| e.handle == h).and_then(|e| super::bspec::made_level(e));
        let off = level.and_then(|l| offsets.get(&l.to_ascii_lowercase()).copied()).unwrap_or(Vec2::ZERO);
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            let _ = d.modify_entity(h, |e| {
                e.kind.transform(&m);
                e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
            });
        }
    }
    s.touch();
    Ok(made)
}

/// What an equipment question begins with (its tag follows).
pub(super) const EQUIP_QUESTION: &str = "Equipment electrical data: ";

/// The panels only lettered, or laid out by the build (located or proposed), whose place fails its
/// working space (or stands on no wall, under a duct, or with its front in the bathroom of a guest
/// room or dwelling: NEC 240.24(E), [`super::bathgear`]), each moved to the nearest face in its
/// room that has it and is in no such bathroom ([`super::validate_gear::clear_face`]).
/// A pipe the build inferred (a fixture's leg, a stack) never moves a panel (Q6793): the inferred
/// fixture legs in a box of equipment move clear of it instead
/// ([`super::plumbing::legs_clear_of_boxes`]). The panels' tags, and how many legs moved.
pub(super) fn panels_onto_clear_faces(
    d: &cadaddy_doc::Drawing,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    rooms: &[super::gearbuild::RoomBox],
) -> (Vec<String>, usize) {
    use super::validate_gear::{FaceNeed, Obstacle, built_doors, clear_face, gear_need};
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let code = super::coderules::rules().into_iter().find(|r| r.id == "E-WORKSPACE").unwrap_or_default();
    let movable = |e: &cadaddy_walk3d::MepEquipment| {
        matches!(e.kind.to_ascii_lowercase().as_str(), "panel" | "panelboard" | "load_center")
            && !e.round
            && (e.sources.get("position").map(String::as_str) == Some(super::printcond::ROOM_PANEL_POSITION) || super::gearbuild::laid_out(e))
    };
    let legs = sp.mep.runs.iter().any(|r| r.height_source.starts_with(super::plumbing::LEG_SOURCE));
    let any_movable = sp.mep.equipment.iter().any(movable);
    if sp.mep.equipment.is_empty() || !(any_movable || legs) {
        return (Vec::new(), 0);
    }
    let pieces = super::propfill::wall_footprints_on_plans(d);
    let cav = super::recess::Cavities::of(d, sp);
    let doors = built_doors(d, upf);
    let levels: Vec<(String, f64)> = sp.levels.iter().map(|l| (l.name.clone(), l.elevation_ft)).collect();
    // Every box, its sides, for what stands in front of a panel: a panel as the build will set it.
    let boxes: Vec<(String, String, [f64; 2], [f64; 2], [f64; 2])> = sp
        .mep
        .equipment
        .iter()
        .map(|e| {
            let floor = levels.iter().find(|(n, _)| n.eq_ignore_ascii_case(&e.level)).map_or(0.0, |(_, f)| *f) * upf;
            let (lo, hi) = super::validate_gear::as_the_build_sets_it(e, &pieces, floor, upf, &cav);
            (e.tag.clone(), e.level.to_ascii_lowercase(), lo, hi, [e.bottom_ft * 12.0, (e.bottom_ft + e.height_ft) * 12.0])
        })
        .collect();
    // The ducts and pipes of a level (feet) whose bottoms are under 6 ft over a panel's top (and
    // the level's height): what passes through its dedicated space (NEC 110.26(E)).
    let heights: BTreeMap<String, f64> = sp.levels.iter().map(|l| (l.name.to_ascii_lowercase(), l.height_ft * 12.0)).collect();
    let low = dedicated_space_runs(sp, upf);
    let overhead = |lv: &str, top_in: f64| -> Vec<Vec<[f64; 2]>> {
        let top = heights.get(lv).copied().filter(|h| h.is_finite() && *h > 0.0).map_or(top_in + 72.0, |h| h.min(top_in + 72.0));
        low.get(lv).into_iter().flatten().filter(|(b, _)| *b < top).map(|(_, p)| p.clone()).collect()
    };
    let mut moved = Vec::new();
    let need_of: Vec<Option<[f64; 2]>> = sp.mep.equipment.iter().map(|e| gear_need(sp, e, &code)).collect();
    // A panel in a room NEC 240.24(E) covers (a guest room, a dwelling) keeps its front out of
    // that room's bathroom: the fixtures on drawn fixtures (and those only at their tags) near it.
    let bath_code = crate::cmd::bathgear::code();
    let wet = bath_code.bathroom.as_ref().map(|b| crate::cmd::bathgear::fixtures(sp, b, &|_, p| p)).unwrap_or_default();
    let bath_of: Vec<Option<crate::cmd::bathgear::Near>> = sp
        .mep
        .equipment
        .iter()
        .map(|e| {
            let rule = bath_code.bathroom.as_ref().filter(|_| movable(e) && crate::cmd::bathgear::covers(&bath_code, &e.kind) && !wet.is_empty())?;
            let read_at = cadaddy_geom::Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
            let (r, _) = super::gearbuild::room_on_plan(rooms, &e.level, e.properties.get("ROOM").map(String::as_str), read_at)
                .filter(|(r, _)| !r.building)?;
            // A bathroom traced as a room of its own: the unit room beside it the code covers.
            let beside = || {
                let on_plan =
                    |x: &super::gearbuild::RoomBox| -> Vec<[f64; 2]> { x.outline.iter().map(|p| [p.x - x.offset.x, p.y - x.offset.y]).collect() };
                rooms
                    .iter()
                    .filter(|o| !o.building && o.level.eq_ignore_ascii_case(&r.level) && !(o.number == r.number && o.name == r.name))
                    .filter(|o| crate::cmd::bathgear::off_outline(&on_plan(o), [read_at.x, read_at.y]) <= rule.reach_ft * upf)
                    .find_map(|o| crate::cmd::bathgear::covered_room(&bath_code, sp, Some(&o.number), Some(&o.name)))
                    .map(|w| format!("a bathroom ({}) of the unit beside it: {w}", r.name))
            };
            let why_room = crate::cmd::bathgear::covered_room(&bath_code, sp, Some(&r.number), Some(&r.name))
                .or_else(|| crate::cmd::bathgear::names_bath(rule, &r.name).then(beside).flatten())?;
            let fixtures = wet.iter().filter(|w| same_storey(&w.level, &e.level)).cloned().collect();
            Some(crate::cmd::bathgear::Near { rule: rule.clone(), fixtures, why_room })
        })
        .collect();
    for ((e, need_in), bath) in sp.mep.equipment.iter_mut().zip(need_of).zip(bath_of) {
        if !movable(e) {
            continue;
        }
        let Some((_, elevation)) = levels.iter().find(|(n, _)| n.eq_ignore_ascii_case(&e.level)) else { continue };
        let lv = e.level.to_ascii_lowercase();
        let others: Vec<Obstacle> = boxes
            .iter()
            .filter(|(t, l, ..)| *l == lv && !t.eq_ignore_ascii_case(&e.tag))
            .flat_map(|(t, _, lo, hi, z)| {
                let c = [[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]]].map(|p| [p[0] / upf, p[1] / upf]);
                (0..4usize).map(move |k| Obstacle { what: format!("equipment {t}"), a: c[k], b: c[(k + 1) % 4], half_ft: 0.0, z_in: Some(*z) })
            })
            .collect();
        let read_at = cadaddy_geom::Vec2::new((e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0);
        let room = super::gearbuild::room_outline_on_plan(rooms, &e.level, e.properties.get("ROOM").map(String::as_str), read_at);
        let need = FaceNeed {
            need_in,
            width_in: code.width_in.unwrap_or(30.0),
            height_in: code.height_in.unwrap_or(78.0).max((e.bottom_ft + e.height_ft) * 12.0),
            recessed: super::mep::mounted_in_wall(e),
            overhead: overhead(&lv, (e.bottom_ft + e.height_ft) * 12.0),
            bath,
        };
        let found = clear_face(e, &pieces, &others, doors.get(&lv).map_or(&[][..], Vec::as_slice), room.as_deref(), elevation * upf, &need, upf);
        if let Some(f) = found
            && super::gearbuild::onto_clear_face(e, &f, upf)
        {
            moved.push(e.tag.to_ascii_uppercase());
        }
    }
    // Every box where the build sets it now, at its height: the inferred legs in one move clear.
    let boxes: Vec<super::plumbing::GearBox> = sp
        .mep
        .equipment
        .iter()
        .map(|e| {
            let floor = levels.iter().find(|(n, _)| n.eq_ignore_ascii_case(&e.level)).map_or(0.0, |(_, f)| *f) * upf;
            let (lo, hi) = super::validate_gear::as_the_build_sets_it(e, &pieces, floor, upf, &cav);
            (e.level.clone(), [lo[0].min(hi[0]), lo[1].min(hi[1])], [lo[0].max(hi[0]), lo[1].max(hi[1])], [e.bottom_ft, e.bottom_ft + e.height_ft])
        })
        .collect();
    let legs_moved = if legs { super::plumbing::legs_clear_of_boxes(sp, &boxes, &same_storey) } else { 0 };
    (moved, legs_moved)
}

/// The ducts and pipes that may pass through a panel's dedicated space, by level (lower case):
/// each one's lowest bottom (inches over its floor) and its path (feet). A pipe the build
/// inferred (a fixture's leg, arm or stub-out, a stack carried down: [`super::waterfill::INFERRED`])
/// is not one (Q6793): it moves for the panel, never the panel for it.
pub(super) fn dedicated_space_runs(sp: &cadaddy_walk3d::BuildingSpec, upf: f64) -> BTreeMap<String, Vec<(f64, Vec<[f64; 2]>)>> {
    let systems: BTreeMap<String, cadaddy_walk3d::MepKind> = sp.mep.systems.iter().map(|s| (s.name.to_ascii_lowercase(), s.kind)).collect();
    let mut low: BTreeMap<String, Vec<(f64, Vec<[f64; 2]>)>> = BTreeMap::new();
    for r in &sp.mep.runs {
        let kind = systems.get(&r.system.to_ascii_lowercase());
        if !matches!(kind, Some(cadaddy_walk3d::MepKind::Duct | cadaddy_walk3d::MepKind::Pipe)) {
            continue;
        }
        if matches!(kind, Some(cadaddy_walk3d::MepKind::Pipe)) && super::waterfill::provenance(r) == super::waterfill::INFERRED {
            continue;
        }
        let Some(bottom) = r.bottoms_ft.iter().copied().filter(|b| b.is_finite()).reduce(f64::min) else { continue };
        low.entry(r.level.to_ascii_lowercase())
            .or_default()
            .push((bottom * 12.0, r.points.iter().take(10_000).map(|p| [p[0] / upf, p[1] / upf]).collect()));
    }
    low
}

/// The loads the one-line feeds (not panels) against their submittals ([`super::equipsub`]):
/// each one's data from its latest submittal's text, else an agent's reading (a job answer), else
/// a question; the checks' failures RFIs and findings; the data kept in `mep.equipment_electrical`.
pub(super) fn equipment_step(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    types: &[super::gearbuild::FeederType],
    panels: &[String],
    result: &mut Value,
) -> crate::Result<()> {
    let read = |f: &str| {
        crate::readfile::read(f).map_err(|e| e.to_string()).and_then(|b| super::spec_import::pdf_text(&b, f).map_err(|e| e.to_string())).ok()
    };
    equipment_step_reading(s, job, pages, types, panels, result, &read)
}

/// The plans' keynotes that say a unit brings its own disconnect (factory or unit mounted,
/// integral: rule `E-EQUIP-DISCONNECT`'s words), each onto the record of the unit whose tag its
/// marker stands by ([`super::equipdisc::keyed_units`]), on the electrical pages and the
/// mechanical ones, as the record's plan keynote. How many units took one.
pub(super) fn equipment_keynotes(s: &mut Session, job: &GuidedJob, pages: &[(String, cadaddy_doc::Drawing)]) -> crate::Result<usize> {
    use super::keynotes;
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(0) };
    let mut tags: Vec<String> = sp.mep.equipment.iter().map(|q| q.tag.trim().to_ascii_uppercase()).filter(|t| !t.is_empty()).collect();
    tags.sort();
    tags.dedup();
    if tags.is_empty() {
        return Ok(0);
    }
    let rule = super::equipdisc::Rule::read();
    let mech = discipline_pages(s.doc()?, job, "M");
    let mut keyed: Vec<(String, String)> = Vec::new();
    for (number, sub) in pages.iter().chain(mech.iter()).take(MAX_LEGEND_SHEETS * 4) {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        let lists = keynotes::lists(&texts);
        if !lists.iter().any(|l| l.notes.iter().any(|n| rule.says_integral(&n.text))) {
            continue;
        }
        let (segs, boxes, rounds) = keynote_marker_shapes(sub, &texts);
        let mut markers: Vec<(String, [f64; 2], f64)> = Vec::new();
        for (li, list) in lists.iter().enumerate() {
            if !list.notes.iter().any(|n| rule.says_integral(&n.text)) {
                continue;
            }
            for (num, at) in keynotes::owned_tags(&texts, &segs, &boxes, &rounds, &lists, li) {
                let Some(n) = list.notes.iter().find(|n| n.number == num && rule.says_integral(&n.text)) else { continue };
                let cite = format!("{number} keynote {num}: {}", n.text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>());
                markers.push((cite, at, 2.0 * KEYNOTE_REACH * list.number_h));
            }
        }
        for k in super::equipdisc::keyed_units(&texts, &markers, &tags) {
            if !keyed.contains(&k) {
                keyed.push(k);
            }
        }
    }
    let mut units: BTreeSet<String> = BTreeSet::new();
    for (tag, cite) in &keyed {
        for q in sp.mep.equipment.iter_mut().filter(|q| q.tag.trim().eq_ignore_ascii_case(tag)) {
            let v = q.properties.entry(super::equipdisc::PLAN_KEYNOTE.to_string()).or_default();
            if !v.contains(cite.as_str()) {
                if !v.is_empty() {
                    v.push_str(" | ");
                }
                v.push_str(cite);
            }
            units.insert(tag.clone());
        }
    }
    if !units.is_empty() {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(units.len())
}

/// [`equipment_step`] with the submittals' text read by `read` (a file's path → its text, or
/// none: unreadable).
pub(super) fn equipment_step_reading(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    types: &[super::gearbuild::FeederType],
    panels: &[String],
    result: &mut Value,
    read: &dyn Fn(&str) -> Option<String>,
) -> crate::Result<()> {
    use super::equipsub;
    let type_tags: Vec<String> = types.iter().map(|t| t.tag.clone()).collect();
    let mut loads: Vec<equipsub::OnelineLoad> = Vec::new();
    for (_, d) in pages {
        for l in equipsub::oneline_loads(&cadaddy_mepfix::sheet_facts::texts(d), panels, &type_tags) {
            if !loads.iter().any(|x| x.tag.eq_ignore_ascii_case(&l.tag)) {
                loads.push(l);
            }
        }
    }
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let rule = super::coderules::rules().into_iter().find(|r| r.id == "E-EQUIP-ELEC").unwrap_or_default();
    // Every submittal PDF, in any folder under those given (revision folders: `Rev 1-1`).
    let mut files: Vec<String> = Vec::new();
    for root in &job.submittals {
        all_pdfs(std::path::Path::new(root.trim()), &mut files, 0);
    }
    // A load's submittals: those whose file name has its tag's letters (`LIFT-7` → `LIFT`: the
    // whole file is its), then those whose name has its kind's words (`EXHAUST FAN` for an
    // exhaust fan: a submittal of several units, only its own pages count). Latest revision first.
    let kind_words = |tag: &str| -> Vec<String> {
        let kind = sp.mep.equipment.iter().find(|q| q.tag.eq_ignore_ascii_case(tag)).map(|q| q.kind.to_ascii_lowercase()).unwrap_or_default();
        match rule.submittal_kind_words.get(&kind) {
            Some(w) => w.iter().map(|w| w.to_ascii_uppercase()).collect(),
            None => kind.split('_').filter(|w| w.len() >= 3).map(str::to_ascii_uppercase).collect(),
        }
    };
    let file_name = |f: &str| std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().to_ascii_uppercase()).unwrap_or_default();
    let candidates = |tag: &str| -> Vec<(String, bool)> {
        let st = equipsub::stem(tag);
        let words = kind_words(tag);
        let mut own: Vec<&String> = files.iter().filter(|f| st.as_ref().is_some_and(|st| file_name(f).contains(st.as_str()))).collect();
        let mut kind: Vec<&String> = files.iter().filter(|f| !own.contains(f) && words.iter().any(|w| file_name(f).contains(w.as_str()))).collect();
        own.sort_by(|a, b| equipsub::revision(b).cmp(&equipsub::revision(a)).then(a.cmp(b)));
        kind.sort_by(|a, b| equipsub::revision(b).cmp(&equipsub::revision(a)).then(a.cmp(b)));
        own.into_iter().map(|f| (f.clone(), true)).chain(kind.into_iter().map(|f| (f.clone(), false))).take(MAX_GEAR_SUBMITTALS).collect()
    };
    // And the equipment a panel schedule feeds by tag (`UNIT PTAC-7` on 20A/2P, #12, `EF-9`
    // on 20A/1P) that has a submittal: its breaker the drawings' protection, its branch wire the
    // conductors, its panel and circuit.
    let mut branch_wire: BTreeMap<String, String> = BTreeMap::new();
    let mut branch_row: BTreeMap<String, (String, String)> = BTreeMap::new();
    // The one-line's loads keep their record with or without a submittal (Validate reads them).
    let on_oneline: BTreeSet<String> = loads.iter().map(|l| l.tag.to_ascii_uppercase()).collect();
    for p in sp.mep.panel_schedules.iter().take(MAX_EQUIPMENT_LOADS) {
        for c in &p.circuits {
            let up = c.description.to_ascii_uppercase();
            let Some(tag) = up.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-').find(|w| {
                w.split_once('-').is_some_and(|(a, n)| {
                    a.len() >= 2 && a.chars().all(|ch| ch.is_ascii_alphabetic()) && !n.is_empty() && n.chars().all(|ch| ch.is_ascii_digit())
                })
            }) else {
                continue;
            };
            let breaker = c.breaker.trim().trim_end_matches(['A', 'a']).trim();
            if breaker.parse::<f64>().is_err() || c.poles == 0 || loads.iter().any(|x| x.tag.eq_ignore_ascii_case(tag)) || candidates(tag).is_empty()
            {
                continue;
            }
            loads.push(equipsub::OnelineLoad { tag: tag.to_string(), feeder: String::new(), ocpd: format!("{breaker}A/{}P", c.poles) });
            branch_wire.insert(tag.to_string(), c.wire.trim().trim_start_matches('#').to_string());
            // Its circuit as the plans label it (`E-36,38`: a breaker of two poles takes two).
            let circuit = c.number.trim().parse::<u32>().ok().map(|n| {
                let ns: Vec<String> = (0..c.poles.clamp(1, 3)).map(|k| (n + 2 * k).to_string()).collect();
                format!("{}-{}", p.panel, ns.join(","))
            });
            branch_row.insert(tag.to_string(), (p.panel.clone(), circuit.unwrap_or_default()));
        }
    }
    if loads.is_empty() {
        return Ok(());
    }
    let cands: BTreeMap<String, Vec<(String, bool)>> = loads.iter().take(MAX_EQUIPMENT_LOADS).map(|l| (l.tag.clone(), candidates(&l.tag))).collect();
    // Each submittal's text, read once.
    let mut texts: BTreeMap<String, Option<String>> = BTreeMap::new();
    let disc = super::equipdisc::Rule::read();
    let mut rows: Vec<cadaddy_walk3d::EquipmentElectrical> = Vec::new();
    let mut asked = 0usize;
    let mut conflicts_all: Vec<(String, equipsub::Conflict)> = Vec::new();
    // Each load's lacks (where on the plans) and what was built for them.
    let mut lacks_of: BTreeMap<String, Vec<equipsub::Lack>> = BTreeMap::new();
    let mut built_lacks: Vec<String> = Vec::new();
    equipment_loads_read(
        &loads,
        &mut sp,
        &branch_row,
        &cands,
        &mut texts,
        read,
        &rule,
        &on_oneline,
        job,
        s,
        &mut asked,
        types,
        &branch_wire,
        &mut conflicts_all,
        &disc,
        &mut built_lacks,
        &mut lacks_of,
        &mut rows,
    )?;
    // Its load goes on its schedule row too, for the panel's and the feeder's totals after.
    let sent_back = |e: &cadaddy_walk3d::EquipmentElectrical| {
        let st = e.status.to_ascii_lowercase();
        st.contains("resubmit") || st.contains("rejected")
    };
    equipment_rows_onto_elements(&mut rows, &sent_back, &mut sp, job, s, &conflicts_all)?;
    // The connections missing around a unit, built beside it: each of its lacks counted corrected.
    let lack_built = |tag: &str| lacks_of.contains_key(tag) && rows.iter().any(|e| e.tag == tag && !sent_back(e));
    for (tag, lacks) in &lacks_of {
        if !lack_built(tag) {
            continue;
        }
        let n = conflicts_all.iter().filter(|(t, c)| t == tag && equipsub::LACK_CHECKS.contains(&c.check)).count().max(1);
        let what: Vec<&str> = lacks.iter().map(|l| l.check).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        job.add_conflict(
            StageName::BimBuild,
            &format!("Equipment {tag}: {} built beside it ({} placed)", what.join(", "), lacks.len()),
            "its submittal and the code call for them; the plans draw none within reach: built, inferred, the rule on each",
            2,
            vec!["Each object carries \"not on the drawings\" as its design value and the rule".into()],
            n,
            n,
        );
    }
    // The other circuits its submittal calls for: built as objects. (In the rooms, and the
    // hoistways, stairs and corridors traced apart from them.)
    let mut rooms: Vec<(String, String, Vec<cadaddy_geom::Vec2>)> = job_rooms(job).into_iter().map(|(n, l, o, _)| (n, l, o)).collect();
    for c in &sp.circulation {
        for [a, b] in c.rects.iter().take(1) {
            let o = vec![
                cadaddy_geom::Vec2::new(a[0], a[1]),
                cadaddy_geom::Vec2::new(b[0], a[1]),
                cadaddy_geom::Vec2::new(b[0], b[1]),
                cadaddy_geom::Vec2::new(a[0], b[1]),
            ];
            rooms.push((c.name.clone(), c.level.clone(), o));
        }
    }
    // A fire alarm control panel no label gave a circuit: the schedules' row described as it (Q6732).
    let fa_panel = super::coderules::fire_alarm_panel_circuit(&mut sp);
    if !fa_panel.is_empty() {
        let line = format!("  fire alarm control panel's circuit from the panel schedules: {}", fa_panel.join("; "));
        report_progress(s, json!({"step": "code places"}), &line);
        s.echo(line);
    }
    // A receptacle a panel schedule calls for in a code place, no plan draws: built.
    let (built_silent, no_room_silent) = super::coderules::silent_place_receptacles(&mut sp, &rooms);
    if !built_silent.is_empty() {
        let line = format!("  receptacles the schedules call for and no plan draws, built: {}", built_silent.join("; "));
        report_progress(s, json!({"step": "code places"}), &line);
        s.echo(line);
        job.add_finding(
            StageName::BimBuild,
            "Receptacles built from the panel schedules",
            &format!(
                "No plan draws these; the schedule calls for them and the code's place sets their type. Placed on a wall of the room, to be set in the field: {}",
                built_silent.join("; ")
            ),
            2,
            vec!["Check the spot; the design value and the rule are on each object".into()],
            None,
            false,
        );
    }
    if !no_room_silent.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Receptacle circuits with nothing drawn and no room found to build them in",
            &no_room_silent.join("; "),
            3,
            vec!["Say which room each is in".into()],
            None,
            false,
        );
    }
    let (mut built_extra, mut no_room_extra) = (Vec::new(), Vec::new());
    for e in rows.iter().filter(|e| !e.extra_circuits.is_empty()) {
        let (b, n) = equipsub::extra_circuit_tags(&mut sp, e, &rooms, &rule.cite);
        built_extra.extend(b);
        no_room_extra.extend(n);
    }
    if !built_extra.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Circuits equipment submittals call for, built as objects",
            &format!("The drawings have no circuit for these: {}", built_extra.join("; ")),
            2,
            vec!["Each needs a breaker and a circuit: the design value and the basis are on the object".into()],
            None,
            false,
        );
    }
    if !no_room_extra.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Circuits equipment submittals call for, with no room found",
            &no_room_extra.join("; "),
            3,
            vec!["Say which room each is in".into()],
            None,
            false,
        );
    }
    // Every difference between a submittal and the drawings is an RFI (once) with both documents
    // cited (Q6646), the corrected ones too: what the model is built to meanwhile is its
    // assumption. What no correction settles (a fault current study) is a finding as well.
    let mut rfis = Vec::new();
    let corrected_tag = |tag: &str| rows.iter().any(|e| e.tag == tag && !e.correction_reason.is_empty());
    equipment_conflicts_asked(&conflicts_all, &mut sp, &lacks_of, &mut rfis, job, &corrected_tag, &lack_built)?;
    let line = format!(
        "  equipment connections: {} on the one-line and the panel schedules ({}); submittal data for {}; asked {asked}; conflicts {}: {}",
        rows.len(),
        rows.iter().map(|r| format!("{} {} {}", r.tag, r.drawing_ocpd, r.feeder)).collect::<Vec<_>>().join(", "),
        rows.iter().filter(|r| super::equipsub::has_data(r)).count(),
        conflicts_all.len(),
        conflicts_all.iter().map(|(t, c)| format!("{t} {}", c.check)).collect::<Vec<_>>().join(", ")
    );
    sp.mep.equipment_electrical = rows;
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    if !built_extra.is_empty() || !built_silent.is_empty() || !built_lacks.is_empty() {
        super::propfill::rebuild_devices(s, "bim_build")?;
    }
    report_progress(s, json!({"step": "equipment connections"}), &line);
    s.echo(line);
    let corrected = sp.mep.equipment_electrical.iter().filter(|e| !e.correction_reason.is_empty()).count();
    result["equipment_electrical"] =
        json!({"conflicts": conflicts_all.len(), "corrected": corrected, "rfis": rfis, "asked": asked, "built_beside": built_lacks});
    Ok(())
}

/// The equipment's connection rows onto their elements: the loads, the corrections the submittals make and the rows sent back (a step of [`equipment_step_reading`]).
fn equipment_rows_onto_elements(
    rows: &mut Vec<cadaddy_walk3d::EquipmentElectrical>,
    sent_back: &dyn Fn(&cadaddy_walk3d::EquipmentElectrical) -> bool,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    job: &mut GuidedJob,
    s: &mut Session,
    conflicts_all: &[(String, crate::cmd::equipsub::Conflict)],
) -> Result<()> {
    for e in rows.iter().filter(|e| !sent_back(e)) {
        let Some(va) = equipsub::submitted_va(e) else { continue };
        let word = equipsub::stem(&e.tag).unwrap_or_else(|| e.tag.to_ascii_uppercase());
        let row = sp.mep.panel_schedules.iter_mut().find(|p| p.panel.eq_ignore_ascii_case(&e.source_panel)).and_then(|p| {
            p.circuits.iter_mut().find(|c| {
                let d = c.description.to_ascii_uppercase();
                d.contains(&e.tag.to_ascii_uppercase()) || d.contains(&word)
            })
        });
        if let Some(was) = row.and_then(|c| equipsub::take_submitted_load(c, va)) {
            job.add_finding(
                StageName::BimBuild,
                &format!("Equipment {} load from its submittal: {va:.0} VA, the schedule prints {was:.0} VA", e.tag),
                &format!("{} ({})", e.tag, e.source),
                2,
                vec!["The printed load stays beside it on the schedule row".into()],
                None,
                false,
            );
        }
    }
    // What is corrected goes on its schedule row (the print beside it), priced.
    for e in rows.iter_mut().filter(|e| !e.correction_reason.is_empty()) {
        // (A protection corrected: the conductors alone change no row's breaker.)
        let new = e.max_ocpd_a.filter(|_| !e.corrected_ocpd.is_empty());
        let (Some((amps, poles)), Some(new)) = (equipsub::ocpd_of(&e.drawing_ocpd), new) else { continue };
        let word = equipsub::stem(&e.tag).unwrap_or_else(|| e.tag.to_ascii_uppercase());
        let row = sp.mep.panel_schedules.iter_mut().find(|p| p.panel.eq_ignore_ascii_case(&e.source_panel)).and_then(|p| {
            p.circuits.iter_mut().find(|c| {
                let d = c.description.to_ascii_uppercase();
                d.contains(&e.tag.to_ascii_uppercase()) || d.contains(&word)
            })
        });
        if let Some(c) = row {
            c.design_breaker = c.breaker.clone();
            c.breaker = format!("{new:.0}");
        }
        let change = s.execute(
            "estimate.change",
            &json!({"lines": [
                {"item": "Circuit breaker", "size": format!("{new:.0}A {poles}P"), "qty": 1},
                {"item": "Circuit breaker", "size": format!("{amps:.0}A {poles}P"), "qty": -1},
            ], "why": e.correction_reason}),
        );
        if let Some(c) = change.ok().filter(|c| c.get("unpriced").and_then(Value::as_u64) == Some(0)) {
            e.change_material = c.pointer("/totals/material").and_then(Value::as_f64);
            e.change_labor_hours = c.pointer("/totals/labor_hours").and_then(Value::as_f64);
        }
    }
    for e in rows.iter().filter(|e| !e.correction_reason.is_empty()) {
        let parts: Vec<&str> = [e.corrected_ocpd.as_str(), e.corrected_conductors.as_str(), e.corrected_conduit.as_str()]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect();
        let cost = e
            .change_material
            .map_or_else(|| " (change unpriced)".to_string(), |m| format!(" (change ${m:.2}, {:.2} h)", e.change_labor_hours.unwrap_or(0.0)));
        // Each of its conflicts the correction settles (all but a fault current study), counted
        // corrected (Q6216).
        let n = conflicts_all.iter().filter(|(t, c)| *t == e.tag && equipsub::CORRECTED_CHECKS.contains(&c.check)).count().max(1);
        job.add_conflict(
            StageName::BimBuild,
            &format!("Equipment {} built to its submittal: {}{cost}", e.tag, parts.join(", ")),
            &format!("{} [{}]", e.correction_reason, e.correction_rule),
            2,
            vec!["The drawings' values stay beside it on the schedule row and the record".into()],
            n,
            n,
        );
    }
    Ok(())
}

/// Each piece of equipment whose documents disagree (schedule, submittal, one-line): asked or recorded with the rule (a step of [`equipment_step_reading`]).
fn equipment_conflicts_asked(
    conflicts_all: &[(String, crate::cmd::equipsub::Conflict)],
    sp: &mut cadaddy_walk3d::BuildingSpec,
    lacks_of: &BTreeMap<String, Vec<crate::cmd::equipsub::Lack>>,
    rfis: &mut Vec<String>,
    job: &mut GuidedJob,
    corrected_tag: &dyn Fn(&str) -> bool,
    lack_built: &dyn Fn(&str) -> bool,
) -> Result<()> {
    for (tag, c) in conflicts_all {
        let settled =
            (equipsub::CORRECTED_CHECKS.contains(&c.check) && corrected_tag(tag)) || (equipsub::LACK_CHECKS.contains(&c.check) && lack_built(tag));
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in format!("{tag}|{}|{}", c.check, c.message).bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-E{:08x}", h as u32);
        if !sp.rfis.iter().any(|r| r.id == id) && sp.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS {
            let kind = cadaddy_walk3d::RfiKind::EquipmentElectrical;
            let side = |w: &str| {
                let (document, says) = w.split_once(": ").unwrap_or((w, ""));
                cadaddy_walk3d::RfiSide { document: document.to_string(), says: says.to_string() }
            };
            // Where on the plans, for what is missing around a unit.
            let at = lacks_of.get(tag).filter(|_| equipsub::LACK_CHECKS.contains(&c.check)).and_then(|ls| ls.iter().find(|l| l.check == c.check));
            sp.rfis.push(cadaddy_walk3d::Rfi {
                id: id.clone(),
                kind: Some(kind),
                severity: kind.severity(),
                level: at.map(|l| l.level.clone()).unwrap_or_default(),
                at: at.map_or([0.0; 2], |l| [(l.lo[0] + l.hi[0]) / 2.0, (l.lo[1] + l.hi[1]) / 2.0]),
                about: format!("{tag} ({})", c.check),
                issue: format!("Submittal against the drawings: {}", c.message),
                assumed: if settled {
                    format!("The model is built to the submittal meanwhile ({}); the drawings' value is kept beside it until answered.", c.fix)
                } else {
                    "The model follows the submittal; the drawings' value is kept beside it until answered.".into()
                },
                proposed: Some(c.fix.clone()),
                topic: format!("equipment: {}", c.check),
                sides: vec![side(&c.drawings), side(&c.submittal)],
                ..cadaddy_walk3d::Rfi::default()
            });
            rfis.push(id);
        }
        if settled {
            continue;
        }
        job.add_conflict(
            StageName::BimBuild,
            &format!("Equipment {tag} ({}): {}", c.check, c.message),
            "its approved submittal differs from the drawings",
            2,
            vec![c.fix.clone()],
            1,
            0,
        );
    }
    Ok(())
}

/// Each equipment load the schedules list, onto its element: its row, panel and circuit, the loads it lacks (a step of [`equipment_step_reading`]).
fn equipment_loads_read(
    loads: &[crate::cmd::equipsub::OnelineLoad],
    sp: &mut cadaddy_walk3d::BuildingSpec,
    branch_row: &BTreeMap<String, (String, String)>,
    cands: &BTreeMap<String, Vec<(String, bool)>>,
    texts: &mut BTreeMap<String, Option<String>>,
    read: &dyn Fn(&str) -> Option<String>,
    rule: &crate::cmd::coderules::CodeRule,
    on_oneline: &BTreeSet<String>,
    job: &mut GuidedJob,
    s: &mut Session,
    asked: &mut usize,
    types: &[crate::cmd::gearbuild::FeederType],
    branch_wire: &BTreeMap<String, String>,
    conflicts_all: &mut Vec<(String, crate::cmd::equipsub::Conflict)>,
    disc: &crate::cmd::equipdisc::Rule,
    built_lacks: &mut Vec<String>,
    lacks_of: &mut BTreeMap<String, Vec<crate::cmd::equipsub::Lack>>,
    rows: &mut Vec<cadaddy_walk3d::EquipmentElectrical>,
) -> Result<()> {
    for l in loads.iter().take(MAX_EQUIPMENT_LOADS) {
        let (description, source_panel) = equipsub::schedule_row(&sp, &l.tag).unwrap_or_default();
        let source_panel = if source_panel.is_empty() { branch_row.get(&l.tag).map(|r| r.0.clone()).unwrap_or_default() } else { source_panel };
        let mut e = cadaddy_walk3d::EquipmentElectrical {
            tag: l.tag.clone(),
            description,
            source_panel,
            drawing_ocpd: l.ocpd.clone(),
            feeder: l.feeder.clone(),
            ..Default::default()
        };
        let mut scanned: Vec<String> = Vec::new();
        let mut named = false;
        let mut own_file = false;
        for (f, own) in cands.get(&l.tag).cloned().unwrap_or_default() {
            let name = std::path::Path::new(f.as_str()).file_name().map_or_else(|| f.to_string(), |n| n.to_string_lossy().to_string());
            let text = texts.entry(f.clone()).or_insert_with(|| read(f.as_str())).clone();
            let Some(text) = text else { continue };
            // Its own pages (those naming it) first; the whole file only when it is its own.
            let mine = equipsub::tag_pages(&text, &l.tag);
            if mine.is_empty() && !own {
                continue;
            }
            named = true;
            own_file |= own;
            if e.status.is_empty() {
                e.status = equipsub::review_status(&text);
            }
            // A submittal of several models: the tag's own (its item line), else the text's data:
            // its pages', then (its own file) the whole text's for what they don't say.
            let mut got = equipsub::submittal_for_model(&text, &l.tag).filter(equipsub::has_data).unwrap_or_else(|| equipsub::text_electrical(&mine));
            if own {
                equipsub::merge(&mut got, &equipsub::text_electrical(&text));
            }
            if equipsub::has_data(&got) {
                equipsub::merge(&mut e, &got);
                equipsub::text_notes(&mut e, if own { &text } else { &mine }, &rule);
                e.source = format!("submittal {name}");
                break;
            }
            // Its own file with no data in its text: a scan, for an agent to read. A kind's
            // submittal that names it with no data on its pages (a cover's list, a motor's own
            // amps) is no scan.
            if own {
                scanned.push(name);
            }
        }
        // A kind's submittal that names no page of it, or names it with no data, isn't one to
        // check it against: nothing to say of it.
        if !on_oneline.contains(&l.tag.to_ascii_uppercase()) && (!named || (!own_file && !equipsub::has_data(&e))) {
            continue;
        }
        if !equipsub::has_data(&e) {
            let key = format!("equip:{}", l.tag.to_ascii_uppercase());
            // An agent's reading in this job, else the project's: `custom/equipment_electrical.<TAG>`.
            let told = job.rules.iter().find(|r| r.key == key).and_then(|r| serde_json::from_str::<Value>(&r.value).ok()).or_else(|| {
                let name = format!("equipment_electrical.{}", l.tag);
                let rules = s.doc().ok()?.project_rules.list_domain(cadaddy_doc::projrules::RuleDomain::Custom);
                let r = rules.iter().find(|r| r.key.eq_ignore_ascii_case(&name))?;
                serde_json::from_str::<Value>(&r.active.value).ok()
            });
            match told {
                Some(a) => equipsub::merge(&mut e, &equipsub::from_answer(&a)),
                None if !scanned.is_empty() => {
                    equipment_question(job, &l.tag, &e, &scanned);
                    *asked += 1;
                }
                None => {}
            }
        }
        // The checks: the drawings' feeder conductors and the source's fault current.
        let ft = types.iter().find(|t| t.tag.eq_ignore_ascii_case(&l.feeder));
        let afc = sp
            .mep
            .panel_schedules
            .iter()
            .find(|p| p.panel.eq_ignore_ascii_case(&e.source_panel))
            .and_then(|p| p.header.get("afc value"))
            .and_then(|v| v.replace([',', 'A', 'a'], "").trim().parse::<f64>().ok());
        // A branch circuit's wire (copper) where a panel schedule feeds it.
        let wire = branch_wire.get(&l.tag).filter(|w| !w.is_empty());
        let conductors = ft.map(|t| (t.size.as_str(), t.material.as_str())).or(wire.map(|w| (w.as_str(), "cu")));
        for c in equipsub::check(&e, conductors, afc, &rule) {
            conflicts_all.push((l.tag.clone(), c));
        }
        // An approved submittal's values are what is built; not one sent back: the drawings' stay.
        let sent_back = e.status.to_ascii_lowercase().contains("resubmit") || e.status.to_ascii_lowercase().contains("rejected");
        if !sent_back {
            equipsub::correct(&mut e, conductors, &rule);
        }
        // Around it on its plans (Q6646): its disconnect within sight, the service receptacle and
        // data connection its submittal asks for; what is missing is built beside it.
        if equipsub::has_data(&e) {
            let lacks = equipsub::lacking(&sp, &e, &rule, &disc);
            if !lacks.is_empty() {
                conflicts_all.extend(equipsub::lack_conflicts(&e, &lacks, &rule).into_iter().map(|c| (l.tag.clone(), c)));
                if !sent_back {
                    let circuit = branch_row.get(&l.tag).map(|r| r.1.clone());
                    built_lacks.extend(equipsub::build_lacking(sp, &e, &lacks, circuit.as_deref(), &rule));
                }
                lacks_of.insert(l.tag.clone(), lacks);
            }
        }
        rows.push(e);
    }
    Ok(())
}

/// Equipment connections looked at, at most.
pub(super) const MAX_EQUIPMENT_LOADS: usize = 200;

/// The PDFs under `p` (a file, or a folder searched down a few levels), at most a few thousand.
pub(super) fn all_pdfs(p: &std::path::Path, out: &mut Vec<String>, depth: usize) {
    if out.len() >= 5_000 || depth > 6 {
        return;
    }
    if p.is_file() {
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) {
            out.push(p.to_string_lossy().to_string());
        }
        return;
    }
    let Ok(rd) = std::fs::read_dir(p) else { return };
    let mut entries: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for e in entries {
        all_pdfs(&e, out, depth + 1);
    }
}

/// A question for the agent: the electrical data of a load whose submittal is scanned (no text),
/// with the files to read; answered, the build checks the drawings against it. Its default keeps
/// the drawings' values, so a job on its own goes on.
pub(super) fn equipment_question(job: &mut GuidedJob, tag: &str, e: &cadaddy_walk3d::EquipmentElectrical, files: &[String]) {
    let text = format!("{EQUIP_QUESTION}{tag}");
    if job.stages.iter().flat_map(|st| &st.questions).any(|q| q.question.starts_with(&text)) {
        return;
    }
    let qid = job.next_qid(StageName::BimBuild);
    let q = Question {
        id: qid,
        stage: StageName::BimBuild,
        question: format!(
            "{text}: its submittal is scanned (no text). Read its electrical data from {} (the latest approved revision; the data sheet: volts/phase, nameplate or full-load amps, minimum circuit amps, the most protection it allows and fuse class, acceleration amps, HP/kW, the controller's SCCR; its notes: copper conductors only, the least wire size, a disconnect on or in the unit, a service receptacle or a data connection it asks for) and answer {{volts, phase, nameplate_a, fla, mca, max_ocpd_a, fuse_class, accel_a, hp, kw, sccr_a, copper_only, min_wire, unit_disconnect, needs_receptacle, needs_data, source: \"<file> p.<n>\"}}. The drawings give it {} on feeder {} from {}.",
            files.join("; "),
            if e.drawing_ocpd.is_empty() { "no protection read" } else { &e.drawing_ocpd },
            if e.feeder.is_empty() { "?" } else { &e.feeder },
            if e.source_panel.is_empty() { "?" } else { &e.source_panel }
        ),
        why: "An equipment connection follows its approved submittal: protection, conductors and the controller's short-circuit rating are checked against it".into(),
        choices: vec!["Keep the drawings' values".into()],
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: None,
            at: None,
            values: Some(json!({"equipment": tag, "files": files, "drawings": {"ocpd": e.drawing_ocpd, "feeder": e.feeder, "source": e.source_panel}})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some("Keep the drawings' values".into()),
        answer_schema: Some(json!({"type": "object", "properties": {
            "volts": {"type": "number"}, "phase": {"type": "number"}, "nameplate_a": {"type": "number"}, "fla": {"type": "number"}, "mca": {"type": "number"},
            "max_ocpd_a": {"type": "number"}, "fuse_class": {"type": "string"}, "accel_a": {"type": "number"}, "hp": {"type": "number"}, "kw": {"type": "number"},
            "sccr_a": {"type": "number"}, "copper_only": {"type": "boolean"}, "min_wire": {"type": "string"}, "unit_disconnect": {"type": "boolean"},
            "needs_receptacle": {"type": "boolean"}, "needs_data": {"type": "boolean"}, "source": {"type": "string"}}})),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Completeness,
    };
    job.add_question_to_worklist(&q);
    if let Some(st) = job.stage_mut(StageName::BimBuild) {
        st.questions.push(q);
    }
}

/// Gear submittals read, at most.
pub(super) const MAX_GEAR_SUBMITTALS: usize = 40;

/// What a gear question begins with (its tag follows), for its answer to be learned.
pub(super) const GEAR_QUESTION: &str = "Gear size: ";

/// A question for the agent: the size (and conduit entry) of gear the documents give but the job
/// couldn't read, with where to look; answered, the build lays the gear out with it. Its default
/// leaves the gear unplaced, so a job running on its own goes on.
pub(super) fn gear_question(job: &mut GuidedJob, tag: &str, pages: Vec<String>, files: &[String]) {
    let text = format!("{GEAR_QUESTION}{tag}");
    let asked = job.stages.iter().flat_map(|st| &st.questions).any(|q| q.question.starts_with(&text));
    if asked {
        return;
    }
    let qid = job.next_qid(StageName::BimBuild);
    let look = if pages.is_empty() { files.join("; ") } else { pages.join("; ") };
    let q = Question {
        id: qid,
        stage: StageName::BimBuild,
        question: format!(
            "{text}: its box size isn't in a table the job reads. Read it from {look} (its elevation or dimension drawing) and answer {{height_in, width_in, depth_in, feed: \"top\"|\"bottom\", top_entry_in?: [w, d], bottom_entry_in?: [w, d]}}"
        ),
        why: "The electrical room is laid out and each piece of gear checked (entry plates, lugs, working space) from its size; without it the gear stays out of the model".into(),
        choices: vec!["Leave unplaced".into()],
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: None,
            at: None,
            values: Some(json!({"panel": tag, "pages": pages, "files": files})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some("Leave unplaced".into()),
        answer_schema: Some(json!({"type": "object", "properties": {
            "height_in": {"type": "number"}, "width_in": {"type": "number"}, "depth_in": {"type": "number"},
            "feed": {"type": "string"}, "top_entry_in": {"type": "array"}, "bottom_entry_in": {"type": "array"}}})),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Completeness,
    };
    job.add_question_to_worklist(&q);
    if let Some(st) = job.stage_mut(StageName::BimBuild) {
        st.questions.push(q);
    }
}
