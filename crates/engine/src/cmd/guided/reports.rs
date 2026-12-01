//! Reports: job status, report, warnings, summaries and the takeoff/estimate/clash stages.

use super::*;
use cadaddy_mepfix::key;

/// How far outside its level's shell (feet) a placed point may still be: what is mounted on the
/// building's outside walls or stands by them.
/// The runs no registration placed, by (an estimated route's piece, sheet on level): the job's
/// progress lines and its `left_out` entries. An estimated circuit route's pieces (chained through
/// the circuit's tags, drawn on no print) are said apart from the drawn runs, so a count of
/// unplaced runs is never read as drawn work left out.
pub(super) fn unplaced_runs_report(
    unplaced: &BTreeMap<(bool, String), (usize, f64)>,
    why: &BTreeMap<(bool, String), String>,
) -> (Vec<String>, Vec<Value>) {
    let mut lines = Vec::new();
    for (est, what) in [(false, "MEP runs"), (true, "estimated circuit route pieces (drawn on no print)")] {
        let list: Vec<String> = unplaced.iter().filter(|((e, _), _)| *e == est).map(|((_, k), (n, ft))| format!("{k}: {n} ({ft:.0} ft)")).collect();
        if !list.is_empty() {
            lines.push(format!("  {what} not placeable by sheet: {}", list.join(", ")));
        }
    }
    let out = unplaced
        .iter()
        .map(|((est, k), (n, ft))| {
            json!({
                "what": if *est { "estimated_circuit_routes" } else { "mep_runs" },
                "where": k,
                "count": n,
                "feet": (ft * 10.0).round() / 10.0,
                "why": if *est {
                    "pieces of an estimated circuit route (drawn on no print: chained through the circuit's tags) where no registration of their level places them (another level's view of a several-level sheet, or tags off the building): kept out of the model; the router routes the circuit from its devices, or lists it as unrouted or as a feeder".to_string()
                } else {
                    // Its sheet's registration and the view its first run lies in (Q6679).
                    format!("{} (nor is it a typical room's view), not drawn at the sheet's coordinates", why.get(&(*est, k.clone())).map_or(
                        "no registration puts this sheet's view onto its level's architectural plan: kept out of the model",
                        String::as_str
                    ))
                },
            })
        })
        .collect();
    (lines, out)
}

pub(super) const SHELL_REACH_FT: f64 = 5.0;

/// Run takeoff stage — calls the model takeoff (by level and trade), not the 2D layer count.
/// The 2D layer count remains available as an explicit `takeoff.layers` tool.
pub(super) fn run_takeoff(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    ensure_sheets_loaded(s, job)?;
    let mut result = s.execute("bim.takeoff", &json!({"group_by": key::LEVEL}))?;

    // Collect the trades and levels reported by the model takeoff.
    let lines_arr = result.get("lines").and_then(Value::as_array);
    let line_count = lines_arr.map_or(0, Vec::len);
    let trades: std::collections::BTreeSet<String> =
        lines_arr.into_iter().flat_map(|a| a.iter()).filter_map(|l| l["trade"].as_str().filter(|t| !t.is_empty()).map(str::to_string)).collect();
    let levels: Vec<Value> = result.get("levels").and_then(Value::as_array).cloned().unwrap_or_default();

    result["summary"] = json!({
        "line_count": line_count,
        "trades": trades,
        "levels": levels,
    });
    // Conduit, wire, boxes and fittings by level and circuit (Q6007).
    let by_circuit = s
        .execute("bim.takeoff", &json!({"group_by": "circuit", "filter": {"trade": "electrical"}, "keep": false}))
        .ok()
        .and_then(|t| t.get("lines").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    let (circuits, conduit_ft, wire_ft) = circuit_summary(&by_circuit);
    result["summary"]["conduit_ft"] = json!(super::printmep::r1(conduit_ft));
    result["summary"]["wire_ft"] = json!(super::printmep::r1(wire_ft));
    result["circuits"] = json!(circuits);
    if !job.circuits.is_empty() && conduit_ft <= 0.0 {
        job.add_finding(
            StageName::Takeoff,
            "The circuits read have no conduit in the takeoff",
            "the electrical plans gave circuits but the model's conduit came to 0 ft",
            3,
            vec!["Re-run the mep_read and bim_build stages".into()],
            None,
            false,
        );
    }

    // MUST 4: takeoff with 0 lines is a finding, never silently Done.
    if line_count == 0 {
        job.add_finding(
            StageName::Takeoff,
            "Takeoff produced 0 line items",
            "A takeoff with no line items indicates that earlier stages (rooms, devices, BIM) \
             may not have detected enough data to generate quantities",
            4,
            vec!["Review rooms and devices stages for 0-count findings".into(), "Check that BIM build produced elements".into()],
            None,
            false,
        );
    }

    job.audit("stage_run", "pipeline", None, Some(StageName::Takeoff), Some(json!({"line_count": line_count, "trades": &trades, "levels": &levels})));
    Ok(result)
}

/// The takeoff's electrical lines (grouped by circuit) per level and circuit: conduit feet,
/// wire feet by size, boxes and fittings; and the conduit and wire totals (every line's).
pub(super) fn circuit_summary(lines: &[Value]) -> (Vec<Value>, f64, f64) {
    let mut by: BTreeMap<(String, String), Value> = BTreeMap::new();
    let (mut conduit, mut wire) = (0.0, 0.0);
    for l in lines {
        let (cat, qty) = (l["category"].as_str().unwrap_or_default(), l["qty"].as_f64().unwrap_or(0.0));
        match cat {
            "conduit" => conduit += qty,
            "wire" => wire += qty,
            _ => {}
        }
        let Some(c) = l["circuit"].as_str().filter(|c| !c.is_empty()) else { continue };
        let level = l[key::LEVEL].as_str().unwrap_or_default().to_string();
        let e = by.entry((level.clone(), c.to_string())).or_insert_with(
            || json!({key::LEVEL: level, key::CIRCUIT: c, "conduit_ft": 0.0, "wire_ft": {}, "boxes": 0.0, "fittings": 0.0, "devices": 0.0}),
        );
        let add = |v: &Value| json!(super::printmep::r1(v.as_f64().unwrap_or(0.0) + qty));
        match cat {
            "conduit" => e["conduit_ft"] = add(&e["conduit_ft"]),
            "wire" => {
                let size = l["size"].as_str().unwrap_or_default().to_string();
                e["wire_ft"][&size] = add(&e["wire_ft"][&size]);
            }
            "boxes" => e["boxes"] = add(&e["boxes"]),
            "conduit fittings" => e["fittings"] = add(&e["fittings"]),
            "devices" | "fixtures" => e["devices"] = add(&e["devices"]),
            _ => {}
        }
    }
    (by.into_values().collect(), conduit, wire)
}

/// Run estimate stage.
pub(super) fn run_estimate(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    let result = s.execute("estimate.status", &json!({}))?;
    job.audit("stage_run", "pipeline", None, Some(StageName::Estimate), None);
    Ok(result)
}

/// Run clash detection stage; for the `sequence` goal, the construction sequence after it.
pub(super) fn run_clash(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    // Clash detection through BIM validation.
    let result = s.execute("validate.clash", &json!({}));
    let mut out = match result {
        Ok(v) => {
            job.audit("stage_run", "pipeline", None, Some(StageName::Clash), None);
            v
        }
        Err(e) => {
            // Clash detection may not be available.
            job.audit("stage_error", "pipeline", None, Some(StageName::Clash), Some(json!({"error": e.to_string()})));
            json!({"error": e.to_string(), "note": "Clash detection not available; skipping."})
        }
    };
    if job.goal == JobGoal::Sequence {
        let seq = s.execute("schedule.build", &json!({}))?;
        let conflicts = s.execute("schedule.conflicts", &json!({})).unwrap_or_else(|e| json!({"error": e.to_string()}));
        job.audit("stage_run", "pipeline", None, Some(StageName::Clash), Some(json!({"sequence": seq["activities"], "span": seq["span"]})));
        let mut summary = seq;
        if let Some(m) = summary.as_object_mut() {
            m.remove("list");
        }
        if !out.is_object() {
            out = json!({"clash": out});
        }
        out["sequence"] = summary;
        out["sequence_conflicts"] = json!({"by_kind": conflicts["by_kind"], "ok": conflicts["ok"]});
    }
    Ok(out)
}

/// `job.status` — current job status (returns `{running: false}` when no job exists).
pub(super) fn cmd_status(s: &mut Session, _p: &Value) -> Result<Value> {
    match load_job(s)? {
        Some(job) => {
            let stats = model_stats_from_session(s);
            let mut status = job_status_value(&job, stats.as_ref());
            add_inconsistencies(s, &job, &mut status);
            Ok(status)
        }
        None => Ok(json!({"running": false, "hint": "no job running — start one with job.start {pdfs, goal}"})),
    }
}

/// `job.explain {stage}` — explain what a stage does and its current state.
pub(super) fn cmd_explain(s: &mut Session, p: &Value) -> Result<Value> {
    let stage_label = p.get("stage").and_then(Value::as_str).unwrap_or("");
    // Before a job starts, an agent can still ask what the stages do.
    let Some(job) = load_job(s)? else {
        let pick = |n: &StageName| json!({"stage": n.label(), "description": n.description(), "status": "NotStarted"});
        return Ok(match StageName::ALL.iter().find(|n| n.label() == stage_label) {
            Some(n) => {
                let mut v = pick(n);
                v["note"] = json!("no job running yet — job.start {pdfs} starts one");
                v
            }
            None => {
                json!({"stages": StageName::ALL.iter().map(pick).collect::<Vec<_>>(), "note": "no job running yet — job.start {pdfs} starts one"})
            }
        });
    };

    let stage = job.stages.iter().find(|st| st.name.label() == stage_label);
    match stage {
        Some(st) => Ok(json!({
            "stage": st.name.label(),
            "description": st.name.description(),
            "status": format!("{:?}", st.status),
            "questions_total": st.questions.len() + st.verify.len() + st.completeness.len(),
            "questions_answered": st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter()).filter(|q| q.answer.is_some()).count(),
            "questions_pending": st.unanswered().len(),
            "result": st.result,
            "error": st.error,
        })),
        None => {
            let stages: Vec<Value> = job
                .stages
                .iter()
                .map(|st| {
                    json!({
                        "stage": st.name.label(),
                        "description": st.name.description(),
                        "status": format!("{:?}", st.status),
                    })
                })
                .collect();
            Ok(json!({"stages": stages, "note": "Provide a stage name to get details."}))
        }
    }
}

/// `job.rules` — list learned project rules.
pub(super) fn cmd_rules(s: &mut Session, _p: &Value) -> Result<Value> {
    let job = load_job(s)?.ok_or_else(|| bad("job.rules", "no job running"))?;
    let rules: Vec<Value> = job
        .rules
        .iter()
        .map(|r| {
            json!({
                "key": r.key,
                "value": r.value,
                "from_question": r.from_question,
                "stage": r.stage,
                "auto_applied": r.auto_applied,
            })
        })
        .collect();
    Ok(json!({"rules": rules, "count": rules.len(), "word_lists": super::wordrules::report_json()}))
}

/// Q6021 MUST 3: warnings the report raises when the job is done but something is off.
pub(super) fn job_warnings(job: &GuidedJob, stats: Option<&ModelStats>) -> Vec<Value> {
    let mut w: Vec<Value> = Vec::new();

    // 0 rooms.
    let rooms_stage = job.stage(StageName::Rooms);
    let room_count = rooms_stage.and_then(|st| st.result.as_ref()).and_then(|r| r.get("count")).and_then(Value::as_u64).unwrap_or(0);
    if rooms_stage.is_some_and(|st| st.status == StageStatus::Done) && room_count == 0 {
        w.push(json!({"warning": "0 rooms", "detail": "The rooms stage finished with 0 rooms in the model"}));
    }

    // Devices not placed in the model.
    let devices_stage = job.stage(StageName::Devices);
    if devices_stage.is_some_and(|st| st.status == StageStatus::Done) && job.devices.is_empty() {
        w.push(json!({"warning": "devices not in model", "detail": "The devices stage ran but 0 devices were placed in the model"}));
    }

    // Estimate $0 or unpriced.
    let estimate_stage = job.stage(StageName::Estimate);
    if let Some(est) = estimate_stage.filter(|st| st.status == StageStatus::Done) {
        let total = est.result.as_ref().and_then(|r| r.get("total")).and_then(Value::as_f64).unwrap_or(0.0);
        let unpriced = est.result.as_ref().and_then(|r| r.get("unpriced")).and_then(Value::as_u64).unwrap_or(0);
        if total <= 0.0 {
            w.push(json!({"warning": "estimate $0", "detail": "The estimate total is $0"}));
        }
        if unpriced > 0 {
            w.push(json!({"warning": "unpriced items", "detail": format!("{unpriced} line(s) have no price")}));
        }
    }

    // Plan sheets the import couldn't read (Q6382).
    if !job.unread_sheets.is_empty() {
        let list = job.unread_sheets.iter().take(MAX_QUESTIONS_PER_STAGE).cloned().collect::<Vec<_>>().join("; ");
        w.push(json!({"warning": "sheets could not be read", "detail": format!("{} plan sheet(s) could not be read and are not built: {list}", job.unread_sheets.len())}));
    }

    // MEP sheets not registered (plan sheets not loaded/built).
    let not_built = not_built_sheets(job);
    if !not_built.is_empty() {
        w.push(json!({"warning": "sheets not built", "detail": not_built.join("; ")}));
    }

    // Plans imported at paper size (Q6323): nothing on them can be measured.
    let paper: Vec<&str> = job.sheet_scales.iter().filter(|sc| sc.plan_at_paper_size()).map(|sc| sc.sheet.as_str()).collect();
    if !paper.is_empty() {
        w.push(json!({"warning": "plans at paper size", "detail": format!("{} plan sheet(s) with no scale read (no scale note, no dimension strings that agree): {}", paper.len(), paper.join("; "))}));
    }
    // Plans read at another scale than the set's other plans (Q6395).
    let off = plans_off_set_scale(&job.sheet_scales);
    if !off.is_empty() {
        w.push(json!({"warning": "plan scale differs from the set", "detail": format!("{} plan sheet(s): {}", off.len(), off_set_scale_list(&off))}));
    }

    // Inputs a sprinklered building needs that the job wasn't given (Q6739).
    for m in missing_inputs(job) {
        let offered: Vec<&str> = m["offered"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let found = if offered.is_empty() { String::new() } else { format!("; found in the project folder, not given: {}", offered.join("; ")) };
        let deferred = m["deferred_submittal"].as_str().map(|d| format!(", a deferred submittal ({d})")).unwrap_or_default();
        w.push(json!({
            "warning": "missing input",
            "input": m["input"],
            "detail": format!(
                "{} needed: the documents require sprinklers ({}){deferred}, and no {} plan or shop drawing was given, so none is modelled{found}",
                m["input"].as_str().unwrap_or(""),
                m["required_by"].as_str().unwrap_or(""),
                m["trade"].as_str().unwrap_or(""),
            ),
        }));
    }

    // Auto-guard rejections (Q6021).
    let rejected: Vec<String> = job
        .stages
        .iter()
        .flat_map(|st| st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter()))
        .filter(|q| q.answered_by.as_deref() == Some("auto_guard"))
        .map(|q| q.question.clone())
        .collect();
    if !rejected.is_empty() {
        w.push(json!({"warning": "auto-guard rejections", "count": rejected.len(), "detail": format!("{} rejected: {}", rejected.len(), rejected.join("; "))}));
    }
    // Always-asked questions an unattended job assumed with their default (Q6668).
    let assumed = assumed_questions(job);
    if !assumed.is_empty() {
        let said: Vec<String> =
            assumed.iter().map(|q| format!("{} → {}", q["question"].as_str().unwrap_or(""), q["assumed"].as_str().unwrap_or(""))).collect();
        w.push(json!({
            "warning": "assumed in auto mode",
            "count": assumed.len(),
            "detail": format!("{} question(s) a person is always asked, answered with their default to finish unattended, for review: {}", assumed.len(), said.join("; ")),
        }));
    }

    // Elements from the saved model: zero only from a count that saw all of it (Q6270).
    if let Some(ms) = stats {
        if !ms.complete {
            w.push(json!({
                "warning": "element count incomplete",
                "detail": format!("counted the first {} drawing objects; incomplete: {} elements found so far", ms.scanned, ms.total()),
            }));
        } else if ms.total() == 0 {
            w.push(json!({"warning": "0 elements in model", "detail": "The building model has 0 elements"}));
        }
    }
    w
}

/// The inputs the job needs and wasn't given (Q6739): a sprinklered building's sprinkler shop
/// drawings when no fire protection plan or shop drawing was read.
pub(super) fn missing_inputs(job: &GuidedJob) -> Vec<Value> {
    job.stage(StageName::MepRead)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.pointer("/fire_protection/missing_input"))
        .filter(|v| v.is_object())
        .cloned()
        .into_iter()
        .collect()
}

/// What the job found to ask before building (Q6619): the open RFIs of the model it built by the
/// build step they block, the requirements' measure over the model's objects (each object kind's
/// requirements, the objects each looked at and left open), and the documents' pass before the
/// build. Before anything is built it says so.
pub(super) fn inconsistencies(s: &Session, job: &GuidedJob) -> Value {
    let documents = job
        .stage(StageName::MepRead)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("requirements"))
        .cloned()
        .or_else(|| {
            job.stage(StageName::Devices).is_some_and(|st| st.status == StageStatus::Done).then(|| super::requirements::documents_pass(&job.devices))
        })
        .unwrap_or(Value::Null);
    let built = super::bspec::current(s, "job").ok().filter(|(_, stored)| *stored).map(|(sp, _)| sp);
    let mut v = match &built {
        Some(sp) => super::requirements::report(s.doc().ok(), sp, job.requirements.as_ref()),
        None => json!({"headline": "nothing built yet: the build raises what it can't complete from the documents", "open": Value::Null}),
    };
    let model_built = job.stage(StageName::BimBuild).is_some_and(|st| st.status == StageStatus::Done);
    if model_built && job.requirements.is_none() {
        v["requirements_note"] =
            json!("the model was built before its objects were checked against their requirements: rfi.read {apply: true} checks them now");
    }
    v["levels"] = json!(built.as_ref().map_or(0, |sp| sp.levels.len()));
    v["documents"] = documents;
    v
}

/// Q6619 point 5: a set of several storeys built with nothing open at all is itself an error in
/// the report (the checks found nothing to look at, or did not run), never "clean".
pub(super) fn inconsistency_warning(job: &GuidedJob, inc: &Value) -> Option<Value> {
    let built = job.stage(StageName::BimBuild).is_some_and(|st| st.status == StageStatus::Done);
    let levels = inc["levels"].as_u64().unwrap_or(0);
    if !built || levels < 2 || inc["open"].as_u64() != Some(0) {
        return None;
    }
    let ran = inc.pointer("/requirements/ran").and_then(Value::as_u64).unwrap_or(0);
    let of = inc.pointer("/requirements/requirements").and_then(Value::as_u64).unwrap_or(0);
    Some(json!({
        "warning": "no inconsistencies found",
        "detail": format!("a {levels}-storey set built with nothing to ask: {ran} of {of} requirements ran over {} objects; a real set always leaves something open, so look at what the checks saw", inc.pointer("/requirements/objects_checked").cloned().unwrap_or(json!(0))),
    }))
}

/// The status with the job's inconsistencies: the headline first thing to read, the warning
/// when a built set has none.
pub(super) fn add_inconsistencies(s: &Session, job: &GuidedJob, v: &mut Value) {
    let inc = inconsistencies(s, job);
    if let Some(w) = inconsistency_warning(job, &inc) {
        match v.get_mut("warnings").and_then(Value::as_array_mut) {
            Some(a) => a.push(w),
            None => v["warnings"] = json!([w]),
        }
        if v["status"] == "done" {
            v["status"] = json!("done_with_warnings");
        }
    }
    v["headline"] = inc["headline"].clone();
    v["inconsistencies"] = json!({"headline": inc["headline"], "open": inc["open"], "high": inc["high"], "by_step": inc["by_step"]});
}

/// Q6021 MUST 3: "done" vs "done_with_warnings".
pub(super) fn done_status(job: &GuidedJob, warnings: &[Value]) -> &'static str {
    if job.stages.iter().any(|st| st.status == StageStatus::Error) {
        "error"
    } else if job.cancelled.is_some() {
        "cancelled"
    } else if !job.is_done() {
        "in_progress"
    } else if warnings.is_empty() {
        "done"
    } else {
        "done_with_warnings"
    }
}

/// `job.report` — final report (md + json).
pub(super) fn cmd_report(s: &mut Session, _p: &Value) -> Result<Value> {
    let job = load_job(s)?.ok_or_else(|| bad("job.report", "no job running"))?;

    let mut automatic = 0usize;
    let mut confirmed = 0usize;
    let mut assumed = 0usize;

    for stage in &job.stages {
        for q in stage.questions.iter().chain(stage.verify.iter()).chain(stage.completeness.iter()) {
            if q.answer.is_some() {
                if matches!(q.answered_by.as_deref(), Some("default" | "go_on" | ASSUMED)) {
                    automatic += 1;
                } else {
                    confirmed += 1;
                }
            } else {
                assumed += 1;
            }
        }
    }

    let stages_summary: Vec<Value> = job
        .stages
        .iter()
        .filter(|s| s.status != StageStatus::Skipped)
        .map(|st| {
            json!({
                "stage": st.name.label(),
                "status": format!("{:?}", st.status),
                "questions": st.questions.len() + st.verify.len() + st.completeness.len(),
                "answered": st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter()).filter(|q| q.answer.is_some()).count(),
            })
        })
        .collect();

    let stats = model_stats_from_session(s);
    let mut warnings = job_warnings(&job, stats.as_ref());
    // What to ask before building leads the report (Q6619).
    let inconsistencies = inconsistencies(s, &job);
    warnings.extend(inconsistency_warning(&job, &inconsistencies));
    let status = done_status(&job, &warnings);

    Ok(json!({
        "headline": inconsistencies["headline"],
        "inconsistencies": inconsistencies,
        "job_id": job.id,
        "goal": job.goal,
        "created": job.created,
        "pdfs": job.pdfs_path,
        // The document issue it was built from and when the source was last checked (Q6618).
        "documents": super::docsource::header(Some(s), Some(&job)),
        "done": job.is_done(),
        "status": status,
        "warnings": warnings,
        "missing_inputs": missing_inputs(&job),
        "progress": job.progress(),
        "stages": stages_summary,
        "totals": {
            "automatic": automatic,
            "confirmed": confirmed,
            "assumed": assumed,
        },
        "answers": answers_value(&job),
        "rules_learned": job.rules.len(),
        "audit_entries": job.audit.len(),
        "inventory": inventory_coverage(s),
        "completeness": completeness_summary(s),
        "not_built": not_built_sheets(&job).join("; "),
        "site_work": site_work_sheets(s, &job).join("; "),
        "placement": placement_summary(&job),
        "keynote_systems": keynote_summary(&job),
        "dampers": dampers_summary(&job),
        "unit_plumbing": unit_plumbing_summary(&job),
        "documented_objects": doc_objects_summary(&job),
        "windows": windows_summary(&job),
        "room_names": room_names_summary(&job),
        "property_coverage": s.doc().map(super::propuse::coverage).unwrap_or(Value::Null),
        "specifications": specs_report(&job),
        "sheet_scales": sheet_scales_report(&job),
        "sheet_index": super::sheetcheck::report(&job),
    }))
}

/// The report's specifications (Q6168): where they came from, the paths read and every section
/// the build read.
pub(super) fn specs_report(job: &GuidedJob) -> Value {
    let paths = job_specs(job);
    let note = if !job.spec_sections_read.is_empty() {
        format!("{} specification sections read", job.spec_sections_read.len())
    } else if paths.is_empty() {
        "no specification read".to_string()
    } else if job.stage(StageName::BimBuild).is_some_and(|st| st.status == StageStatus::Done) {
        "no section of the product divisions read from the specification".to_string()
    } else {
        "the build reads the specification".to_string()
    };
    // The divisions the manual points to drawing sheets for, and the sheets read as theirs.
    let sheets: Vec<Value> = job
        .spec_sheets
        .iter()
        .map(|d| {
            let read = job.spec_sections_read.iter().any(|r| r.ends_with(&format!("(sheet {})", d.sheet)));
            json!({"division": d.division, "title": d.title, "sheet": d.sheet, "read": read})
        })
        .collect();
    json!({"how": job.specs_how, "paths": paths, "sections_read": job.spec_sections_read, "division_sheets": sheets, "note": note})
}

// ─── Helpers ────────────────────────────────────────────────────────────────

pub(super) fn job_status_value(job: &GuidedJob, stats: Option<&ModelStats>) -> Value {
    let stages: Vec<Value> = job
        .stages
        .iter()
        .map(|st| {
            json!({
                "stage": st.name.label(),
                "status": format!("{:?}", st.status),
                "questions": st.questions.len() + st.verify.len() + st.completeness.len(),
                "unanswered": st.unanswered().len(),
                "elapsed_ms": st.elapsed_ms,
            })
        })
        .collect();

    let pending_worklist = job.worklist.iter().filter(|w| w.status == "pending").count();

    // Q5278 MUST 1: levels from the saved model when available.
    let levels: Value = match stats {
        Some(ms) => json!(ms.levels),
        None => index_count(job, "levels").map_or(Value::Null, |n| json!(n)),
    };
    let elements: Value = match stats {
        Some(ms) if !ms.elements_by_kind.is_empty() || !ms.complete => {
            json!({"total": ms.total(), "by_kind": ms.elements_by_kind, "count": ms.coverage()})
        }
        _ => Value::Null,
    };

    // Q6021 MUST 3: warnings and done_with_warnings status.
    let warnings = job_warnings(job, stats);
    let status = done_status(job, &warnings);

    // Q6037: auto-rejected questions count as open (they need resolution).
    let unanswered: usize = job.stages.iter().map(|s| s.unanswered().len()).sum();
    let (_, _, rejected_count, _) = answer_counts(job);
    let open_questions = unanswered + rejected_count;

    let mut v = json!({
        "job_id": job.id,
        "goal": job.goal,
        "progress": job.progress(),
        "done": job.is_done(),
        "status": status,
        "current_stage": job.current_stage().map(|s| s.name.label()),
        "stages": stages,
        "open_questions": open_questions,
        "findings": job.findings.len(),
        "worklist_pending": pending_worklist,
        "rules_learned": job.rules.len(),
        "elapsed_ms": job.stages.iter().filter_map(|st| st.elapsed_ms).sum::<u64>(),
        "checkpoint": job.checkpoint.as_ref().filter(|_| job.checkpoint_given || !job.is_done()),
        "sheets": index_count(job, "sheets"),
        "levels": levels,
        "elements": elements,
        "answers": answers_value(job),
        "links": job.links,
    });
    if job.is_done() {
        v["placement"] = placement_summary(job);
        v["keynote_systems"] = keynote_summary(job);
        v["dampers"] = dampers_summary(job);
        v["documented_objects"] = doc_objects_summary(job);
    }
    if !warnings.is_empty() {
        v["warnings"] = json!(warnings);
    }
    // Q6037: auto-rejected questions are listed as open with their reason.
    let rejected_qs: Vec<Value> = job
        .stages
        .iter()
        .flat_map(|st| st.questions.iter().chain(st.verify.iter()).chain(st.completeness.iter()))
        .filter(|q| q.answered_by.as_deref() == Some("auto_guard"))
        .map(|q| json!({"id": q.id, "question": q.question, "reason": "implausible default rejected by auto-guard", "default": q.default}))
        .collect();
    if !rejected_qs.is_empty() {
        v["rejected_questions"] = json!(rejected_qs);
    }
    let assumed_qs = assumed_questions(job);
    if !assumed_qs.is_empty() {
        v["assumed_questions"] = json!(assumed_qs);
    }
    if let Some(from) = job.rerun_held {
        v["rerun_held"] = json!(from.label());
    }
    // The stage that failed and why: the CLI exits non-zero on it.
    if let Some(st) = job.stages.iter().find(|st| st.status == StageStatus::Error) {
        v["error"] = json!({"stage": st.name.label(), "message": st.error.clone().unwrap_or_default()});
    }
    // Ended there, nothing open: terminal (Q6600).
    if let Some(stopped) = stopped_value(job) {
        v["stopped"] = stopped;
    }
    if let Some(at) = job.cancelled {
        v["cancelled"] = json!({"stage": at.label(), "note": "job.next goes on from there"});
    }
    // A paused job says what it is asking.
    if let Some(q) = job.next_question() {
        v["question"] = question_value(job, q);
    }
    // The project's documents: the issue it reads and whether the latest is confirmed (Q6618).
    if job.documents.is_some() {
        v["documents"] = super::docsource::header(None, Some(job)).unwrap_or(Value::Null);
    }
    v
}

/// How many sheets or levels the job's sheet index holds (none before classify).
pub(super) fn index_count(job: &GuidedJob, key: &str) -> Option<usize> {
    job.index.as_ref().and_then(|i| i.get(key)).and_then(Value::as_array).map(Vec::len)
}

/// Most drawing objects one element count looks at (Q6270). The model is already in memory, so
/// this only guards the time; it is far above any print set (a full building's prints import
/// over a million objects, and the built elements come after them).
pub(super) const MAX_STATS_SCAN: usize = super::validate::MAX_ENTITIES;

/// Model statistics from the saved drawing (Q5278 MUST 1).
pub(super) struct ModelStats {
    pub(super) levels: usize,
    pub(super) elements_by_kind: BTreeMap<String, usize>,
    /// Drawing objects the count looked at.
    pub(super) scanned: usize,
    /// Whether the count looked at every object of the model; when not, the counts are a floor
    /// and a zero means nothing (Q6270).
    pub(super) complete: bool,
}

impl ModelStats {
    pub(super) fn total(&self) -> usize {
        self.elements_by_kind.values().sum()
    }

    /// How the count was taken, for the report: complete, or how far it got.
    pub(super) fn coverage(&self) -> Value {
        if self.complete {
            json!({"complete": true, "scanned": self.scanned})
        } else {
            json!({"complete": false, "scanned": self.scanned, "note": format!("counted the first {} drawing objects; incomplete", self.scanned)})
        }
    }
}

/// Extract model statistics from the session's saved model.
pub(super) fn model_stats_from_session(s: &Session) -> Option<ModelStats> {
    let (sp, stored) = super::bspec::current(s, "job").ok()?;
    if !stored {
        return None;
    }
    let d = s.doc().ok()?;
    Some(model_stats(d, sp.levels.len(), MAX_STATS_SCAN))
}

/// The built elements of `d` by kind, looking at up to `cap` drawing objects. Imported print
/// linework comes before the built model, so the cap is on the whole scan and a count it cuts
/// short says so (Q6270: a 500,000-object cap saw only print linework and reported 0 elements).
pub(super) fn model_stats(d: &cadaddy_doc::Drawing, levels: usize, cap: usize) -> ModelStats {
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    let mut scanned = 0usize;
    for e in d.model.iter().take(cap) {
        scanned += 1;
        if let Some(part) = super::wallgen::made_as(e) {
            *by_kind.entry(part).or_default() += 1;
        }
    }
    ModelStats { levels, elements_by_kind: by_kind, scanned, complete: scanned >= d.model.len() }
}

pub(super) fn job_summary(s: &Session, job: &GuidedJob, stats: Option<&ModelStats>) -> Value {
    let mut results = json!({});
    for stage in &job.stages {
        if stage.status != StageStatus::Skipped {
            results[stage.name.label()] = json!({
                "status": format!("{:?}", stage.status),
                "questions_asked": stage.questions.len() + stage.verify.len() + stage.completeness.len(),
            });
        }
    }
    // Q5278 MUST 1: levels and element counts from the saved model, not session-local index.
    let levels: Value = match stats {
        Some(ms) => json!(ms.levels),
        None => index_count(job, "levels").map_or(Value::Null, |n| json!(n)),
    };
    let elements: Value = match stats {
        Some(ms) if !ms.elements_by_kind.is_empty() => {
            json!(ms.elements_by_kind.iter().map(|(k, v)| json!({key::KIND: k, "count": v})).collect::<Vec<_>>())
        }
        _ => Value::Null,
    };
    json!({
        "goal": job.goal,
        "stages_completed": job.stages.iter().filter(|s| s.status == StageStatus::Done).count(),
        "total_questions": job.stages.iter().map(|s| s.questions.len() + s.verify.len() + s.completeness.len()).sum::<usize>(),
        "rules_learned": job.rules.len(),
        "sheets": index_count(job, "sheets"),
        "levels": levels,
        "elements": elements,
        // Whether the element count saw the whole model (Q6270).
        "elements_count": stats.map_or(Value::Null, ModelStats::coverage),
        "answers": answers_value(job),
        // From the saved model, not the stage's own count.
        "devices": s.doc().map_or(Value::Null, super::readers::model_device_counts),
        "inventory": inventory_coverage(s),
        "completeness": completeness_summary(s),
        "placement": placement_summary(job),
        "keynote_systems": keynote_summary(job),
        "results": results,
        "documents": super::docsource::header(Some(s), Some(job)),
    })
}

/// The report's unit plumbing (Q6317): each unit type's plumbing set and every room off it, by
/// room; null before the build.
pub(super) fn unit_plumbing_summary(job: &GuidedJob) -> Value {
    job.stages
        .iter()
        .find(|st| st.name == StageName::BimBuild)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("devices"))
        .and_then(|d| d.get("unit_plumbing"))
        .cloned()
        .unwrap_or(Value::Null)
}

/// What the keynotes built (Q6146), per level: boxes by kind, conduit by size, rated
/// penetrations; each system's power and what the documents leave undecided.
/// What the build's damper step did (Q6182): its counts, dampers, power, fire alarm modules,
/// code check and takeoff, as the bim_build stage's result has them; null before.
pub(super) fn dampers_summary(job: &GuidedJob) -> Value {
    let Some(d) = job.stages.iter().find(|st| st.name == StageName::BimBuild).and_then(|st| st.result.as_ref()).and_then(|r| r.get("dampers")) else {
        return Value::Null;
    };
    let mut v = d.clone();
    if let Some(c) = v.get_mut("code_check").and_then(Value::as_array_mut) {
        c.truncate(50);
    }
    v
}

/// What the build's documented-objects step did (Q6192): its counts by kind and level, each
/// object with where it was read and its connection, what it proposed from notes and why other
/// notes built nothing; null before.
/// The report's windows (Q6311): per level and type, the window tags on the plans and the windows
/// built, the untyped windows and the tags with no window, with the totals.
/// The rooms stage's name candidates (Q6324): where room names were read, the texts kept and
/// those dropped by reason.
pub(super) fn room_names_summary(job: &GuidedJob) -> Value {
    job.stages
        .iter()
        .find(|st| st.name == StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("name_candidates"))
        .cloned()
        .unwrap_or(Value::Null)
}

pub(super) fn windows_summary(job: &GuidedJob) -> Value {
    let Some(rows) =
        job.stages.iter().find(|st| st.name == StageName::BimBuild).and_then(|st| st.result.as_ref()).and_then(|r| r["window_tags"].as_array())
    else {
        return Value::Null;
    };
    let sum =
        |key: &str| -> u64 { rows.iter().flat_map(|r| r[key].as_object().into_iter().flat_map(|m| m.values())).filter_map(Value::as_u64).sum() };
    let total = |key: &str| -> u64 { rows.iter().filter_map(|r| r[key].as_u64()).sum() };
    json!({
        "tagged": sum("tagged"),
        "built_typed": sum("built"),
        "untyped": total("untyped"),
        "tags_with_no_window": total("no_host_count"),
        "by_level": rows,
    })
}

pub(super) fn doc_objects_summary(job: &GuidedJob) -> Value {
    job.stages
        .iter()
        .find(|st| st.name == StageName::BimBuild)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("doc_objects"))
        .cloned()
        .unwrap_or(Value::Null)
}

pub(super) fn keynote_summary(job: &GuidedJob) -> Value {
    let Some(k) = job.stages.iter().find(|st| st.name == StageName::BimBuild).and_then(|st| st.result.as_ref()).and_then(|r| r.get("keynotes"))
    else {
        return Value::Null;
    };
    let power: serde_json::Map<String, Value> = k["systems"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(name, v)| {
                    let fed: Vec<Value> = v["parts"].as_array().into_iter().flatten().filter_map(|p| p.get(key::FED_FROM).cloned()).collect();
                    (name.clone(), json!(fed))
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "by_level": k["by_level"],
        "conduit_ft_by_size": k["conduit_ft_by_size"],
        "rated_penetrations": k["rated_penetrations"],
        key::FED_FROM: power,
        "undecided": k["undecided"],
    })
}

/// The object forms' fill (overall and per kind, the lowest required fields), when the build
/// made the project's forms (Q6173).
pub(super) fn completeness_summary(s: &Session) -> Value {
    let Ok(d) = s.doc() else { return Value::Null };
    if super::forms::stored(d).forms.is_empty() {
        return Value::Null;
    }
    let c = super::forms::completeness(d, &super::forms::Query::default());
    json!({
        "overall": c["overall"],
        "by_kind": c["kinds"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v["required_fill_pct"].clone())).collect::<serde_json::Map<_, _>>()).unwrap_or_default(),
        "next_work": c["next_work"],
        "more": "bim.completeness gives each kind's fields and levels"
    })
}

/// The print inventory's coverage (all, by trade, by sheet), when the build took one.
pub(super) fn inventory_coverage(s: &Session) -> Value {
    let Some(inv) = s.doc().ok().and_then(super::inventory::stored) else { return Value::Null };
    let v = inv.summary(true);
    json!({
        "coverage": v["coverage"],
        "coverage_by_read": v["coverage_by_read"],
        "by_trade": v["by_trade"],
        "by_sheet": v["by_sheet"],
        "sheets_not_read": v["sheets_not_read"],
        "sheets_end_read": v["sheets_end_read"],
        "sheets_unreadable": v["sheets_unreadable"],
        "more": "bim.inventory lists the marks"
    })
}

/// What the build kept out of the model and what it put outside the floors, each with why, and
/// where the devices' heights came from (Q6158): none until the build stage ran.
pub(super) fn placement_summary(job: &GuidedJob) -> Value {
    let Some(r) = job.stages.iter().find(|st| st.name == StageName::BimBuild).and_then(|st| st.result.as_ref()) else { return Value::Null };
    let db = r.get("deviceBuild").cloned().unwrap_or(Value::Null);
    json!({
        "left_out": r.get("left_out").cloned().unwrap_or(Value::Null),
        key::MISPLACED: r.get(key::MISPLACED).cloned().unwrap_or(Value::Null),
        "devices": {
            "heights_from": db.get("heights_from").cloned().unwrap_or(Value::Null),
            "defaults_by_kind": db.get("defaults_by_kind").cloned().unwrap_or(Value::Null),
            "fixture_defaults_by_type": db.get("fixture_defaults_by_type").cloned().unwrap_or(Value::Null),
            "in_wall": db.get("in_wall").cloned().unwrap_or(Value::Null),
            "no_wall": db.get("no_wall").cloned().unwrap_or(Value::Null),
            "no_wall_first": db.get("no_wall_first").cloned().unwrap_or(Value::Null),
            "sides": db.get("sides").cloned().unwrap_or(Value::Null),
        },
    })
}
