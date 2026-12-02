//! Import, classify and levels stages: their drivers (run_import, run_classify, run_levels) and their questions.

use super::*;
use cadaddy_mepfix::key;

// ─── Stage runners ──────────────────────────────────────────────────────────
//
// Each stage runner:
// 1. Executes the deterministic commands for its stage
// 2. Inspects results for low-confidence items
// 3. Generates questions (doubt, verify, completeness)
// 4. Sets stage status to Paused (if questions) or Done (if none)

/// Run the import stage: open the print set.
pub(super) fn run_import(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    let opened = s.execute("printset.open", &json!({"path": job.pdfs_path}))?;
    job.audit("stage_run", "pipeline", None, Some(StageName::Import), Some(json!({"result": "opened"})));
    Ok(opened)
}

/// Run the classify stage: the set's sheet index (MUST 2). Each page's title block names its
/// sheet (number, title, discipline — never the file name); the same sheet in several files is one
/// entry; plans carry the level their titles name. Asks when a discipline or level is unsure.
pub(super) fn run_classify(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    // Each page's facts for the sheet-index packet (Q6517), and its picture.
    let packet_dir = super::sheetcheck::packet_dir(job);
    let look = if job.sheet_picture_dpi > 0.0 { json!({"pictures": packet_dir, "dpi": job.sheet_picture_dpi}) } else { json!({}) };
    let mut classified = s.execute("printset.classify", &json!({"look": look}))?;
    let page_facts: serde_json::Map<String, Value> = classified
        .as_object_mut()
        .and_then(|o| o.remove("page_facts"))
        .and_then(|v| match v {
            Value::Array(a) => Some(a),
            _ => None,
        })
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| Some((p.get("source")?.as_str()?.to_string(), p)))
        .collect();

    // The current copy of every sheet, with its file and page, for the stages that import them.
    let sheets_result = s.execute("printset.sheets", &json!({"current": true}))?;

    // A classify after a pull reads only the changed pages (Q6618): the others keep their facts.
    let files: BTreeSet<String> = sheets_result
        .get("sheets")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|sh| sh.get("file").and_then(Value::as_str)).map(str::to_string).collect())
        .unwrap_or_default();
    let mut page_facts = page_facts;
    if let Some(old) = job.index.as_ref().and_then(|i| i.get("pages")).and_then(Value::as_object) {
        for (source, facts) in old {
            let file = source.rsplit_once('#').map_or(source.as_str(), |(f, _)| f);
            if !page_facts.contains_key(source) && files.contains(file) {
                page_facts.insert(source.clone(), facts.clone());
            }
        }
    }
    // Cache the sheet list for later stages (MUST 4).
    job.sheets = Some(sheets_result);
    job.index = Some(json!({
        "sheets": classified.get("sheets"),
        "levels": classified.get("levels"),
        "level_warnings": classified.get("level_warnings"),
        "number_conflicts": classified.get("number_conflicts"),
        "pages": page_facts,
    }));

    // An earlier job's answers carried to this revision of the set (Q6836), before the answers
    // are put over the reading.
    let carried = super::sheetanswers::carry(job);
    if !carried.is_null() {
        progress_line(&format!(
            "  answers carried from {}: {} sheet(s); {} not carried",
            job.carry_from,
            carried["carried"].as_array().map_or(0, Vec::len),
            carried["not_carried"].as_array().map_or(0, Vec::len)
        ));
        job.audit("answers_carried", "pipeline", None, Some(StageName::Classify), Some(carried.clone()));
        job.carried = Some(carried);
    }
    if let (Some(c), Some(o)) = (job.carried.as_ref(), classified.as_object_mut()) {
        o.insert("answers_carried".into(), c.clone());
    }
    // A set with no plan view builds nothing (Q6329): told now, from the sheet index as the
    // answers corrected it, before the specification is searched for and any sheet imported.
    super::sheetcheck::apply(job);
    let no_plans = if builds_model(job) { no_plan_views(job) } else { None };
    if no_plans.is_none() {
        // The project manual (Q6168): found, or asked for. The sheets it makes a division's
        // specification are no plans (Q6295).
        look_for_specs(s, job, true);
        mark_spec_sheets(s, job, &mut classified);
    }
    // The sheet index's corrections the answers gave (Q6517) over the readers' reading.
    super::sheetcheck::apply(job);
    if let (Some(index), Some(o)) = (job.index.as_ref(), classified.as_object_mut()) {
        for k in ["sheets", "levels"] {
            if let Some(v) = index.get(k) {
                o.insert(k.into(), v.clone());
            }
        }
    }

    // MUST 1: Check for empty results.
    // The index: one entry per real sheet (questions are asked once per sheet, not per copy).
    let sheets_vec: Option<Vec<Value>> = classified
        .get("sheets")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned());
    let sheet_count = sheets_vec.as_ref().map_or(0, Vec::len);
    // Files (or pages) that couldn't be read: named; none read at all is the job's error.
    let unreadable = classified.get("unreadable").and_then(Value::as_array).cloned().unwrap_or_default();
    if !unreadable.is_empty() {
        let pages = classified.get("pages").and_then(Value::as_u64).map_or(0, |n| usize::try_from(n).unwrap_or(usize::MAX));
        let none_read = unreadable.len() >= pages.max(1);
        let named: Vec<String> = unreadable
            .iter()
            .take(20)
            .map(|u| {
                let file = u.get("file").and_then(Value::as_str).unwrap_or("?");
                let error = u.get("error").and_then(Value::as_str).unwrap_or("not readable");
                format!("{file}: {}", error.chars().take(120).collect::<String>())
            })
            .collect();
        let more = unreadable.len().saturating_sub(named.len());
        job.add_finding(
            StageName::Classify,
            &if none_read {
                format!("None of the print set's {} file(s) could be read", unreadable.len())
            } else {
                format!("{} of the print set's files could not be read", unreadable.len())
            },
            &format!("{}{}", named.join("; "), if more > 0 { format!("; and {more} more") } else { String::new() }),
            if none_read { 5 } else { 4 },
            vec!["Check that each file is a PDF that opens".into(), "Replace the damaged files and start the job again".into()],
            None,
            none_read,
        );
    }
    if sheet_count == 0 && unreadable.is_empty() {
        job.add_finding(
            StageName::Classify,
            "Classify found 0 sheets in the print set",
            "A classify stage that yields 0 sheets cannot proceed",
            5,
            vec!["Check that the PDF folder is correct".into(), "Re-import with a different path".into()],
            None,
            true,
        );
    }
    // No plan view: the job declines here (a blocking finding), saying which sheets it read.
    if let Some(why) = &no_plans {
        s.echo(format!("job: {why}"));
        job.add_finding(
            StageName::Classify,
            why,
            "A building model is built from the set's floor plans (and the trades' plans over them). Every sheet's title block names it as something else, and no view on it is titled as a plan, so no stage after classify would find anything to build",
            5,
            vec![
                "Check that the path holds the floor plans (a folder of the set's PDFs, or the merged set)".into(),
                "A sheet that is a plan after all: job.sheets.set {\"<number>\": {\"type\": \"plan\"}} and the job goes on from it".into(),
            ],
            None,
            true,
        );
    }

    // One number printed on different sheets: each sheet was kept (`<number>~2`); the set's
    // numbering is to be checked (a misprint, or a page whose number was read elsewhere).
    let clashes = classified.get("number_conflicts").and_then(Value::as_array).cloned().unwrap_or_default();
    if !clashes.is_empty() {
        let named: Vec<String> = clashes
            .iter()
            .take(20)
            .map(|c| {
                let number = c.get("number").and_then(Value::as_str).unwrap_or("?");
                let sources: Vec<&str> =
                    c.get("sources").and_then(Value::as_array).map(|v| v.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                format!("{number} on {}", sources.join(", "))
            })
            .collect();
        let more = clashes.len().saturating_sub(named.len());
        job.add_finding(
            StageName::Classify,
            &format!("{} sheet number(s) are printed on different sheets", clashes.len()),
            &format!(
                "Their titles and contents differ, so they are no copies: each sheet was kept as its own entry (<number>~2). {}{}",
                named.join("; "),
                if more > 0 { format!("; and {more} more") } else { String::new() }
            ),
            3,
            vec!["Check the sheet numbers in those pages' title blocks".into()],
            None,
            false,
        );
    }

    // MUST 2: Check each sheet's discipline; ask when unknown.
    classify_questions(&sheets_vec, job, &classified)?;
    // Q6514: a floor with no sheet titled as its floor plan while a sheet titled so was filed as
    // something else is asked, not built from another plan of the floor without a word.
    let filed_otherwise = classified.get("floor_plans_filed_otherwise").and_then(Value::as_array).cloned().unwrap_or_default();
    for f in filed_otherwise.iter().take(MAX_QUESTIONS_PER_STAGE) {
        let q = floor_plan_filed_question(job, f);
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::Classify) {
            st.questions.push(q);
        }
    }

    // MUST 3 (typicalfloors): a level with an architectural plan but no plan for a trade
    // gets a finding.
    if let Some(ref sheets) = sheets_vec {
        check_missing_trade_plans(sheets, job);
    }

    // Q6516: how each sheet's lettering read (the share drawn as strokes, the words read off
    // them, how sure).
    super::strokesheets::lettering_report(job, &mut classified);

    // The sheet-index checkpoint (Q6517): the reading of every sheet as one packet, checked
    // before the build.
    if sheet_count > 0 {
        let summary = super::sheetcheck::write_packet(job, &packet_dir);
        let q = sheet_index_question(job, &summary);
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::Classify) {
            st.questions.push(q);
        }
        classified["sheet_index"] = summary;
    }

    job.audit("stage_run", "pipeline", None, Some(StageName::Classify), Some(json!({"sheets": sheet_count})));
    Ok(classified)
}

/// A question for each sheet the classifier is unsure of (its kind, discipline or level), with its crop and choices (a step of [`run_classify`]).
pub(super) fn classify_questions(sheets_vec: &Option<Vec<Value>>, job: &mut GuidedJob, classified: &Value) -> Result<()> {
    if let Some(sheets) = sheets_vec {
        let mut unknown_count = 0usize;
        for sheet in sheets.iter().take(MAX_QUESTIONS_PER_STAGE) {
            let number = sheet.get("number").and_then(Value::as_str).unwrap_or("?");
            let title = sheet.get("title").and_then(Value::as_str).unwrap_or("");
            let discipline = sheet.get("discipline").and_then(Value::as_str).unwrap_or("unknown");

            if discipline == "unknown" {
                unknown_count += 1;
                // Try to infer from title text.
                let inferred = infer_discipline_from_title(title);
                if let Some(disc) = inferred {
                    // Low confidence — ask to confirm.
                    let qid = job.next_qid(StageName::Classify);
                    let q = Question {
                        id: qid.clone(),
                        stage: StageName::Classify,
                        question: format!("Sheet {number} titled \"{title}\" — discipline looks like {disc} from the title. Confirm?",),
                        why: format!("Sheet number has no recognized prefix; title suggests {disc}"),
                        choices: vec![
                            format!("Yes, {disc}"),
                            "A (Architectural)".into(),
                            "E (Electrical)".into(),
                            "M (Mechanical)".into(),
                            "P (Plumbing)".into(),
                            "Other".into(),
                        ],
                        evidence: Some(QuestionEvidence {
                            crop_png_path: None,
                            sheet: Some(number.to_string()),
                            at: None,
                            values: Some(json!({"number": number, "title": title, "inferred": disc})),
                            handles: Vec::new(),
                            tiled_crops: None,
                            leftovers: Vec::new(),
                        }),
                        default: Some(format!("Yes, {disc}")),
                        answer_schema: Some(json!({"type": "string"})),
                        answer: None,
                        answered_by: None,
                        answered_at: None,
                        kind: QuestionKind::Doubt,
                    };
                    job.add_question_to_worklist(&q);
                    if let Some(st) = job.stage_mut(StageName::Classify) {
                        st.questions.push(q);
                    }
                } else {
                    // Cannot infer at all — ask.
                    let qid = job.next_qid(StageName::Classify);
                    let q = Question {
                        id: qid.clone(),
                        stage: StageName::Classify,
                        question: format!("Sheet {number} titled \"{title}\" — what discipline is this sheet?",),
                        why: "Cannot determine discipline from sheet number or title".into(),
                        choices: vec![
                            "A (Architectural)".into(),
                            "E (Electrical)".into(),
                            "M (Mechanical)".into(),
                            "P (Plumbing)".into(),
                            "S (Structural)".into(),
                            "Other".into(),
                        ],
                        evidence: Some(QuestionEvidence {
                            crop_png_path: None,
                            sheet: Some(number.to_string()),
                            at: None,
                            values: Some(json!({"number": number, "title": title})),
                            handles: Vec::new(),
                            tiled_crops: None,
                            leftovers: Vec::new(),
                        }),
                        default: Some("Other".into()),
                        answer_schema: Some(json!({"type": "string"})),
                        answer: None,
                        answered_by: None,
                        answered_at: None,
                        kind: QuestionKind::Doubt,
                    };
                    job.add_question_to_worklist(&q);
                    if let Some(st) = job.stage_mut(StageName::Classify) {
                        st.questions.push(q);
                    }
                }
            }
        }
        if unknown_count > 0 {
            job.add_finding(
                StageName::Classify,
                &format!("{unknown_count} sheet(s) have unknown discipline"),
                "Sheets without a recognized discipline prefix or title keyword need manual classification",
                3,
                Vec::new(),
                None,
                false,
            );
        }
        // A plan whose title names no level: in a one-level building it was given that level,
        // to confirm; with several levels it has none (it is read as nothing) until the answer
        // says which, so auto mode never puts it on a level.
        let level_codes: Vec<String> = classified
            .get("levels")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|l| l.get("name").and_then(Value::as_str)).map(str::to_string).collect())
            .unwrap_or_default();
        let uncertain = |sh: &&Value| matches!(sh.get("level_source").and_then(Value::as_str), Some("default" | "ask")) && !is_spec_sheet(sh);
        for sheet in sheets.iter().filter(uncertain).take(MAX_QUESTIONS_PER_STAGE) {
            let q = plan_level_question(job, sheet, &level_codes);
            job.add_question_to_worklist(&q);
            if let Some(st) = job.stage_mut(StageName::Classify) {
                st.questions.push(q);
            }
        }
    }
    Ok(())
}

/// Flags the sheet-index checkpoint's question shows (an agent's answer stays small).
pub(super) const SHEET_INDEX_FLAGS_SHOWN: usize = 40;

/// The sheet-index checkpoint's question (Q6517): its packet, contact sheet and flags as the
/// evidence; "Correct" builds on the reading, an object of corrections (as `job.sheets.set`
/// takes) corrects it. Told to go on (`sheet_check: false`), it is answered so.
pub(super) fn sheet_index_question(job: &mut GuidedJob, summary: &Value) -> Question {
    let flags = summary.get("flags").and_then(Value::as_array).cloned().unwrap_or_default();
    let sheets = summary.get("sheets").and_then(Value::as_u64).unwrap_or(0);
    let said: Vec<String> = flags.iter().take(12).filter_map(|f| f.get("says").and_then(Value::as_str)).map(str::to_string).collect();
    let go_on = !job.sheet_check && !job.auto;
    // Readings below the job's bar (Q6836): the checkpoint is always asked, in auto mode too, with
    // the first low reading's page as its picture; the job never builds on them unanswered.
    let low = summary.get("below_bar").and_then(Value::as_array).cloned().unwrap_or_default();
    let doubted = job.sheet_check && !low.is_empty();
    let low_said: Vec<String> = low
        .iter()
        .take(8)
        .filter_map(|l| {
            Some(format!(
                "{} ({} sure): {}",
                l.get("sheet").and_then(Value::as_str).filter(|s| !s.is_empty()).or_else(|| l.get(key::LEVEL).and_then(Value::as_str))?,
                l.get(key::CONFIDENCE)?,
                l.get("says")?.as_str()?
            ))
        })
        .collect();
    let crop = low
        .iter()
        .find_map(|l| l.get("picture").and_then(Value::as_str))
        .or_else(|| summary.get("contact_sheet").and_then(Value::as_str))
        .map(str::to_string);
    let id = job.next_qid(StageName::Classify);
    if doubted {
        job.always_ask.insert(id.clone());
    }
    Question {
        id,
        stage: StageName::Classify,
        question: super::sheetcheck::SHEET_INDEX_QUESTION.to_string(),
        why: format!(
            "{sheets} sheet(s) read; {} flagged{}{}.{} Look at the packet and the page pictures; answer \"Correct\", or one object of corrections {{\"<number>\": {{type?, level?, title?, discipline?, scale?, plan_view?, not_built?, tables?, views?, not_linework?, registration?, symbols?}}}} (job.sheets.set takes the same; job.sheets.review {{sheet}} shows everything read on one sheet)",
            flags.len(),
            if said.is_empty() { String::new() } else { format!(": {}", said.join("; ")) },
            if flags.len() > said.len() { format!("; and {} more in the packet", flags.len() - said.len()) } else { String::new() },
            if doubted {
                format!(
                    " {} reading(s) below the job's confidence bar of {}, asked even in auto mode: {}{}.",
                    low.len(),
                    super::sheetanswers::bar(job),
                    low_said.join("; "),
                    if low.len() > low_said.len() { "; …" } else { "" }
                )
            } else {
                String::new()
            }
        ),
        choices: vec!["Correct".into()],
        evidence: Some(QuestionEvidence {
            crop_png_path: crop,
            sheet: None,
            at: None,
            values: Some(json!({
                "below_bar": low,
                "confidence_bar": super::sheetanswers::bar(job),
                "packet": summary.get("packet"),
                "contact_sheet": summary.get("contact_sheet"),
                "pictures": summary.get("pictures"),
                "sheets": sheets,
                // (the packet lists them all)
                "flags": flags.iter().take(SHEET_INDEX_FLAGS_SHOWN).collect::<Vec<_>>(),
                "flags_total": flags.len(),
            })),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some("Correct".into()),
        answer_schema: Some(json!({"type": "object"})),
        answer: go_on.then(|| json!("Correct")),
        answered_by: go_on.then(|| "go_on".to_string()),
        answered_at: go_on.then(now_iso),
        kind: QuestionKind::Doubt,
    }
}

/// The question for a plan whose title names no level (`level_source` `default` or `ask`): with
/// a level given (a one-level building), is it that one; with none, which of the set's levels
/// (`level_codes`) it shows, "Not a level plan" by default (auto mode never puts it on a level).
pub(super) fn plan_level_question(job: &mut GuidedJob, sheet: &Value, level_codes: &[String]) -> Question {
    let number = sheet.get("number").and_then(Value::as_str).unwrap_or("?");
    let title = sheet.get("title").and_then(Value::as_str).unwrap_or("");
    let level = sheet.get(key::LEVEL).and_then(Value::as_str).unwrap_or("");
    let (question, choices, default) = if level.is_empty() {
        let mut choices: Vec<String> = level_codes.iter().take(20).map(|c| level_name(c)).collect();
        choices.push("Not a level plan".into());
        (format!("Plan sheet {number} \"{title}\" names no level — which level does it show?"), choices, "Not a level plan".to_string())
    } else {
        (
            format!("Plan sheet {number} \"{title}\" names no level — is it {}?", level_name(level)),
            vec![level_name(level), "Another level".into(), "Not a level plan".into()],
            level_name(level),
        )
    };
    Question {
        id: job.next_qid(StageName::Classify),
        stage: StageName::Classify,
        question,
        why: "Neither the sheet title, its view titles nor its number say which level the plan shows".into(),
        choices,
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: Some(number.to_string()),
            at: None,
            values: Some(json!({"number": number, "title": title, key::LEVEL: level, "levels": level_codes, "sources": sheet.get("sources")})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some(default),
        answer_schema: Some(json!({"type": "string"})),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Doubt,
    }
}

/// The start of the question for a sheet titled as a floor plan but filed as something else.
pub(super) const FLOOR_PLAN_FILED_QUESTION: &str = "Sheet titled as a floor plan but filed as";

/// The answer that makes such a sheet its level's floor plan.
pub(super) const FLOOR_PLAN_FILED_YES: &str = "It is the floor plan";

/// The question for a sheet whose title names a floor plan that classify filed as something else
/// while a level has no sheet titled as its floor plan (`{sheet, title, type, level}`, Q6514):
/// is it that floor plan? Kept as filed by default (it may be the floor's notes or details); the
/// answer that it is makes it the level's plan.
pub(super) fn floor_plan_filed_question(job: &mut GuidedJob, f: &Value) -> Question {
    let number = f.get("sheet").and_then(Value::as_str).unwrap_or("?");
    let title = f.get("title").and_then(Value::as_str).unwrap_or("");
    let kind = f.get("type").and_then(Value::as_str).unwrap_or("other");
    let level = f.get(key::LEVEL).and_then(Value::as_str).unwrap_or("");
    let floor = if level.is_empty() { "the building".to_string() } else { level_name(level) };
    let keep = format!("Keep it as {kind}");
    Question {
        id: job.next_qid(StageName::Classify),
        stage: StageName::Classify,
        question: format!(
            "{FLOOR_PLAN_FILED_QUESTION} {kind}: {number} \"{title}\" — {floor} has no sheet titled as its floor plan. Is this sheet its floor plan?"
        ),
        why: "The sheet's title names a floor plan, but no part of it was read as one; the floor is otherwise built from another of its plans (a finish, tile or furniture plan)".into(),
        choices: vec![FLOOR_PLAN_FILED_YES.into(), keep.clone()],
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: Some(number.to_string()),
            at: None,
            values: Some(json!({"number": number, "title": title, "type": kind, key::LEVEL: level})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some(keep),
        answer_schema: Some(json!({"type": "string"})),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Doubt,
    }
}

/// Check for levels that have an architectural plan but no MEP plan for a discipline.
pub(super) fn check_missing_trade_plans(sheets: &[Value], job: &mut GuidedJob) {
    let is_plan = |sh: &Value| {
        let t = sh.get("type").or_else(|| sh.get("sheet_type")).and_then(Value::as_str).unwrap_or("");
        matches!(t, "plan" | "enlarged_plan")
    };
    let disc_of = |sh: &Value| sh.get("discipline").and_then(Value::as_str).unwrap_or("").to_ascii_uppercase();
    let levels_of = |sh: &Value| -> Vec<String> {
        let mut out: Vec<String> =
            sh.get("levels").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
        if out.is_empty()
            && let Some(l) = sh.get(key::LEVEL).and_then(Value::as_str).filter(|l| !l.is_empty())
        {
            out.push(l.to_string());
        }
        out
    };
    // Collect levels that have architectural plans.
    let mut arch_levels: Vec<String> = Vec::new();
    for sh in sheets.iter().filter(|s| is_plan(s) && disc_of(s) == "A") {
        for l in levels_of(sh) {
            if l.parse::<u32>().is_ok() && !arch_levels.contains(&l) {
                arch_levels.push(l.clone());
            }
        }
    }
    arch_levels.sort_by_key(|l| l.parse::<u32>().unwrap_or(u32::MAX));
    if arch_levels.len() < 2 {
        return; // Only meaningful when there are multiple levels.
    }
    // For each trade, check which levels have coverage.
    for disc in ["E", "M", "P"] {
        let mut covered: Vec<String> = Vec::new();
        for sh in sheets.iter().filter(|s| is_plan(s) && disc_of(s) == disc) {
            for l in levels_of(sh) {
                if !covered.contains(&l) {
                    covered.push(l.clone());
                }
            }
        }
        let missing: Vec<&str> = arch_levels.iter().filter(|l| !covered.contains(l)).map(String::as_str).collect();
        if !missing.is_empty() && !covered.is_empty() {
            let trade = match disc {
                "E" => "electrical",
                "M" => "mechanical",
                "P" => "plumbing",
                _ => disc,
            };
            for l in &missing {
                job.add_finding(
                    StageName::Classify,
                    &format!("Level {l} has no {trade} ({disc}) plan"),
                    &format!("Architectural plans exist for levels {arch_levels:?} but no {disc} plan covers level {l}; devices and MEP on this level will be empty unless a typical-floor sheet is added"),
                    2,
                    vec![format!("Check if a {disc} sheet covers this level (TYPICAL or multi-level title)")],
                    None,
                    false,
                );
            }
        }
    }
}

/// Infer discipline from title text (MUST 2 fallback).
pub fn infer_discipline_from_title(title: &str) -> Option<&'static str> {
    let upper = title.to_uppercase();
    // Discipline keywords in the title or keynote headers (rule data `sheets.title_discipline`).
    cadaddy_mepfix::wordrules::groups("sheets.title_discipline")
        .iter()
        .find(|(_, keywords)| keywords.iter().any(|kw| upper.contains(kw)))
        .map(|(disc, _)| *disc)
}

/// Run the levels stage: detect levels, scales, elevations (MUST 1, 3).
/// Levels from: (1) levels.read, (2) plan titles ("ELECTRICAL - 3RD FLOOR").
/// Multiple plans on one sheet → split into levels. Ask floor-to-floor if no level notes.
pub(super) fn run_levels(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    let levels_result = s.execute("levels.read", &json!({"apply": true}))?;
    let levels = levels_result.get("levels").and_then(Value::as_array);
    let level_count = levels.map_or(0, Vec::len);

    // The sheet index's levels come first: the levels the plan titles name, with elevations
    // where the sections and elevations mark them. levels.read's notes (which may include a
    // site sheet's spot elevations) are used only when the index has none.
    let mut title_levels: Vec<Value> = Vec::new();
    if let Some(index_levels) = job.index.as_ref().and_then(|i| i.get("levels")).and_then(Value::as_array) {
        for l in index_levels.iter().take(MAX_QUESTIONS_PER_STAGE) {
            let Some(name) = l.get("name").and_then(Value::as_str) else { continue };
            // Q6018: sheets may be strings or {sheet, typical} objects.
            let raw_sheets = l.get("sheets").and_then(Value::as_array);
            let sheet_name = |v: &Value| v.as_str().map(str::to_string).or_else(|| v.get("sheet").and_then(Value::as_str).map(str::to_string));
            let first_sheet = raw_sheets.and_then(|a| a.first()).and_then(sheet_name).unwrap_or_else(|| "?".into());
            // Pass through the sheets as-is (objects with typical flags when present).
            let sheets_val = l.get("sheets").cloned().unwrap_or(json!([]));
            title_levels.push(json!({
                "name": name,
                "sheet": first_sheet,
                "sheets": sheets_val,
                // Marked on the sections: no title guess to confirm.
                "source": if l.get("elevation_ft").and_then(Value::as_f64).is_some() { "sheet index" } else { "title" },
                "elevation_ft": l.get("elevation_ft"),
                "height_ft": l.get("height_ft"),
            }));
        }
    }
    if level_count == 0
        && title_levels.is_empty()
        && let Some(sheets) = &job.sheets
        && let Some(sheet_arr) = sheets.get("sheets").and_then(Value::as_array)
    {
        for sheet in sheet_arr {
            let number = sheet.get("number").and_then(Value::as_str).unwrap_or("?");
            let title = sheet.get("title").and_then(Value::as_str).unwrap_or("");
            let extracted = extract_levels_from_title(title);
            for lvl in extracted {
                title_levels.push(json!({
                    "name": lvl,
                    "sheet": number,
                    "source": "title",
                    "elevation_ft": null,
                }));
            }
        }
    }

    // Deduplicate title-extracted levels by name before consuming.
    {
        let mut seen = std::collections::HashSet::new();
        title_levels.retain(|v| {
            let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            seen.insert(name)
        });
    }
    let title_level_count = title_levels.len();
    let from_index = !title_levels.is_empty();
    let mut effective_levels = match levels.filter(|l| !l.is_empty()) {
        Some(lvls) if title_levels.is_empty() => lvls.clone(),
        _ => title_levels,
    };
    // None read: the levels an answer named, a storey apart, into the spec.
    if effective_levels.is_empty() && !job.levels_given.is_empty() {
        effective_levels = levels_from_answer(s, job)?;
    }
    let effective_count = effective_levels.len();

    // Readings levels.read refused (they break the levels' order) or set aside (site sheets).
    let index_warnings = job.index.as_ref().and_then(|i| i.get("level_warnings")).and_then(Value::as_array);
    let refused: Vec<String> = ["warnings", "ignored"]
        .iter()
        .filter_map(|k| levels_result.get(*k).and_then(Value::as_array))
        .chain(index_warnings)
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .take(MAX_QUESTIONS_PER_STAGE)
        .collect();
    if !refused.is_empty() {
        job.add_finding(
            StageName::Levels,
            &format!("{} level reading(s) not used: {}", refused.len(), refused.join("; ")),
            "Level elevations rise with the level number, and a civil or site sheet's elevations are spot elevations on the site datum",
            2,
            vec!["Check the sections' level marks".into(), "Set a level's elevation with levels.set".into()],
            None,
            false,
        );
    }

    // MUST 1: No empty success.
    if effective_count == 0 {
        job.add_finding(
            StageName::Levels,
            "No levels found from scale notes or plan titles",
            "The levels stage exists to find building levels; 0 means the pipeline cannot assign rooms or devices to floors",
            4,
            vec!["Provide level names manually".into(), "Check that the print set contains plan sheets".into()],
            None,
            false,
        );
        // Ask for levels.
        let qid = job.next_qid(StageName::Levels);
        let q = Question {
            id: qid,
            stage: StageName::Levels,
            question: "No levels detected. What are the building levels? (e.g. \"1, 2, 3, R\")".into(),
            why: "No level notes found in the plans and no floor names in titles".into(),
            choices: Vec::new(),
            evidence: None,
            default: Some("1".into()),
            answer_schema: Some(json!({"type": "string"})),
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Doubt,
        };
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::Levels) {
            st.questions.push(q);
        }
    }

    // Process each detected level.
    levels_questions(&effective_levels, job)?;

    // Level conflicts.
    levels_conflicts_and_heights(&levels_result, job, &effective_levels, effective_count)?;

    job.audit(
        "stage_run",
        "pipeline",
        None,
        Some(StageName::Levels),
        Some(json!({"levels_detected": level_count, "levels_from_titles": title_level_count, "effective": effective_count})),
    );
    let mut out = levels_result;
    if (level_count == 0 || from_index)
        && effective_count > 0
        && let Some(o) = out.as_object_mut()
    {
        // The levels the job goes on with: the sheet index's (the plan titles').
        o.insert("levels_read".into(), json!(level_count));
        o.insert("levels".into(), json!(effective_levels));
    }
    Ok(out)
}

/// The levels' conflicts between sheets, the levels' elevations read off the sections and the floor-to-floor heights asked (a step of [`run_levels`]).
pub(super) fn levels_conflicts_and_heights(
    levels_result: &Value,
    job: &mut GuidedJob,
    effective_levels: &[Value],
    effective_count: usize,
) -> Result<()> {
    if let Some(conflicts) = levels_result.get("conflicts").and_then(Value::as_array)
        && conflicts.len() > 1
    {
        let qid = job.next_qid(StageName::Levels);
        let q = Question {
            id: qid,
            stage: StageName::Levels,
            question: format!("{} level conflicts found — review them?", conflicts.len()),
            why: "Multiple levels have conflicting elevations across sheets".into(),
            choices: vec!["Review each".into(), "Accept detected values".into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: None,
                at: None,
                values: Some(json!({"conflicts": conflicts})),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("Accept detected values".into()),
            answer_schema: None,
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Doubt,
        };
        if let Some(st) = job.stage_mut(StageName::Levels) {
            st.questions.push(q);
        }
    }

    // MUST 3: Multiple plans on one sheet → split into levels and ask to confirm.
    {
        let mut by_sheet: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for level in effective_levels {
            if let Some(sheet) = level.get("sheet").and_then(Value::as_str) {
                let name = level.get("name").and_then(Value::as_str).unwrap_or("?");
                by_sheet.entry(sheet.to_string()).or_default().push(name.to_string());
            }
        }
        for (sheet, names) in &by_sheet {
            if names.len() > 1 {
                let qid = job.next_qid(StageName::Levels);
                let q = Question {
                    id: qid,
                    stage: StageName::Levels,
                    question: format!("Sheet {sheet} contains {} plans ({}) — confirm these are separate levels?", names.len(), names.join(", "),),
                    why: "Multiple plan areas detected on one sheet; each needs its own level".into(),
                    choices: vec!["Yes, assign as shown".into(), "No, different assignment".into()],
                    evidence: Some(QuestionEvidence {
                        crop_png_path: None,
                        sheet: Some(sheet.clone()),
                        at: None,
                        values: Some(json!({"plans": names})),
                        handles: Vec::new(),
                        tiled_crops: None,
                        leftovers: Vec::new(),
                    }),
                    default: Some("Yes, assign as shown".into()),
                    answer_schema: None,
                    answer: None,
                    answered_by: None,
                    answered_at: None,
                    kind: QuestionKind::Doubt,
                };
                if let Some(st) = job.stage_mut(StageName::Levels) {
                    st.questions.push(q);
                }
            }
        }
    }

    // MUST 3: Ask floor-to-floor height if no level notes provide elevations.
    let has_elevations = effective_levels.iter().any(|l| l.get("elevation_ft").and_then(Value::as_f64).is_some());
    if effective_count > 0 && !has_elevations {
        let qid = job.next_qid(StageName::Levels);
        let level_names: Vec<&str> = effective_levels.iter().filter_map(|l| l.get("name").and_then(Value::as_str)).collect();
        let q = Question {
            id: qid,
            stage: StageName::Levels,
            question: format!("No level notes with elevations found. What is the floor-to-floor height for levels {}?", level_names.join(", "),),
            why: "Elevations are needed for 3D model placement; no level notes found on sheets".into(),
            choices: vec!["10'-0\" (typical commercial)".into(), "12'-0\"".into(), "9'-0\" (typical residential)".into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: None,
                at: None,
                values: Some(json!({"levels": level_names, "has_elevations": false})),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("10'-0\" (typical commercial)".into()),
            answer_schema: Some(json!({"type": "string"})),
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Doubt,
        };
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::Levels) {
            st.questions.push(q);
        }
    }
    Ok(())
}

/// A question for each level read whose elevation or name is unsure (by the sheets that print it), with its crop (a step of [`run_levels`]).
pub(super) fn levels_questions(effective_levels: &[Value], job: &mut GuidedJob) -> Result<()> {
    for (i, level) in effective_levels.iter().take(MAX_QUESTIONS_PER_STAGE).enumerate() {
        let name = level.get("name").and_then(Value::as_str).unwrap_or("?");
        let elevation = level.get("elevation_ft").and_then(Value::as_f64);
        let source = level.get("source").and_then(Value::as_str).unwrap_or("detected");

        // If from title extraction, ask to confirm.
        if source == "title" {
            let sheet = level.get("sheet").and_then(Value::as_str).unwrap_or("?");
            let qid = job.next_qid(StageName::Levels);
            let q = Question {
                id: qid,
                stage: StageName::Levels,
                question: format!("Sheet {sheet} title suggests level \"{name}\" — confirm and provide elevation?",),
                why: "Level extracted from plan title; no scale or level note found".into(),
                choices: vec![format!("Yes, \"{name}\""), "Different name".into(), "Not a level".into()],
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: Some(sheet.to_string()),
                    at: None,
                    values: Some(json!({key::LEVEL: name, "source": "title"})),
                    handles: Vec::new(),
                    tiled_crops: None,
                    leftovers: Vec::new(),
                }),
                default: Some(format!("Yes, \"{name}\"")),
                answer_schema: None,
                answer: None,
                answered_by: None,
                answered_at: None,
                kind: QuestionKind::Doubt,
            };
            job.add_question_to_worklist(&q);
            if let Some(st) = job.stage_mut(StageName::Levels) {
                st.questions.push(q);
            }
        }

        // Check for low confidence scale matches.
        if let Some(matches) = level.get("matches").and_then(Value::as_array) {
            for m in matches {
                let confidence = m.get(key::CONFIDENCE).and_then(Value::as_f64).unwrap_or(1.0);
                if confidence < 0.85 {
                    let scale_text = m.get("scale").and_then(Value::as_str).unwrap_or("unknown");
                    let sheet = m.get("sheet").and_then(Value::as_str).unwrap_or("?");
                    let qid = job.next_qid(StageName::Levels);
                    let q = Question {
                        id: qid,
                        stage: StageName::Levels,
                        question: format!("Sheet {sheet} scale reads {scale_text} — confirm?"),
                        why: format!("Scale note detected with confidence {:.0}%", confidence * 100.0),
                        choices: vec![format!("Yes, {scale_text}"), "No, different scale".into()],
                        evidence: Some(QuestionEvidence {
                            crop_png_path: None,
                            sheet: Some(sheet.to_string()),
                            at: m.get("at").and_then(|a| {
                                let arr = a.as_array()?;
                                Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
                            }),
                            values: Some(json!({"scale": scale_text, key::CONFIDENCE: confidence})),
                            handles: Vec::new(),
                            tiled_crops: None,
                            leftovers: Vec::new(),
                        }),
                        default: Some(format!("Yes, {scale_text}")),
                        answer_schema: Some(json!({"type": "string"})),
                        answer: None,
                        answered_by: None,
                        answered_at: None,
                        kind: QuestionKind::Doubt,
                    };
                    if let Some(st) = job.stage_mut(StageName::Levels) {
                        st.questions.push(q);
                    }
                }
            }
        }

        // Verify sample: for the first N levels, ask the agent to confirm.
        if i < MAX_VERIFY_SAMPLES && source != "title" {
            let qid = job.next_qid(StageName::Levels);
            let q = Question {
                id: qid,
                stage: StageName::Levels,
                question: format!("Level {name}: elevation {:.1} ft — name and elevation correct?", elevation.unwrap_or(0.0)),
                why: "Verify sample: spot-checking detected levels".into(),
                choices: vec!["Correct".into(), "Wrong name".into(), "Wrong elevation".into()],
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: None,
                    values: Some(json!({key::LEVEL: name, "elevation_ft": elevation})),
                    handles: Vec::new(),
                    tiled_crops: None,
                    leftovers: Vec::new(),
                }),
                default: Some("Correct".into()),
                answer_schema: None,
                answer: None,
                answered_by: None,
                answered_at: None,
                kind: QuestionKind::Verify,
            };
            if let Some(st) = job.stage_mut(StageName::Levels) {
                st.verify.push(q);
            }
        }
    }
    Ok(())
}
