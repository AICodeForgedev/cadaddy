//! MEP runs: the MEP read stage, the load and value steps, routes and pathways, feeders and the
//! new MEP built (the gear, site work, underground and equipment steps have files of their own).

use super::*;
use cadaddy_mepfix::key;

/// The line-type codes the set's plumbing legends give (Q6872: `—— D —— CONDENSATE LINE (D)`,
/// [`crate::cmd::linelegend`]): read off its plumbing sheets, the plans in the job's drawing and the
/// others read again from their files. None for a set with no plumbing plan.
pub(crate) fn plumbing_line_legend(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> crate::cmd::linelegend::LineLegend {
    if !job_sheet_refs(job).iter().any(|r| r.reads(cadaddy_walk3d::MepKind::Pipe)) {
        return crate::cmd::linelegend::LineLegend::default();
    }
    let legend = crate::cmd::linelegend::read_pages(&discipline_pages(d, job, "P"));
    if !legend.is_empty() {
        progress_line(&format!("  the plumbing legend's line types: {}", legend.said()));
    }
    legend
}

/// The piping legend line types ([`super::mep::linetypes::read_legend`]) of the set's plumbing
/// and combined MEP sheets that aren't plans and that the job's drawing doesn't hold (a legend
/// sheet: `PLUMBING SYMBOLS LEGEND`), each read again from its page (Q6891).
pub(crate) fn set_pipe_legend(job: &GuidedJob) -> Vec<super::mep::linetypes::LegendLine> {
    let loaded: BTreeSet<String> = job_sheet_refs(job).iter().map(|r| r.number.split('/').next().unwrap_or("").trim().to_ascii_uppercase()).collect();
    let piping = |number: &str, discipline: &str, kind: &str, title: &str| {
        !loaded.contains(&number.trim().to_ascii_uppercase())
            && !kind.contains("plan")
            && (discipline.eq_ignore_ascii_case("P")
                || cadaddy_mepfix::sheet_facts::combined_mech_plumbing(number, title)
                || cadaddy_mepfix::sheet_facts::combined_mech_plumbing(discipline, ""))
    };
    let mut out: Vec<super::mep::linetypes::LegendLine> = Vec::new();
    for (_, d) in pages_where(job, &piping) {
        for l in super::mep::linetypes::legend_of(&d) {
            if !out.contains(&l) {
                out.push(l);
            }
        }
    }
    out
}

/// Run the MEP read stage: ducts on each mechanical plan and pipes on each plumbing plan of
/// the set (never on the other sheets), each on its sheet's level; a per-trade summary and a
/// question for each plan that read nothing.
pub(super) fn run_mep_read_stage(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    ensure_sheets_loaded(s, job)?;
    let refs = job_sheet_refs(job);
    let upf = job_units_per_foot(s);
    // The line types the set's plumbing legend letters (Q6872: `—— D —— CONDENSATE LINE (D)`),
    // and the piping legend line types of the set's plumbing (and combined MEP) sheets the job
    // doesn't load (Q6891): a plan whose lines carry only sizes is typed by them.
    let legend = plumbing_line_legend(s.doc()?, job);
    let line_types = set_pipe_legend(job);
    let read = super::printmep::read_sheets_with(s.doc()?, &refs, upf, None, &legend, &line_types, None);
    // The plans' drainage read too small to be drainage, built as what it is (Q6872): the log
    // says so, each run keeping what was read beside it.
    for w in
        read.warnings.iter().filter(|w| read.mep.runs.iter().any(|r| r.corrections.iter().any(|c| c.key == key::SYSTEM && w.contains(&c.design))))
    {
        progress_line(&format!("  {w}"));
    }
    // Each plumbing plan's self-check (pipe on its pipe pen over a screened background).
    for c in read.sheets.iter().filter_map(|r| r.pen_check.as_deref()) {
        progress_line(&format!("  {c}"));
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
    if marks.untyped_ft > 0.0 {
        progress_line(&format!(
            "  plumbing plans' lines no line type, tag or rule could give a service they can be, left untyped: {:.1} ft",
            marks.untyped_ft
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

    // Each plan that read nothing: a question with the sheet. A combined plan read for both
    // trades (Q6947) is one plan: no question when it read either trade (an MEP roof plan's gas
    // and no duct), one when it read neither.
    let read_some = |r: &super::printmep::SheetRead| read.sheets.iter().any(|o| o.sheet == r.sheet && o.level == r.level && o.runs > 0);
    let mut asked: Vec<(&str, &str)> = Vec::new();
    let empty = read.sheets.iter().filter(|r| r.runs == 0 && !read_some(r)).filter(|r| {
        let key = (r.sheet.as_str(), r.level.as_str());
        let first = !asked.contains(&key);
        asked.push(key);
        first
    });
    for r in empty.take(MAX_QUESTIONS_PER_STAGE) {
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
        "occupancy": v["occupancy"], "service": {key::PANEL: svc["panel"], "demand_va": svc["demand_va"], "demand_a": svc["demand_a"], "rating_a": svc["rating_a"],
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
        let over = if sc[key::KIND] == "feeder" {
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
        match s.execute("conduit.takeoff", &json!({"group_by": [key::LEVEL, "area", "circuit"], "file": file, "force": true})) {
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
