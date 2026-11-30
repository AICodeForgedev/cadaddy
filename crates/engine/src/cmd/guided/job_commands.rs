//! The job.* commands: job.start (and its resume), job.next, job.answer, job.mode, job.sheets, job.questions, job.worklist, job.undo.

use super::*;
use cadaddy_mepfix::key;

// ─── Command implementations ────────────────────────────────────────────────

/// `job.start {pdfs, goal}` — create and start a guided job.
/// One undo step however many commands the job runs: its stages draw through hundreds of
/// commands, and a step of each kept a copy of the drawing (gigabytes on a large set).
pub(super) fn cmd_start(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_start_inner(s, p))
}

pub(super) fn cmd_start_inner(s: &mut Session, p: &Value) -> Result<Value> {
    let pdfs = str_param(p, "pdfs").ok_or_else(|| bad("job.start", "`pdfs` (path) is required"))?;
    let goal_str = p.get("goal").and_then(Value::as_str).unwrap_or("estimate");
    let goal = JobGoal::from_str(goal_str)
        .ok_or_else(|| bad("job.start", format!("unknown goal '{goal_str}' — use cdy, bim, takeoff, estimate, clash or sequence")))?;

    // Check if a job already exists.
    if let Some(existing) = load_job(s)?
        && !existing.is_done()
    {
        // One an error stopped isn't running (Q6600): it says where it stopped and how to go on.
        if let Some(st) = existing.stopped_at() {
            let why: String = st.error.as_deref().unwrap_or("").chars().take(300).collect();
            return Err(bad(
                "job.start",
                format!(
                    "the job in this drawing stopped at {}: {why} — job.status says how to go on from it; another job starts in a new drawing (new)",
                    st.name.label()
                ),
            ));
        }
        let hint = if p.get("auto").and_then(Value::as_bool) == Some(true) && !existing.auto {
            "a job is already running — job.set_mode {auto: true} runs it on unattended (answers given are kept); job.status shows it"
        } else {
            "a job is already running — job.status shows it, job.set_mode {auto: true} runs it on unattended, or start a new drawing"
        };
        return Err(bad("job.start", hint));
    }

    let mut job = GuidedJob::new(pdfs, goal);
    // Left-over pictures of jobs cut off long ago go (Q6433).
    super::jobtemp::sweep_stale(s, &job.id);
    // Interactive unless asked: the job stops at each checkpoint for an answer.
    job.auto = p.get("auto").and_then(Value::as_bool).unwrap_or(false);
    // The sheet-index checkpoint (Q6517): stops for its packet unless told to go on; its page
    // pictures at `sheet_pictures` pixels a sheet inch (false: none).
    job.sheet_check = p.get("sheet_check").and_then(Value::as_bool).unwrap_or(true);
    job.sheet_picture_dpi = match p.get("sheet_pictures") {
        Some(Value::Bool(false)) => 0.0,
        Some(v) => match v.as_f64() {
            Some(d) if d.is_finite() && d > 0.0 => d.clamp(4.0, 150.0),
            _ => return Err(bad("job.start", "sheet_pictures is a number of pixels a sheet inch (4 to 150) or false")),
        },
        None => super::sheetcheck::DEFAULT_DPI,
    };
    // The answers channel (Q6836): the bar under which a sheet reading is asked about, and an
    // earlier job's answers to carry to this revision of the set.
    job.confidence_bar = match p.get("confidence_bar") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_f64() {
            Some(b) if b.is_finite() && (0.0..=1.0).contains(&b) => Some(b),
            _ => return Err(bad("job.start", "confidence_bar is a number from 0 (never ask) to 1 (ask on any flag)")),
        },
    };
    if let Some(from) = p.get("answers_from") {
        let path = from
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| bad("job.start", "answers_from is the path of an earlier job's drawing (.cdy) or job state (.json)"))?;
        job.carry_in = super::sheetanswers::read_earlier(path).map_err(|e| bad("job.start", e))?;
        job.carry_from = path.to_string();
    }
    job.submittals = match p.get("submittals") {
        Some(Value::String(one)) if !one.trim().is_empty() => vec![one.trim().to_string()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).take(64).collect(),
        _ => Vec::new(),
    };
    // `specs: false` (or "none"): the job goes on without one, as answering "none" does.
    job.specs_declined = matches!(p.get("specs"), Some(Value::Bool(false)))
        || p.get("specs").and_then(Value::as_str).is_some_and(|t| t.trim().eq_ignore_ascii_case("none"));
    job.specs = match p.get("specs") {
        _ if job.specs_declined => Vec::new(),
        Some(Value::String(one)) if !one.trim().is_empty() => vec![one.trim().to_string()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).take(64).collect(),
        _ => Vec::new(),
    };
    job.cost_db = p.get("cost_db").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    // The checkpoint: a path, false (none), else the default in the temporary folder.
    job.checkpoint = match p.get("checkpoint") {
        Some(Value::Bool(false)) => None,
        Some(Value::String(path)) if !path.trim().is_empty() => {
            let path = path.trim().to_string();
            // The caller's own drawing (or any file that isn't a job's checkpoint) is never
            // written over or removed.
            if std::path::Path::new(&path).exists() && !is_job_checkpoint(&path) {
                return Err(bad(
                    "job.start",
                    format!(
                        "checkpoint {path} is an existing file that is not a job checkpoint: the job would write over it. Give a new path (or a job's checkpoint to resume)"
                    ),
                ));
            }
            job.checkpoint_given = true;
            Some(path)
        }
        _ => default_checkpoint(&job.id),
    };
    job.prints_files = print_files(pdfs);
    job.prints_stamp = prints_stamp(&job.prints_files);
    // A job of these prints cut off before it finished goes on from its last stage: the same
    // prints by content, wherever they are now (`resume: "any"`: whatever they are).
    let any = match p.get("resume") {
        None | Some(Value::Null | Value::Bool(true)) => Some(false),
        Some(Value::Bool(false)) => None,
        Some(Value::String(v)) if v.trim().eq_ignore_ascii_case("any") => Some(true),
        Some(other) => return Err(bad("job.start", format!("resume is true, false or \"any\", not {other}"))),
    };
    let refresh = parse_refresh(p)?;
    // A checkpoint whose drawing another build read: the job starts again from the prints.
    let mut started_over: Option<Value> = None;
    if let Some(status) = resume_job(any, &mut job, pdfs, refresh, s, &mut started_over)? {
        return Ok(status);
    }
    let units_note = prints_units(s)?;
    if let Some(n) = &units_note {
        s.echo(format!("job: {n}"));
    }
    job.audit("job_start", "pipeline", None, None, Some(json!({"pdfs": pdfs, "goal": goal_str, "auto": job.auto, "units_note": units_note})));
    // The project the prints belong to: asked for its latest documents before they are read.
    super::docsource::attach(s, &mut job);

    // Run the pipeline until it pauses or finishes.
    advance_pipeline(s, &mut job)?;
    save_job(s, &job)?;

    let stats = model_stats_from_session(s);
    let mut status = job_status_value(&job, stats.as_ref());
    add_inconsistencies(s, &job, &mut status);
    if let Some(n) = units_note {
        status["units_note"] = json!(n);
    }
    if let Some(r) = started_over {
        status["resumed"] = json!(false);
        if let Some(n) = r.get("why").and_then(Value::as_str) {
            status["resume_note"] = json!(format!("the checkpoint {n}: the job started again from the prints, keeping its answers"));
        }
        status["refreshed"] = r;
    }
    Ok(status)
}

/// Resume a job from its checkpoint when asked to: the stages it holds kept, the refreshed ones run again, and its status said (a step of [`cmd_start_inner`]).
pub(super) fn resume_job(
    any: Option<bool>,
    job: &mut GuidedJob,
    pdfs: &str,
    refresh: Refresh,
    s: &mut Session,
    started_over: &mut Option<Value>,
) -> Result<Option<Value>> {
    if let Some(any) = any
        && let Some(path) = job.checkpoint.clone()
        && let Some(mut saved) = read_checkpoint(&path, &job.goal)
    {
        let check = check_prints(&saved, pdfs, &job.prints_files);
        let note = match &check {
            PrintsCheck::Same { moved: false } => None,
            PrintsCheck::Same { moved: true } => {
                Some(format!("the prints moved from {} to {pdfs} (the same files, content and all)", saved.pdfs_path))
            }
            PrintsCheck::Differs(diff) if any => Some(format!("resumed with other prints, as asked (resume: \"any\"): {}", diff.join("; "))),
            PrintsCheck::Unchecked { why, missing } if any => Some(format!(
                "resumed unchecked, as asked (resume: \"any\"): {why}{}",
                if missing.is_empty() { "; every sheet file it read is here".to_string() } else { format!("; not here: {}", missing.join(", ")) }
            )),
            PrintsCheck::Differs(diff) => {
                return Err(bad(
                    "job.start",
                    format!(
                        "checkpoint {path} was made from other prints: {}. resume: false starts the job over (writing over the checkpoint); resume: \"any\" goes on from it anyway",
                        diff.join("; ")
                    ),
                ));
            }
            PrintsCheck::Unchecked { why, missing } => {
                return Err(bad(
                    "job.start",
                    format!(
                        "checkpoint {path} can't be matched to these prints: {why}{}. resume: \"any\" goes on from it anyway (its prints taken to be these); resume: false starts the job over (writing over the checkpoint)",
                        if missing.is_empty() { String::new() } else { format!("; sheet files it read that aren't here: {}", missing.join(", ")) }
                    ),
                ));
            }
        };
        let other = other_build_stages(&saved);
        let from = refresh_from(&saved, refresh);
        let why = |from: StageName| match refresh {
            Refresh::From(_) => format!("runs again from {} on, as asked (refresh: \"{}\")", from.label(), from.label()),
            _ => format!(
                "holds stages another build read ({}; this build is {}): they run again, from {} on",
                labels(&other).join(", "),
                source_stamp(),
                from.label()
            ),
        };
        if let Some(from) = from.filter(|f| refresh_starts_over(*f)) {
            // Its drawing is that build's reading of the plans too: this build reads the prints
            // again, as a whole job does, and the answers carry over.
            let why = why(from);
            carry_into(job, &saved);
            let line = format!(
                "job: the checkpoint {path} {why}: the job starts again from the prints, keeping its answers (writing over the checkpoint){}",
                note.as_deref().map_or_else(String::new, |n| format!("; {n}"))
            );
            let data = json!({"step": "refreshed", "checkpoint": path, "from": from.label(), "other_build": labels(&other), "note": note});
            report_progress(s, data, &line);
            s.echo(line);
            job.audit("job_refreshed", "pipeline", None, Some(from), Some(json!({"checkpoint": path, "other_build": labels(&other), "why": why})));
            *started_over = Some(json!({"from": from.label(), "other_build": labels(&other), "started_over": true, "why": why, "prints_note": note}));
        } else {
            let (d, seed) = checkpoint_drawing(&path)?;
            *s.doc_mut()? = d;
            let held = seed.and_then(|seed| super::file::CdySaved::new(&path, std::sync::Arc::new(seed)));
            s.state_mut()?.job_checkpoint = held;
            // The print set's project lives in the session, not the drawing.
            s.execute("printset.open", &json!({"path": pdfs}))?;
            for st in saved.stages.iter_mut().filter(|st| st.status == StageStatus::Running) {
                st.status = StageStatus::Pending;
            }
            let moved_from = (saved.pdfs_path != pdfs).then(|| saved.pdfs_path.clone());
            // From here the job's prints are these: the rest of it reads them, and the next resume
            // checks against them.
            saved.pdfs_path = pdfs.to_string();
            saved.prints_files = job.prints_files.clone();
            saved.prints_stamp = job.prints_stamp.clone();
            saved.checkpoint = Some(path.clone());
            saved.checkpoint_given = job.checkpoint_given;
            saved.auto = job.auto;
            if !job.submittals.is_empty() {
                // The same submittal files somewhere else keep what was read from them.
                let same_files = saved.submittals.len() == job.submittals.len()
                    && saved.submittals.iter().zip(&job.submittals).all(|(a, b)| path_leaf(a) == path_leaf(b));
                if !same_files {
                    saved.submittal_types.clear();
                    saved.luminaire_types.clear();
                    saved.wall_luminaire_types.clear();
                }
                saved.submittals = job.submittals.clone();
            } else if let Some(gone) = saved.submittals.iter().find(|p| !std::path::Path::new(p).exists()) {
                s.echo(format!("job: the checkpoint's submittals ({gone}) aren't on this machine: job.start {{submittals}} gives them"));
            }
            // The specifications: given now, else looked for when the checkpoint is from before the
            // search or what it found isn't on this machine (the build reads them; past classify,
            // none found is a finding, not a question).
            if !job.specs.is_empty() {
                saved.specs = job.specs.clone();
            }
            if job.specs_declined {
                saved.specs = Vec::new();
                saved.specs_declined = true;
            }
            let again = saved.specs_found.as_ref().is_none_or(|f| f.is_empty() || f.iter().any(|p| !std::path::Path::new(p).exists()));
            let built = saved.stage(StageName::BimBuild).is_some_and(|st| st.status == StageStatus::Done);
            if !built && !saved.specs_declined && (again || !job.specs.is_empty()) {
                look_for_specs(s, &mut saved, false);
            }
            // Stages another build read run again (with the ones after them); any kept is said.
            let mut refreshed = None;
            let mut notes: Vec<String> = note.iter().cloned().collect();
            if let Some(from) = from {
                let why = why(from);
                let reset = rerun_from_stage(s, &mut saved, from, &json!({"refresh": why}), None)?;
                let names: Vec<&str> = reset.iter().map(|(n, _)| n.label()).collect();
                notes.push(format!("the checkpoint {why}"));
                refreshed = Some(json!({"from": from.label(), "stages": names, "other_build": labels(&other), "started_over": false, "why": why}));
            }
            let kept: Vec<StageName> = other.iter().copied().filter(|n| from.is_none_or(|f| *n < f)).collect();
            if let Some(first) = kept.first() {
                let what = format!("{} stage(s) kept from a checkpoint another build read: {}", kept.len(), labels(&kept).join(", "));
                notes.push(format!("{what} (refresh: \"stale\" reads them again)"));
                saved.add_finding(
                *first,
                &what,
                &format!(
                    "what they read is that build's reading of the prints, not this build's ({}): a measure of this build reads them again (job.start {{refresh: \"stale\"}})",
                    source_stamp()
                ),
                2,
                vec!["Resume with refresh: \"stale\" (the default) to read them again".into()],
                None,
                false,
            );
            }
            let note = (!notes.is_empty()).then(|| notes.join("; "));
            let done: Vec<&str> = saved.stages.iter().filter(|st| st.status == StageStatus::Done).map(|st| st.name.label()).collect();
            let line = format!(
                "job: resumed from {path} ({} stage(s) done: {}){}",
                done.len(),
                done.join(", "),
                note.as_deref().map_or_else(String::new, |n| format!("; {n}"))
            );
            let data = json!({"step": "resumed", "checkpoint": path, "stages_done": done, "prints_moved_from": moved_from, "note": note});
            report_progress(s, data, &line);
            s.echo(line);
            saved.audit("job_resumed", "pipeline", None, None, Some(json!({"checkpoint": path, "prints_moved_from": moved_from, "note": note})));
            // The project's latest documents are asked for before the job goes on (Q6618).
            super::docsource::attach(s, &mut saved);
            super::docsource::ask_on_resume(s, &mut saved);
            advance_pipeline(s, &mut saved)?;
            save_job(s, &saved)?;
            let stats = model_stats_from_session(s);
            let mut status = job_status_value(&saved, stats.as_ref());
            add_inconsistencies(s, &saved, &mut status);
            status["resumed"] = json!(true);
            status["prints_check"] = json!(match check {
                PrintsCheck::Same { .. } => "same",
                PrintsCheck::Differs(_) => "differs",
                PrintsCheck::Unchecked { .. } => "unchecked",
            });
            if let Some(from) = moved_from {
                status["prints_moved_from"] = json!(from);
            }
            if let Some(n) = note {
                status["resume_note"] = json!(n);
            }
            if let Some(r) = refreshed {
                status["refreshed"] = r;
            }
            return Ok(Some(status));
        }
    }
    Ok(None)
}

/// The job's drawing in the prints' units. The sheets are read in inches and every reader's
/// reach is in sheet inches, so a drawing in other units (a metric one: mm) built a model 25.4
/// times too small, with no rooms (soak S5-001). An empty drawing takes the prints' units (the
/// model, rooms and takeoff are in feet and inches either way); one with work in it is refused,
/// so nothing is built at the wrong size.
pub(super) fn prints_units(s: &mut Session) -> Result<Option<String>> {
    let d = s.doc()?;
    let per_inch = super::perceive::units_per_inch(d);
    if (per_inch - 1.0).abs() < 1e-9 {
        return Ok(None);
    }
    let units = match d.header.i64("INSUNITS", 0) {
        2 => "feet",
        5 => "centimetres",
        6 => "metres",
        _ => "millimetres",
    };
    if !d.model.is_empty() {
        return Err(bad(
            "job.start",
            format!(
                "this drawing is in {units} and has work in it: the job reads the prints in inches and would build the model at the wrong size. Start the job in a new imperial drawing (new_drawing), or in an empty one"
            ),
        ));
    }
    let h = &mut s.doc_mut()?.header;
    h.set_i64("INSUNITS", 1);
    h.set_i64("MEASUREMENT", 0);
    Ok(Some(format!(
        "the drawing was in {units} and empty: it now uses inches, the prints' units, so the model, rooms and takeoff come out at full size"
    )))
}

/// `job.next` — return the next question, or "done".
/// One undo step however many commands the job runs: its stages draw through hundreds of
/// commands, and a step of each kept a copy of the drawing (gigabytes on a large set).
pub(super) fn cmd_next(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_next_inner(s, p))
}

pub(super) fn cmd_next_inner(s: &mut Session, _p: &Value) -> Result<Value> {
    let mut job = load_job(s)?.ok_or_else(|| bad("job.next", "no job running — call job.start first"))?;

    // Answers given with `rerun: false`: their stages run again now, once.
    let mut rerun = Vec::new();
    if let Some(from) = job.rerun_held.take() {
        let reset = rerun_from_stage(s, &mut job, from, &json!("held answers"), None)?;
        advance_pipeline(s, &mut job)?;
        save_job(s, &job)?;
        rerun = reset;
    }
    // Try to advance if no questions pending (a job an error stopped stays stopped: nothing
    // runs until a correction or an answer runs its stage again).
    if job.next_question().is_none() && !job.is_done() && job.stopped_at().is_none() {
        advance_pipeline(s, &mut job)?;
        save_job(s, &job)?;
    }
    let changed = rerun_changes(&job, &rerun);
    let rerun_value = (!rerun.is_empty()).then(|| json!({"stages": rerun.iter().map(|(n, _)| n.label()).collect::<Vec<_>>(), "changed": changed}));
    let mut out = cmd_next_value(s, &job);
    if let (Some(r), Some(o)) = (rerun_value, out.as_object_mut()) {
        o.insert("rerun".into(), r);
    }
    Ok(out)
}

/// What a job an error stopped says (Q6600), in `job.next`, `job.answer` and `job.status`: it
/// has ended at that stage, with the error and how to go on. Terminal: a client that asks again
/// gets the same answer, never `waiting` (no stage runs, no question is open), and never `done`
/// (nothing after the stage was built: Q6382).
pub fn stopped_value(job: &GuidedJob) -> Option<Value> {
    let st = job.stopped_at()?;
    let message = st.error.clone().unwrap_or_default();
    // How to go on: the actions of the stage's blocking findings, else the stage's own.
    let mut actions: Vec<String> = Vec::new();
    for f in job.findings.iter().filter(|f| f.stage == st.name && f.blocking) {
        for a in &f.actions {
            if !actions.contains(a) {
                actions.push(a.clone());
            }
        }
    }
    if actions.is_empty() {
        actions = stage_error_actions(st.name);
    }
    Some(json!({
        "stage": st.name.label(),
        "message": message,
        "terminal": true,
        "how_to_go_on": actions,
        "note": "the job stopped here and runs no further on its own: job.next answers the same until a correction or an answer runs the stage again",
    }))
}

/// What `job.next` says: the next question, done, stopped by an error, or waiting.
pub(super) fn cmd_next_value(s: &mut Session, job: &GuidedJob) -> Value {
    if let Some(stopped) = stopped_value(job) {
        return json!({
            "done": false,
            "waiting": false,
            "status": "error",
            "progress": job.progress(),
            "stage": stopped["stage"],
            // The message, as the error of a stage was said before (Q6382).
            "error": stopped["message"],
            "stopped": stopped,
        });
    }
    match job.next_question() {
        Some(q) => json!({
            "question": question_value(job, q),
            "progress": job.progress(),
            "stage": job.current_stage().map(|s| s.name.label()),
            "answers": answers_value(job),
        }),
        None if job.is_done() => {
            let stats = model_stats_from_session(s);
            json!({
                "done": true,
                "progress": 1.0,
                "summary": job_summary(s, job, stats.as_ref()),
            })
        }
        // A stage still running (another caller's job.next, a job run off the UI thread).
        None => json!({
            "waiting": true,
            "progress": job.progress(),
            "stage": job.current_stage().map(|s| s.name.label()),
            "status": job.current_stage().map(|s| format!("{:?}", s.status)),
        }),
    }
}

/// Most answers one `job.answer` takes.
pub(super) const MAX_ANSWERS_PER_CALL: usize = 500;

/// `job.answer {id, answer} | {answers: [{id, answer}…]}` — answer one question or many. Each
/// answer stands alone: one whose question is gone (merged, or not asked again after a re-run)
/// is a warning and the others are kept and saved. The stages the answers change run again
/// once, from the first of them (`rerun: false` holds that until the next answer or job.next).
/// One undo step however many commands the job runs: its stages draw through hundreds of
/// commands, and a step of each kept a copy of the drawing (gigabytes on a large set).
pub(super) fn cmd_answer(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_answer_inner(s, p))
}

pub(super) fn cmd_answer_inner(s: &mut Session, p: &Value) -> Result<Value> {
    let mut items: Vec<(String, Value)> = Vec::new();
    match p.get("answers") {
        Some(Value::Array(list)) => {
            if list.len() > MAX_ANSWERS_PER_CALL {
                return Err(bad("job.answer", format!("at most {MAX_ANSWERS_PER_CALL} answers per call ({} given)", list.len())));
            }
            for (i, a) in list.iter().enumerate() {
                let id = a.get("id").and_then(Value::as_str).map(str::trim).unwrap_or("");
                items.push((if id.is_empty() { format!("#{i}") } else { id.to_string() }, a.get("answer").cloned().unwrap_or(Value::Null)));
            }
            if items.is_empty() {
                return Err(bad("job.answer", "`answers` is empty — give [{id, answer}…]"));
            }
        }
        Some(_) => return Err(bad("job.answer", "`answers` must be a list of {id, answer}")),
        None => {
            let qid = str_param(p, "id").ok_or_else(|| bad("job.answer", "`id` (question id from job.next, e.g. Q-rooms-12) is required"))?;
            let answer = p.get("answer").cloned().unwrap_or(Value::Null);
            if answer.is_null() {
                return Err(bad("job.answer", "`answer` is required"));
            }
            items.push((qid.to_string(), answer));
        }
    }
    let batch = p.get("answers").is_some();
    let run_now = p.get("rerun").and_then(Value::as_bool).unwrap_or(true);
    // Who gives the answers (Q6836): kept with each one (and each sheet correction).
    let by = super::sheetanswers::answer_by(p).map_err(|e| bad("job.answer", e))?;

    let mut job = load_job(s)?.ok_or_else(|| bad("job.answer", "no job running"))?;

    let mut applied: Vec<Applied> = Vec::new();
    let mut warnings: Vec<Value> = Vec::new();
    for (qid, answer) in items {
        match apply_answer(&mut job, &qid, answer, &by) {
            Ok(a) => applied.push(a),
            Err(w) => warnings.push(json!({"id": qid, "warning": w})),
        }
    }
    // Not one answer taken because of an unknown question or an answer that doesn't fit: an
    // error, the job as it was. (A question no longer open — an earlier answer's re-run dropped
    // it — stays a warning: a script's later lines still run.)
    let fatal: Vec<&str> = warnings.iter().filter_map(|w| w["warning"].as_str()).filter(|t| !t.contains("is no longer open")).collect();
    if applied.is_empty() && !fatal.is_empty() {
        return Err(bad("job.answer", fatal.join("; ")));
    }
    // A pull request's answer (Q6618): the pulled manifest imported, only what it changed re-run.
    let mut reopened = Vec::new();
    for a in applied.iter_mut().filter(|a| super::docsource::is_pull_question(&a.question)) {
        let taken = super::docsource::take_answer(s, &mut job, &a.question)?;
        if taken.prints_changed {
            job.prints_files = print_files(&job.pdfs_path);
            job.prints_stamp = prints_stamp(&job.prints_files);
        }
        if taken.reopen {
            reopened.push(a.qid.clone());
            warnings.push(json!({"id": a.qid, "warning": taken.effect.clone()}));
        }
        a.rerun_from = taken.rerun_from;
        a.effect = taken.effect;
    }
    for qid in &reopened {
        if let Some(q) = find_question(&job, qid).and_then(|loc| question_mut(&mut job, loc)) {
            q.answer = None;
            q.answered_by = None;
            q.answered_at = None;
        }
        if let Some(w) = job.worklist.iter_mut().find(|w| w.id == *qid) {
            w.status = "pending".into();
            w.resolution = None;
        }
    }
    applied.retain(|a| !reopened.contains(&a.qid));

    // The answers' re-runs (and one held by an earlier `rerun: false`), as one.
    let wanted = applied.iter().filter_map(|a| a.rerun_from).chain(job.rerun_held).min();
    let mut reset = Vec::new();
    let mut held = None;
    match wanted {
        Some(from) if run_now => {
            job.rerun_held = None;
            let reasons: Vec<&str> = applied.iter().filter(|a| a.rerun_from.is_some()).map(|a| a.effect.as_str()).collect();
            let first = applied.iter().find(|a| a.rerun_from == Some(from)).map(|a| a.qid.clone());
            reset = rerun_from_stage(s, &mut job, from, &json!(reasons.join("; ")), first.as_deref())?;
        }
        Some(from) => {
            // Held: the stage runs when the answers are all in.
            let ran = job.stages.iter().any(|st| st.name >= from && !matches!(st.status, StageStatus::Skipped | StageStatus::Pending));
            if ran {
                job.rerun_held = Some(from);
                held = Some(from);
            }
        }
        None => {}
    }
    // A stage whose questions are all answered is done.
    let touched: BTreeSet<StageName> = applied.iter().filter_map(|a| a.stage).collect();
    for sn in touched {
        if let Some(st) = job.stage_mut(sn)
            && st.status == StageStatus::Paused
            && st.unanswered().is_empty()
        {
            st.status = StageStatus::Done;
            job.audit("stage_done", "pipeline", None, Some(sn), None);
        }
    }
    // A held re-run waits: the stages after it would only run again.
    if held.is_none() {
        advance_pipeline(s, &mut job)?;
    }

    let changed = rerun_changes(&job, &reset);
    // Read again and still nothing: the reader misses what the answer says is there.
    for a in &applied {
        if a.question.answer.as_ref().and_then(Value::as_str).is_some_and(|t| t.starts_with("There should be"))
            && let Some(sn) = a.stage
            && reset.iter().any(|(n, _)| *n == sn)
            && !changed.iter().any(|c| c["stage"] == sn.label())
        {
            job.add_finding(
                sn,
                &format!("{}: read again after your answer and still nothing found", sn.label()),
                "The answer says the sheets have them; the reader doesn't find them on this set",
                5,
                vec!["Look at the sheets named in the question".into()],
                a.question.evidence.clone(),
                false,
            );
        }
    }
    // Level names and confirmations reach a model already built.
    let mut level_changes = Vec::new();
    if applied.iter().any(|a| a.stage == Some(StageName::Levels))
        && job.stage(StageName::BimBuild).is_some_and(|st| st.status == StageStatus::Done)
        && !reset.iter().any(|(n, _)| *n == StageName::BimBuild)
    {
        level_changes = apply_level_answers(s, &job);
    }
    sync_worklist(&mut job);
    save_job(s, &job)?;

    let rerun: Vec<&str> = reset.iter().map(|(n, _)| n.label()).collect();
    let applies_to = wanted.filter(|_| reset.is_empty() && held.is_none()).map(StageName::label);
    let ids: Vec<&str> = applied.iter().map(|a| a.qid.as_str()).collect();
    let answered = match (batch, ids.as_slice()) {
        (false, [one]) => json!(one),
        (false, _) => Value::Null,
        _ => json!(ids),
    };
    let mut out = match job.next_question() {
        Some(q) => json!({
            "answered": answered,
            "next": question_value(&job, q),
            "progress": job.progress(),
        }),
        None if job.is_done() => {
            let stats = model_stats_from_session(s);
            json!({
                "answered": answered,
                "done": true,
                "progress": 1.0,
                "summary": job_summary(s, &job, stats.as_ref()),
            })
        }
        None => match stopped_value(&job) {
            // The answer's re-run ended on an error: the job stopped there (Q6600).
            Some(stopped) => json!({
                "answered": answered,
                "done": false,
                "status": "error",
                "progress": job.progress(),
                "stage": stopped["stage"],
                "error": stopped["message"],
                "stopped": stopped,
            }),
            None => json!({
                "answered": answered,
                "progress": job.progress(),
                "stage": job.current_stage().map(|s| s.name.label()),
            }),
        },
    };
    let effects: Vec<&str> = applied.iter().map(|a| a.effect.as_str()).collect();
    out["effect"] = match (batch, effects.as_slice()) {
        (false, [one]) => json!(one),
        (false, []) => json!(""),
        _ => json!(applied.iter().map(|a| json!({"id": a.qid, "effect": a.effect})).collect::<Vec<_>>()),
    };
    out["rerun"] = json!(rerun);
    out["changed"] = json!(changed);
    if let Some(stage) = applies_to {
        out["applies_to"] = json!(stage);
    }
    if let Some(from) = held {
        out["rerun_held"] = json!({
            "from": from.label(),
            "note": "held (rerun: false): it runs once on the next job.answer or job.next",
        });
    }
    if !level_changes.is_empty() {
        out["levels_changed"] = json!(level_changes);
    }
    if !warnings.is_empty() {
        out["warnings"] = json!(warnings);
    }
    out["answers"] = answers_value(&job);
    Ok(out)
}

/// `job.set_mode {auto}` — switch a job between interactive and unattended. Answers already
/// given are kept; going to auto takes the defaults of the open questions and runs on.
/// One undo step however many commands the job runs: its stages draw through hundreds of
/// commands, and a step of each kept a copy of the drawing (gigabytes on a large set).
pub(super) fn cmd_set_mode(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_set_mode_inner(s, p))
}

pub(super) fn cmd_set_mode_inner(s: &mut Session, p: &Value) -> Result<Value> {
    let auto = p.get("auto").and_then(Value::as_bool).ok_or_else(|| bad("job.set_mode", "`auto` (true or false) is required"))?;
    let mut job = load_job(s)?.ok_or_else(|| bad("job.set_mode", "no job running — job.start {pdfs, auto: true} starts one unattended"))?;
    let was = job.auto;
    job.auto = auto;
    job.audit("set_mode", "agent", None, None, Some(json!({"auto": auto, "was": was})));
    let mut reset = Vec::new();
    if auto && !job.is_done() {
        // A held re-run runs first: the defaults go to the questions it asks.
        if let Some(from) = job.rerun_held.take() {
            reset = rerun_from_stage(s, &mut job, from, &json!("held answers"), None)?;
        }
        advance_pipeline(s, &mut job)?;
    }
    save_job(s, &job)?;
    let stats = model_stats_from_session(s);
    let mut status = job_status_value(&job, stats.as_ref());
    add_inconsistencies(s, &job, &mut status);
    status["mode"] = json!({"from": if was { "auto" } else { "interactive" }, "to": if auto { "auto" } else { "interactive" }});
    if !reset.is_empty() {
        status["rerun"] = json!(reset.iter().map(|(n, _)| n.label()).collect::<Vec<_>>());
    }
    Ok(status)
}

/// ISO 8601 timestamp (UTC).
pub(crate) fn now_iso() -> String {
    // Use web-time for wasm compat.
    let epoch = web_time::SystemTime::now().duration_since(web_time::SystemTime::UNIX_EPOCH).unwrap_or_default();
    let secs = epoch.as_secs();
    // Simple ISO format without pulling in chrono.
    let days = secs / 86400;
    let rem = secs % 86400;
    let h = rem / 3600;
    let m = (rem % 3600) / 60;
    let sec = rem % 60;
    // Approximate date from days since epoch.
    let (y, mo, d) = days_to_ymd(days);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{sec:02}Z")
}

/// Convert days since Unix epoch to (year, month, day).
pub fn days_to_ymd(days: u64) -> (u64, u64, u64) {
    // Civil calendar from days: Algorithms from Howard Hinnant.
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64 + era * 400) as u64;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

/// `job.sheets.set {"<number>": {type?, level?, title?, discipline?, scale?, plan_view?,
/// not_built?, tables?}}` (or `{sheets: {...}}`) — correct the job's reading of many sheets in one
/// call (Q6517): the sheet-index checkpoint's answer. Each correction is a learned rule over the
/// readers; the levels stage on runs again (the sheets imported again when they already were).
pub(super) fn cmd_sheets_set(s: &mut Session, p: &Value) -> Result<Value> {
    s.as_one_undo_step(|s| cmd_sheets_set_inner(s, p))
}

pub(super) fn cmd_sheets_set_inner(s: &mut Session, p: &Value) -> Result<Value> {
    let mut job = load_job(s)?.ok_or_else(|| bad("job.sheets.set", "no job running"))?;
    let given = match p.get("sheets") {
        Some(v) => v.clone(),
        None => {
            let mut o = p.as_object().cloned().unwrap_or_default();
            o.remove("rerun");
            o.remove("by");
            Value::Object(o)
        }
    };
    let by = super::sheetanswers::answer_by(p).map_err(|e| bad("job.sheets.set", e))?;
    let corrections = super::sheetcheck::parse_corrections(&job, &given).map_err(|e| bad("job.sheets.set", e))?;
    // The checkpoint's question takes them as its answer (asked again when it was answered).
    let qid = job.stages.iter().flat_map(|st| st.questions.iter()).find(|q| is_sheet_index_question(q)).map(|q| q.id.clone());
    if let Some(qid) = qid {
        let mut params = json!({"id": qid, "answer": given, "by": by});
        if let Some(r) = p.get("rerun") {
            params["rerun"] = r.clone();
        }
        return cmd_answer_inner(s, &params);
    }
    // A job whose classify ran before the checkpoint: the corrections all the same.
    if job.index.is_none() {
        return Err(bad("job.sheets.set", "the job has not read its sheet index yet (classify runs first)"));
    }
    let effect = super::sheetcheck::learn(&mut job, corrections, "job.sheets.set", &by);
    if job.sheets_loaded {
        job.reimport = true;
    }
    let reset = rerun_from_stage(s, &mut job, StageName::Levels, &json!(effect), None)?;
    advance_pipeline(s, &mut job)?;
    sync_worklist(&mut job);
    save_job(s, &job)?;
    let changed = rerun_changes(&job, &reset);
    let mut out = cmd_next_value(s, &job);
    out["effect"] = json!(effect);
    out["rerun"] = json!(reset.iter().map(|(n, _)| n.label()).collect::<Vec<_>>());
    out["changed"] = json!(changed);
    Ok(out)
}

/// `job.questions` — every question the job asked, open first, each with its picture (Q6836).
pub(super) fn cmd_questions(s: &mut Session, p: &Value) -> Result<Value> {
    let job = load_job(s)?.ok_or_else(|| bad("job.questions", "no job running"))?;
    Ok(super::sheetanswers::questions(&job, p.get("all").and_then(Value::as_bool).unwrap_or(false)))
}

/// `job.sheets.review {sheet}` — everything the job read on one sheet (Q6836).
pub(super) fn cmd_sheets_review(s: &mut Session, p: &Value) -> Result<Value> {
    let job = load_job(s)?.ok_or_else(|| bad("job.sheets.review", "no job running"))?;
    let sheet = str_param(p, "sheet").ok_or_else(|| bad("job.sheets.review", "`sheet` (a sheet number of the set's index) is required"))?;
    if job.index.is_none() {
        return Err(bad("job.sheets.review", "the job has not read its sheet index yet (classify runs first)"));
    }
    super::sheetanswers::review(&job, sheet).map_err(|e| bad("job.sheets.review", e))
}

/// `job.worklist` — the unified worklist of questions, findings, and actions (MUST 5 REFRAME).
pub(super) fn cmd_worklist(s: &mut Session, p: &Value) -> Result<Value> {
    let job = load_job(s)?.ok_or_else(|| bad("job.worklist", "no job running"))?;
    let status_filter = p.get("status").and_then(Value::as_str);
    let stage_filter = p.get("stage").and_then(Value::as_str);

    let items: Vec<Value> = job
        .worklist
        .iter()
        .filter(|w| status_filter.is_none_or(|sf| w.status == sf))
        .filter(|w| stage_filter.is_none_or(|sf| w.stage.label() == sf))
        .map(|w| {
            json!({
                "id": w.id,
                key::KIND: w.kind,
                "stage": w.stage.label(),
                "summary": w.summary,
                "status": w.status,
                "choices": w.choices,
                "evidence": w.evidence,
                "resolution": w.resolution,
                "has_undo": w.undo_delta.is_some(),
                // A finding newer documents could answer: the request to check the source (Q6618).
                "check_source": job.findings.iter().find(|f| f.id == w.id).and_then(|f| f.check_source.clone()),
            })
        })
        .collect();

    let pending = job.worklist.iter().filter(|w| w.status == "pending").count();
    let resolved = job.worklist.iter().filter(|w| w.status == "resolved").count();
    let total = job.worklist.len();

    Ok(json!({
        "items": items,
        "total": total,
        "pending": pending,
        "resolved": resolved,
    }))
}

/// `job.undo {id}` — undo a resolved worklist item if it has a delta (MUST 5 REFRAME).
pub(super) fn cmd_undo(s: &mut Session, p: &Value) -> Result<Value> {
    let wid = str_param(p, "id").ok_or_else(|| bad("job.undo", "`id` (worklist item id) is required"))?;

    let mut job = load_job(s)?.ok_or_else(|| bad("job.undo", "no job running"))?;

    let wi = job.worklist.iter_mut().find(|w| w.id == *wid).ok_or_else(|| bad("job.undo", format!("worklist item '{wid}' not found")))?;

    if wi.status != "resolved" {
        return Err(bad("job.undo", format!("item '{wid}' is not resolved (status: {})", wi.status)));
    }

    if let Some(delta) = wi.undo_delta.take() {
        // Execute the undo command.
        if let Some(cmd) = delta.get("command").and_then(Value::as_str) {
            let params = delta.get("params").cloned().unwrap_or(json!({}));
            s.execute(cmd, &params)?;
        }
    }

    wi.status = "pending".into();
    wi.resolution = None;
    job.audit("undo", "agent", Some(wid), None, None);

    save_job(s, &job)?;
    Ok(json!({"undone": wid}))
}

// ─── Command specs ──────────────────────────────────────────────────────────

pub fn specs() -> Vec<CommandSpec> {
    vec![
        // From the menu (no parameters) the app opens its Job panel's start form (Q6266).
        CommandSpec::new("job.start", "Start Guided Job", cmd_start).long()
            .menu(&["Tools", "Guided Job", "Start Job..."])
            .files()
            .params("{pdfs: path (folder of PDFs or DWGs), goal?: \"cdy\"|\"bim\"|\"takeoff\"|\"estimate\" (default)|\"clash\"|\"sequence\" (clash, then the construction sequence), auto?: bool (default false: the job stops at each checkpoint — a low-confidence reading, a count to confirm, a spot check — until job.answer; true: every question with a default takes it and the job runs to the end, except a stage that found nothing where it should, a plan whose scale nothing gives (no note, no dimension strings, no plan of its floor that prints its scale and has its outline) and a level too small to be a building (under the rules data's smallest footprint or wall length), which are always asked), resume?: true | false | \"any\" (default true: a job of the same goal cut off before it finished goes on from its checkpoint when its prints are these by content — names, sizes, contents; another folder or machine is fine, the job's print path is remapped and the result says prints_moved_from; other prints are refused naming the files that differ; \"any\": goes on from it whatever the prints, saying how they differ; false: starts over, writing over the checkpoint), refresh?: \"stale\" (default) | \"none\" | a stage (what a resumed job does with the stages its checkpoint holds: \"stale\" runs again, from the first of them on, every stage another build read (each stage records the build that ran it; a checkpoint from before that counts as another build), so a rebuild from a checkpoint reads the prints as a whole job of this build does; from the rooms stage or before, the job starts again from the prints, keeping its answers; \"none\" keeps them all, said in resume_note and a finding; a stage name runs again from it on), submittals?: path | [path] (submittal PDFs, or folders of them: the types they give products for are device types on the electrical sheets, and after the build each device, fixture and equipment element gets its type's product — maker, catalog number, dimming — with the submittal page as the source), specs?: path | [path] | false (specification section PDFs, a project manual, or folders of them; default: the job looks in the prints folder, the folders beside it and beside the submittals' for a folder or file named like a specification or project manual, else a PDF whose pages carry CSI section headers (as SECTION 26 05 19), and says where; none found: it asks at classify for the path or \"none\" (auto mode: goes on with a high finding); false or \"none\": on without one (a high finding); the build reads Divisions 22, 23, 26, 27 and 28: each element's product record — the section's makers, rating, configuration, colour, features — with section and page as the source; job.report's specifications lists the sections read), cost_db?: path (the company's cost DB as .csv or .json — item, size, unit, material_unit, labor_unit, labor in DOLLARS, `# manpower_rate:` — a private file: value engineering prices both ways from it and writes the rows the job needs beside the drawing), checkpoint?: path | false (the job's drawing, saved after each stage; default a .cdy in the temporary folder, removed when the job is done; a path you give stays, with the finished model, and must be new or a job's checkpoint: an existing drawing is refused, never written over), sheet_check?: bool (default true: right after classify the job writes its reading of every sheet — type, level, discipline, scale and its source, the views with their rectangles, the tables read, a picture of each page and a contact sheet — as one packet, sheet-index.json, with the flags it raises itself, and stops at that checkpoint question for \"Correct\" or one object of corrections as job.sheets.set takes; false: it goes on, and job.report lists every flag as built on an unchecked reading, as auto mode does), sheet_pictures?: pixels a sheet inch (default 40) | false (no page pictures), confidence_bar?: 0..1 (Q6836: a sheet reading less sure than this — each flag the checkpoint raises weighs against it, rule data sheetanswers.json — makes the checkpoint always asked, in auto mode too, with the low readings' pictures; 0: never; default the rule data's), answers_from?: path (an earlier job's drawing .cdy — its checkpoint or finished model — or job state .json: its sheet answers carry to this set's sheets of the same number, title and discipline as read, those tied to places on the page only on paper of the same size; classify's result says what carried and what didn't and why)} → {job_id, goal, progress, done, current_stage, stages: [{stage, status, questions, unanswered, elapsed_ms?}], elapsed_ms, open_questions, rules_learned, answers: {mode, automatic, by_you, open, note}, question?: the question the job waits on, resumed?, resume_note?, refreshed?: {from, stages?, other_build, started_over, why}}; progress: job.progress events (and lines on the CLI's stderr) per stage and per sheet imported"),
        CommandSpec::new("job.next", "Next Job Question", cmd_next).long()
            .params("{} → {question?: {id (e.g. Q-classify-1, Q-levels-4, Q-rooms-23), stage, question, why, choices, evidence, sheet?, crop?, default, kind, always_asked, if_changed: {reruns, about_s, note} | {applies_to} | null (what an answer other than the default runs again, and about how long)}, answers, done?, progress, stage?, rerun?: {stages, changed} (answers held with rerun: false ran now)}")
            .noundo(),
        CommandSpec::new("job.sheets.set", "Correct Job Sheet Index", cmd_sheets_set).long()
            .params("{\"<sheet number>\": {type?: plan|enlarged_plan|rcp|schedule|cover|section|elevation|detail|diagram|specification|other, level?: \"2\" | \"Level 2\", title?, discipline?: A|E|M|P…, scale?: a note as printed (1/4\" = 1'-0\") | drawing inches a sheet inch (48), plan_view?: [x0, y0, x1, y1] (sheet inches from the page's lower-left corner: the plan's rectangle on a sheet that also prints details), not_built?: bool, tables?: {panel_schedules?: [{panel, circuits: [...]}], fixture_schedule?: [{tag, description, ...}], legend?: {\"<type>\": \"<description>\"}, opening_schedule?: [{kind: door|window, mark, width_in?, height_in?, type?, frame?, fire_rating?, hardware?}], finish_schedule?: [{number, name?, floor?, base?, walls?, ceiling?, ceiling_ft?}]} (rows the readers could not read, as they produce them: their source is \"answer, from the sheet image\"), views?: [{rect: [x0, y0, x1, y1], is: plan|enlarged_plan|rcp|detail|section|elevation|schedule|legend|notes|key_plan|diagram|title_block|other, level?, title?}] (what each rectangle of a mixed sheet is: each plan one region of the build on its level, the others kept out of the reading as sheetanswers.json says for their kind), not_linework?: [{rect? | layer?, not: wall|device|any}] (linework that is no wall, no device or nothing at all, left out of the reading), registration?: {to: \"<plan sheet>\", pairs: [{sheet: [x, y], plan: [x, y]}, …2 or more], view?: [x0, y0, x1, y1] (one view of the sheet, as an enlarged view at its own scale; to may then be the sheet itself)} (where this sheet or view lies on the plan: the placer takes it over its own), symbols?: [{rect, kind, mark?, mounting?}] (a legend symbol read off its picture: its drawing found on the plans as that kind)}, …} | {sheets: {…}}, by?: agent (default) | user | a name (kept with each correction), rerun?: bool → as job.answer: the sheet-index checkpoint's answer (Q6517). Each correction is a learned rule (sheet:<number>, over the readers, kept on resume, shown in job.explain {stage: \"classify\"}); the levels stage on runs again, the sheets imported again when they already were. An unknown sheet, an unknown field, a bad rectangle or a scale of 0 or less is an error"),
        CommandSpec::new("job.answer", "Answer Job Question", cmd_answer).long()
            .params("{id: \"Q-rooms-23\" (the question id job.next gives: Q-stage-number, as Q-levels-3; not needed with answers), answer: \"Correct\" | text | object (a choice, the default, your own value; a level question takes an elevation in feet — 12.5, or feet and inches — and a name: {elevation_ft: 12.5, name: \"Mezzanine\"}; \"Correct\" confirms it as yours), by?: agent (default) | user | a name (who answers: kept with each answer and sheet correction), answers?: [{id, answer}] (many at once: each stands alone — an unknown or merged id is a warning and the rest are kept — and the stages they change run again once), rerun?: bool (default true; false holds the re-run until the next job.answer or job.next, to answer several questions of one stage first); a pull request (the \"Pull the latest documents\" question, Q6618) takes \"pulled\" | {answer: \"pulled\", manifest} (the pulled manifest is imported and only the new and changed sheets are read again) | \"nothing newer\" | \"skip\"} → {answered: id | [ids], effect: what the answer changes | [{id, effect}], rerun: [stages run again], changed: [{stage, what, before, after}], applies_to?: a stage still to run that will read it, rerun_held?: {from, note}, levels_changed?, warnings?: [{id, warning}], next?: question, done?, progress, answers}"),
        CommandSpec::new("job.set_mode", "Set Job Mode", cmd_set_mode).long()
            .params("{auto: bool (true: the running job goes on unattended, every open question with a default takes it; false: it stops at each checkpoint again)} → {mode: {from, to}, rerun?, …job.status}"),
        CommandSpec::new("job.questions", "List Job Questions", cmd_questions)
            .params("{all?: bool (default false: the open ones; true: the answered ones too, with who answered and when)} → {open, listed, total, questions: [{id, stage, question, why, choices, default, kind, always_asked, crop (the picture to look at), sheet, evidence, answer?, answered_by?, answered_at?}], answer} (Q6836: every question the job asked, open first, each with its picture, for an agent to answer in one go with job.answer {answers: [...]})")
            .noundo(),
        CommandSpec::new("job.sheets.review", "Review Job Sheet Reading", cmd_sheets_review)
            .params("{sheet: \"<sheet number>\"} → {sheet, reading: {title, type, discipline, level, levels, level_source, corrected, not_built, plan_view, plan_views}, page: {paper, scale, scale_source, views: [{title, scale_text, scale, rect}], tables, picture, px_per_inch}, confidence, confidence_bar, flags, answers: {given, fields, by, at, carried_from, from_question}, kept_out, import: {scale, regions: [{level, levels, kind, rect, view, not_built}]}, tables_answered, devices: {count, by_kind, listed}, registration: {answered, placed}, open_questions, answer} (Q6836: everything the job read on one sheet, as it reads it now, and the one answer form that corrects any of it: job.sheets.set)")
            .noundo(),
        CommandSpec::new("job.status", "Job Status", cmd_status)
            .params("{} → {job_id, goal, progress, done, current_stage, stages: [{stage, status, questions, unanswered, elapsed_ms?}], elapsed_ms, checkpoint?, open_questions, findings, worklist_pending, rules_learned}")
            .noundo(),
        CommandSpec::new("job.explain", "Explain Job Stage", cmd_explain)
            .params("{stage?: name} → {stage, description, status, questions_total, questions_answered, result} or {stages}")
            .noundo(),
        CommandSpec::new("job.rules", "Job Learned Rules", cmd_rules)
            .params("{} → {rules: [{key, value, from_question, stage, auto_applied}], count, word_lists: {file, lists, added: {list: [word]}, unknown: [list], problems, missing: [list]}} (word_lists: the readers' word lists (wordrules.json) with the words this job adds through `words:<list>` project rules)")
            .noundo(),
        CommandSpec::new("job.report", "Job Report", cmd_report)
            .params("{} → {job_id, goal, done, progress, stages, totals, warnings, missing_inputs: the inputs the documents call for and the job wasn't given — [{input (sprinkler shop drawings), trade, required_by (the code sheet's text or the specification section), deferred_submittal, offered (such files found in the project folder, not read unasked)}], rules_learned, audit_entries, inventory: the print inventory's coverage once the BIM build took it — {coverage: {marks, classified, classified_pct, object_marks, objects, objects_built, built_pct, unexplained}, by_trade, by_sheet, sheets_not_read} (bim.inventory lists the marks)}")
            .noundo(),
        CommandSpec::new("job.worklist", "Job Worklist", cmd_worklist)
            .params("{status?: \"pending\"|\"resolved\"|\"info\", stage?: name} → {items, total, pending, resolved}")
            .noundo(),
        CommandSpec::new("job.undo", "Undo Job Action", cmd_undo)
            .params("{id: worklist item id} → {undone}"),
    ]
}
