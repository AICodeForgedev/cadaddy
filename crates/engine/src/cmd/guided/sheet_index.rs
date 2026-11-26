//! Sheet index, sheet types and levels: what each sheet of the set is.

use super::*;

/// A level as an answer gave it: the elevation and name the user typed, or "Correct".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LevelAnswer {
    /// Feet, as the user gave it (over every reading).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elevation_ft: Option<f64>,
    /// The level's name in the model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The user confirmed what the job read.
    #[serde(default)]
    pub confirmed: bool,
}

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
fn classify_questions(sheets_vec: &Option<Vec<Value>>, job: &mut GuidedJob, classified: &Value) -> Result<()> {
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
                l.get("sheet").and_then(Value::as_str).filter(|s| !s.is_empty()).or_else(|| l.get("level").and_then(Value::as_str))?,
                l.get("confidence")?,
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
    let level = sheet.get("level").and_then(Value::as_str).unwrap_or("");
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
            values: Some(json!({"number": number, "title": title, "level": level, "levels": level_codes, "sources": sheet.get("sources")})),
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
    let level = f.get("level").and_then(Value::as_str).unwrap_or("");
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
            values: Some(json!({"number": number, "title": title, "type": kind, "level": level})),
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
            && let Some(l) = sh.get("level").and_then(Value::as_str).filter(|l| !l.is_empty())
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
fn levels_conflicts_and_heights(levels_result: &Value, job: &mut GuidedJob, effective_levels: &[Value], effective_count: usize) -> Result<()> {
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
fn levels_questions(effective_levels: &[Value], job: &mut GuidedJob) -> Result<()> {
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
                    values: Some(json!({"level": name, "source": "title"})),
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
                let confidence = m.get("confidence").and_then(Value::as_f64).unwrap_or(1.0);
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
                            values: Some(json!({"scale": scale_text, "confidence": confidence})),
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
                    values: Some(json!({"level": name, "elevation_ft": elevation})),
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

/// The levels an answer names (`1, 2, 3, R`, `Level 1; Level 2; Roof`), bottom up: a number is
/// `Level n`, `R` the roof. None when the answer names none.
pub(super) fn parse_level_list(text: &str) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for t in text.split([',', ';', '\n']).map(str::trim).filter(|t| !t.is_empty()).take(MAX_GIVEN_LEVELS + 1) {
        let name = if t.chars().all(|c| c.is_ascii_digit()) {
            format!("Level {t}")
        } else if t.eq_ignore_ascii_case("R") || t.eq_ignore_ascii_case("roof") {
            "Roof".to_string()
        } else if t.chars().count() <= 32 && t.chars().all(|c| c.is_alphanumeric() || " -_.".contains(c)) {
            t.to_string()
        } else {
            return None;
        };
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&name)) {
            out.push(name);
        }
    }
    (!out.is_empty() && out.len() <= MAX_GIVEN_LEVELS).then_some(out)
}

/// Most levels one answer may name.
pub(super) const MAX_GIVEN_LEVELS: usize = 60;

/// Make the levels an answer named in the building spec (none there yet), a storey apart (the
/// floor to floor answered, else 10'), and the levels stage's list of them.
pub(super) fn levels_from_answer(s: &mut Session, job: &GuidedJob) -> Result<Vec<Value>> {
    let (mut sp, _) = super::bspec::current(s, "job levels")?;
    let storey = job.storey_ft.filter(|f| f.is_finite() && *f > 0.0).unwrap_or(10.0);
    let mut out = Vec::new();
    for (i, name) in job.levels_given.iter().enumerate() {
        let elevation = i as f64 * storey;
        if sp.level(name).is_none() {
            let level: cadaddy_walk3d::Level = serde_json::from_value(
                json!({"name": name, "elevation_ft": elevation, "height_ft": storey, "ceiling_ft": (storey - 2.0).max(storey * 0.75)}),
            )
            .map_err(|e| bad("job levels", e.to_string()))?;
            sp.levels.push(level);
        }
        out.push(json!({"name": name, "elevation_ft": elevation, "source": "answer"}));
    }
    sp.levels.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(out)
}

/// Extract level names from a sheet title (MUST 3).
/// Recognises patterns: "ELECTRICAL - 3RD FLOOR", "4TH FLOOR PLAN", "LEVEL 2", etc.
pub fn extract_levels_from_title(title: &str) -> Vec<String> {
    let upper = title.to_uppercase();
    let mut levels = Vec::new();

    // Pattern: ordinal + FLOOR: "3RD FLOOR", "FOURTH FLOOR"
    let ordinals: &[(&str, &str)] = &[
        ("FIRST", "1"),
        ("1ST", "1"),
        ("SECOND", "2"),
        ("2ND", "2"),
        ("THIRD", "3"),
        ("3RD", "3"),
        ("FOURTH", "4"),
        ("4TH", "4"),
        ("FIFTH", "5"),
        ("5TH", "5"),
        ("SIXTH", "6"),
        ("6TH", "6"),
        ("SEVENTH", "7"),
        ("7TH", "7"),
        ("EIGHTH", "8"),
        ("8TH", "8"),
        ("NINTH", "9"),
        ("9TH", "9"),
        ("TENTH", "10"),
        ("10TH", "10"),
        ("BASEMENT", "B1"),
        ("GROUND", "G"),
        ("MEZZANINE", "M"),
        ("PENTHOUSE", "PH"),
        ("ROOF", "R"),
    ];
    for (word, code) in ordinals {
        if upper.contains(word) && (upper.contains("FLOOR") || upper.contains("LEVEL") || upper.contains("PLAN")) {
            levels.push(code.to_string());
        }
    }

    // Pattern: "LEVEL <N>" or "FLOOR <N>"
    for token in upper.split_whitespace().collect::<Vec<_>>().windows(2) {
        if (token[0] == "LEVEL" || token[0] == "FLOOR") && !token[1].is_empty() {
            let num = token[1].trim_matches(|c: char| !c.is_alphanumeric());
            if !num.is_empty() && num.len() <= 4 && !levels.contains(&num.to_string()) {
                levels.push(num.to_string());
            }
        }
    }

    levels
}

/// A sheet of the index no later copy supersedes.
pub(super) fn current_sheet(sh: &Value) -> bool {
    sh.get("superseded_by").and_then(Value::as_str).is_none_or(str::is_empty)
}

/// The type the index gives a sheet (`plan`, `detail`, `unknown`, …).
pub(super) fn sheet_kind(sh: &Value) -> &str {
    sh.get("type").or_else(|| sh.get("sheet_type")).and_then(Value::as_str).unwrap_or("")
}

/// Whether a sheet's title names a reflected ceiling plan (and no floor plan: a sheet that also
/// prints the floor plan is that floor's plan first).
pub(super) fn rcp_sheet_title(sh: &Value) -> bool {
    let t = sh.get("title").and_then(Value::as_str).unwrap_or("").to_ascii_uppercase();
    let ceiling = t.contains("REFLECTED CEILING") || t.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "RCP");
    ceiling && !cadaddy_mepfix::wordrules::words("sheets.floor_plan_title_words").iter().any(|w| t.contains(w))
}

/// Whether the job imports a sheet as one of its plans: the plans, the reflected ceiling plans
/// (a sheet of enlarged RCPs and details too: the ceilings are set per area from them before the
/// MEP goes in) and the partition (wall type) legend (how each wall the plans tag is built); never
/// a sheet of the specification.
pub(super) fn loaded_as_plan(sh: &Value) -> bool {
    let title = sh.get("title").and_then(Value::as_str).unwrap_or("");
    !is_spec_sheet(sh)
        && (matches!(sheet_kind(sh), "plan" | "enlarged_plan" | "rcp")
            || rcp_sheet_title(sh)
            || wall_legend_title(title)
            // A civil utility plan titled with no PLAN in it (`UTILITY LAYOUT`): its services into
            // the building are built (Q6597).
            || super::civilsvc::utility_sheet(sh.get("discipline").and_then(Value::as_str).unwrap_or(""), title))
}

/// The start of the finding of a print set that has no plan view (the job declines at classify).
pub(crate) const NO_PLAN_VIEWS: &str = "The print set has no plan views";

/// Sheets a no-plan finding names.
pub(super) const NO_PLAN_SHEETS_NAMED: usize = 8;

/// Why the print set has no plan view to build a model from (`None`: it has one, or may have).
/// A sheet is or may be a plan when the index loads it as one ([`loaded_as_plan`]), its title or
/// one of its page's view titles names a plan, it is on a level, a plan view was marked on it, or
/// its title couldn't be read (an untitled page is still tried as a plan). A set whose every
/// sheet says it is something else (a part drawing, schedules, details, a cover) builds nothing:
/// the job says so at classify, before the specification search and the sheet imports, instead
/// of running every stage for nothing (Q6329: 7-26 s per such set).
pub(super) fn no_plan_views(job: &GuidedJob) -> Option<String> {
    let sheets: Vec<&Value> = job
        .sheets
        .as_ref()
        .and_then(|v| v.get("sheets"))
        .and_then(Value::as_array)?
        .iter()
        .filter(|sh| current_sheet(sh) && !is_spec_sheet(sh))
        .collect();
    if sheets.is_empty() {
        return None;
    }
    let pages = job.index.as_ref().and_then(|i| i.get("pages"));
    let text = |sh: &Value, k: &str| sh.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let views_name_a_plan = |sh: &Value| {
        let page = sh.get("page").and_then(Value::as_u64).unwrap_or(0);
        let file = text(sh, "file");
        let source = if page == 0 { file } else { format!("{file}#{page}") };
        pages
            .and_then(|p| p.get(&source))
            .and_then(|f| f.get("views"))
            .and_then(Value::as_array)
            .is_some_and(|vs| vs.iter().filter_map(|v| v.get("title").and_then(Value::as_str)).any(cadaddy_mepfix::sheet_facts::names_a_plan))
    };
    let may_be_plan = |sh: &Value| {
        let title = text(sh, "title");
        loaded_as_plan(sh)
            || title.is_empty()
            || cadaddy_mepfix::sheet_facts::names_a_plan(&title)
            || !text(sh, "level").is_empty()
            || sh.get("plan_view").is_some_and(|v| !v.is_null())
            || views_name_a_plan(sh)
    };
    if sheets.iter().any(|sh| may_be_plan(sh)) {
        return None;
    }
    let named: Vec<String> = sheets
        .iter()
        .take(NO_PLAN_SHEETS_NAMED)
        .map(|sh| {
            let kind = Some(sheet_kind(sh)).filter(|k| !k.is_empty()).unwrap_or("unknown");
            format!("{} \"{}\" ({kind})", text(sh, "number"), text(sh, "title"))
        })
        .collect();
    let more = sheets.len().saturating_sub(named.len());
    Some(format!(
        "{NO_PLAN_VIEWS}: none of its {} sheet(s) is a floor, ceiling or trade plan, so there is nothing to build a model from: {}{}",
        sheets.len(),
        named.join("; "),
        if more > 0 { format!("; and {more} more") } else { String::new() }
    ))
}

/// Why plan region `r` is no storey's floor plan to ask a scale for
/// ([`super::planscale::not_a_storey_plan`], Q6582), read off its entry in `sheets` (its type
/// and title) and its lettering (its entry's, else the classify index's); None when it may be one.
pub(super) fn no_storey_plan_why(job: &GuidedJob, sheets: &[&Value], r: &SheetRegion) -> Option<String> {
    let base = |n: &str| n.split('/').next().unwrap_or(n).trim().to_string();
    let same = |x: &Value| x.get("number").and_then(Value::as_str).is_some_and(|x| base(x).eq_ignore_ascii_case(&base(&r.number)));
    let entry = sheets.iter().find(|sh| same(sh)).map(|sh| (*sh).clone());
    let kind = entry.as_ref().map(|sh| sheet_kind(sh).to_string()).unwrap_or_default();
    let title = entry.as_ref().and_then(|sh| sh.get("title").and_then(Value::as_str)).unwrap_or_default().to_string();
    let indexed = job.index.as_ref().and_then(|i| i.get("sheets")).and_then(Value::as_array).and_then(|a| a.iter().find(|x| same(x)).cloned());
    let lettering: Option<cadaddy_mepfix::printset::Lettering> =
        [entry, indexed].into_iter().flatten().find_map(|sh| serde_json::from_value(sh.get("lettering")?.clone()).ok());
    super::planscale::not_a_storey_plan(&r.discipline, &kind, &title, lettering.as_ref())
}

/// Some plan sheets couldn't be read (`failed`, `list` said): a high finding, and a question
/// whose default goes on without them; the files are named, so they can be replaced and the
/// job started again.
pub(super) fn unread_sheets_question(job: &mut GuidedJob, stage: StageName, failed: &[String], list: &str) {
    let what = format!("{} plan sheet(s) could not be read and are not built: {list}", failed.len());
    job.add_finding(
        stage,
        &what,
        "What is drawn on a sheet that isn't read is missing from the model, the takeoff and the estimate",
        4,
        vec!["Replace the damaged files and start the job again".into(), UNREAD_GO_ON.into()],
        None,
        false,
    );
    let q = Question {
        id: job.next_qid(stage),
        stage,
        question: format!("{what}. Go on without them?"),
        why: "The file of each could not be opened as a PDF, DWG or DXF sheet (damaged, moved or not a drawing)".into(),
        choices: vec![UNREAD_GO_ON.into(), "Stop: I'll replace the files and start the job again".into()],
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: None,
            at: None,
            values: Some(json!({"sheets": failed.iter().take(MAX_QUESTIONS_PER_STAGE).collect::<Vec<_>>(), "unread": failed.len()})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some(UNREAD_GO_ON.into()),
        answer_schema: Some(json!({"type": "string"})),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Completeness,
    };
    job.add_question_to_worklist(&q);
    if let Some(st) = job.stage_mut(stage) {
        st.completeness.push(q);
    }
}

/// Import the print set's plan-sheet PDFs into the session's drawing so that
/// stage commands (`rooms.list`, `bspec.draft`, `bim.build`, …) find entities.
///
/// `printset.open` only creates metadata; this bridges to actual drawing content.
/// Each current plan-type sheet (plan / enlarged_plan, its own page of its file) is imported
/// once, side by side (never on top of each other): a level's sheets together, lowest level
/// first, each in its own rectangle (`job.sheet_regions`), so what is read on a sheet carries the
/// sheet's level. A page showing the same sheet as one already imported (the full set and a
/// discipline set) is not imported again. The pages are converted on every core, each file read
/// once, small fills merged ([`super::exchange::import_pdf_pages`]).
pub(super) fn ensure_sheets_loaded(s: &mut Session, job: &mut GuidedJob) -> Result<()> {
    if job.sheets_loaded {
        // Out of memory since the build read them (Q6577): back for a step that reads them,
        // never for one of the stages after the build (they read the model).
        if s.has_parked_sheets() && !s.sheets_stay_out {
            s.load_all_sheets()?;
        }
        return Ok(());
    }
    let sheets_val = match &job.sheets {
        Some(v) => v.clone(),
        None => return Err(bad("guided", "no sheets cached — classify must run first")),
    };
    let sheet_arr = sheets_val.get("sheets").and_then(Value::as_array).cloned().unwrap_or_default();
    let current = |sh: &&Value| current_sheet(sh);
    let kind = |sh: &Value| sheet_kind(sh).to_string();
    let rcp_title = |sh: &Value| rcp_sheet_title(sh);
    let legend_title = |sh: &Value| wall_legend_title(sh.get("title").and_then(Value::as_str).unwrap_or(""));
    let mut plan_sheets: Vec<&Value> = sheet_arr.iter().filter(current).filter(|sh| loaded_as_plan(sh)).collect();
    // The index's level (a plan whose title names none was given one) over the page's own.
    let level_of = |sh: &Value| -> String {
        let number = sh.get("number").and_then(Value::as_str).unwrap_or("");
        let base = number.split('/').next().unwrap_or(number);
        let own = sh.get("level").and_then(Value::as_str).unwrap_or("");
        if !own.is_empty() && number.contains('/') {
            return own.to_string();
        }
        job.index
            .as_ref()
            .and_then(|i| i.get("sheets"))
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|x| x.get("number").and_then(Value::as_str) == Some(base)))
            .and_then(|x| x.get("level"))
            .and_then(Value::as_str)
            .filter(|l| !l.is_empty())
            .unwrap_or(own)
            .to_string()
    };
    // The sheet's entry in the index (its title and where its level came from).
    let index_entry = |base: &str| -> Option<&Value> {
        job.index
            .as_ref()
            .and_then(|i| i.get("sheets"))
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find(|x| x.get("number").and_then(Value::as_str) == Some(base)))
    };
    let level_rank = |l: &str| (l.is_empty(), l == "R", l.parse::<u32>().unwrap_or(u32::MAX), l.to_string());
    plan_sheets.sort_by_key(|sh| level_rank(&level_of(sh)));
    let mut all: Vec<&Value> =
        if plan_sheets.is_empty() { sheet_arr.iter().filter(current).filter(|sh| !is_spec_sheet(sh)).collect() } else { plan_sheets };
    // A several-view sheet (3RD and 4TH FLOOR PLANS) is one entry per view but one page:
    // import each page once, with its lowest level.
    let page_of = |sh: &Value| sh.get("page").and_then(Value::as_u64).filter(|p| *p >= 1).unwrap_or(1);
    let mut seen = std::collections::HashSet::new();
    all.retain(|sh| match sh.get("file").and_then(Value::as_str) {
        Some(f) if !f.is_empty() => seen.insert((f.to_string(), page_of(sh))),
        _ => false,
    });
    let pages: Vec<super::exchange::PdfPage> = all
        .iter()
        .map(|sh| {
            let file = sh.get("file").and_then(Value::as_str).unwrap_or_default();
            // The set's files are named from its folder (a one-PDF set: the PDF's folder; a PDF
            // named without one, `e2e.pdf`, the current folder's, not `/e2e.pdf`).
            let path = set_file_path(&job.pdfs_path, file).to_string_lossy().to_string();
            // Images (logos, scans) aren't used by the job, and must not land in the user's print
            // folder; pattern-sized fills are merged (they are most of a print set's objects).
            let mut params = json!({"page": page_of(sh), "images": false, "fills": "merge"});
            if let Some(k) = sh.get("scale").and_then(Value::as_f64).filter(|k| k.is_finite() && *k > 1.0) {
                params["scale"] = json!(k);
            }
            // The scale an answer gave the sheet (Q6517), over every reading.
            if let Some(k) = sh.get("scale_given").and_then(Value::as_f64).filter(|k| k.is_finite() && *k > 0.0) {
                params["scale"] = json!(k);
            }
            // A plan's scale is its own views' note, never a detail's beside it (Q6518).
            let plan = matches!(sheet_kind(sh), "plan" | "enlarged_plan" | "rcp") || rcp_title(sh);
            super::exchange::PdfPage { path, params, at: None, plan }
        })
        .collect();
    let names: Vec<String> = all
        .iter()
        .map(|sh| {
            let number = sh.get("number").and_then(Value::as_str).unwrap_or("");
            if number.is_empty() { format!("{}#{}", sh.get("file").and_then(Value::as_str).unwrap_or("?"), page_of(sh)) } else { number.to_string() }
        })
        .collect();
    let stage = job.current_stage().map_or(StageName::Rooms, |st| st.name);
    let tag = progress_tag(job, stage);
    let total = pages.len();
    // The objects each sheet's import made (`lo..hi`): each sheet's legend applies to its own
    // symbols only (pages are added one after another, so their handles don't interleave).
    let mut spans: Vec<SheetSpan> = Vec::new();
    let mut last_seed = s.doc().map_or(0, |d| d.handseed);
    let mut on_page = |s: &mut Session, i: usize, r: &super::exchange::PageImport| {
        let name = names.get(i).map_or("?", String::as_str);
        let seed = s.doc().map_or(0, |d| d.handseed);
        if matches!(r, super::exchange::PageImport::Done(_)) && seed > last_seed {
            spans.push(SheetSpan { sheet: name.to_string(), lo: last_seed, hi: seed });
        }
        last_seed = seed;
        let what = match r {
            super::exchange::PageImport::Done(rep) => format!("imported ({} objects)", rep.get("entities").and_then(Value::as_u64).unwrap_or(0)),
            super::exchange::PageImport::Same(j) => format!("same as {}, not imported again", names.get(*j).map_or("?", String::as_str)),
            super::exchange::PageImport::Failed(e) => format!("could not import: {e}"),
        };
        report_progress(
            s,
            json!({"stage": stage.label(), "step": "sheets", "done": i + 1, "total": total, "sheet": name}),
            &format!("{tag}: sheet {}/{total} {name} {what}", i + 1),
        );
    };
    // A cancel stops the import at its next page: the drawing goes back to before it, so the
    // pages are imported once when the job goes on.
    let before = s.doc()?.clone();
    let results = match super::exchange::import_pdf_pages(s, &pages, true, true, &mut on_page) {
        Err(e) if cancel_requested() => {
            *s.doc_mut()? = before;
            return Err(e);
        }
        r => r?,
    };
    drop(before);
    let mut imported = 0usize;
    let mut same = 0usize;
    let mut failed: Vec<String> = Vec::new();
    let mut placed = Vec::new();
    let mut regions = Vec::new();
    let mut typical = Vec::new();
    let mut scales = Vec::new();
    sheets_imported_registered(
        &results,
        &names,
        &all,
        &mut imported,
        &mut scales,
        &kind,
        &level_of,
        &mut typical,
        &mut regions,
        &mut placed,
        &mut same,
        s,
        &mut failed,
        &index_entry,
        &rcp_title,
        &legend_title,
    )?;
    // A sheet that can't be read is said in the job's reply, never left to an empty model
    // reported as done (Q6382): none read stops the job here; some read go on without the rest,
    // asked (auto mode takes the default) and a warning in the reply.
    if !failed.is_empty() {
        let list = failed.iter().take(MAX_QUESTIONS_PER_STAGE).cloned().collect::<Vec<_>>().join("; ");
        let more = failed.len().saturating_sub(MAX_QUESTIONS_PER_STAGE);
        let list = if more > 0 { format!("{list}; and {more} more") } else { list };
        if imported == 0 && same == 0 {
            return Err(bad(
                "guided",
                format!(
                    "none of the set's plan sheets could be read ({} could not be read: {list}), so nothing can be built. Check that each file opens (a PDF, DWG or DXF) and start the job again",
                    failed.len()
                ),
            ));
        }
        unread_sheets_question(job, stage, &failed, &list);
        job.unread_sheets = failed;
    }
    job.sheet_spans.extend(spans);
    job.sheet_scales = scales;
    // What the answers say is no building (Q6836: a detail's rectangle, linework that is no wall
    // or no device), kept out before anything reads the sheets.
    let kept_out = super::sheetanswers::keep_out(s.doc_mut()?, job, &regions, &job.sheet_spans, &job.sheet_scales);
    for k in kept_out.iter().take(MAX_QUESTIONS_PER_STAGE) {
        progress_line(&format!("  sheet {}: {} object(s) kept out of the reading by answers", k["sheet"].as_str().unwrap_or("?"), k["left_out"]));
    }
    job.kept_out = kept_out;
    let mut clock = StepClock::new("sheets");
    // Each sheet's border and title block: what is read there is never building.
    let rects: Vec<[f64; 4]> = regions.iter().map(|r| r.rect).collect();
    for (r, f) in regions.iter_mut().zip(sheet_frames(s.doc()?, &rects)) {
        r.area = Some(f.area);
        r.title_block = f.title_block;
    }
    clock.done("sheet borders and title blocks");
    // A plan whose scale isn't printed takes it from a plan of its floor that prints its own,
    // when their outlines agree at one ratio (Q6360); before its dimension strings' too.
    // A plan read at a note its set's other plans of its paper size disagree with (a detail's
    // note, a misread one) is weighed against its floor's plan too: its fit is its scale (Q6518).
    let doubted: Vec<String> =
        plans_off_set_scale(&job.sheet_scales).into_iter().filter(|o| matches!(o.how, "note" | "lettering")).map(|o| o.sheet).collect();
    let mut why_not = Vec::new();
    let mut fits = super::grids::FitStats::default();
    // Each plan sheet's views as classify read them off its page (Q6674: a trade plan at paper
    // size is weighed view by view); a sheet that is no storey's floor plan (a cover, general,
    // civil or structural sheet: Q6582) is not, and stays left out.
    let page_views: BTreeMap<String, Vec<super::planscale::PageView>> = regions
        .iter()
        .filter(|r| r.view.is_none() && matches!(r.kind.as_str(), "plan" | "rcp") && no_storey_plan_why(job, &all, r).is_none())
        .map(|r| {
            let n = r.number.split('/').next().unwrap_or(&r.number).trim().to_ascii_uppercase();
            let v = super::planscale::page_views(super::sheetcheck::sheet_page(job, &n));
            (n, v)
        })
        .collect();
    let rescaled = super::planscale::scale_from_same_floor(
        s.doc_mut()?,
        &mut regions,
        &mut job.sheet_scales,
        &job.sheet_spans,
        &doubted,
        &page_views,
        &mut why_not,
        &mut fits,
    );
    clock.done(&format!("plan scales from the plans of the same floor ({} linework fits)", fits.fits));
    for w in why_not.iter().take(MAX_QUESTIONS_PER_STAGE) {
        progress_line(&format!("  sheet {w}"));
    }
    // A fit too large to weigh pair by pair (a sheet tried at a site scale) weighed a sample:
    // said, never silent.
    let k_in = sheets_rescaled_said(&fits, job, stage, &rescaled, s, &mut regions, &mut clock)?;
    let paper = sheets_scale_findings(job, s, stage, k_in)?;
    // A sheet printing two levels' plans: each level takes only its own view.
    let typical_sheets: BTreeSet<String> = regions.iter().zip(&typical).filter(|(_, t)| **t).map(|(r, _)| r.number.clone()).collect();
    clock.done("plan scale findings");
    let regions = split_view_regions(s.doc()?, regions, &typical);
    clock.done("several-view sheets split by level");
    // What answers said of the sheets (Q6517): the plan's own rectangle, a sheet left out; a
    // level with no floor plan is not built from its finish plans.
    let regions = answered_regions(job, regions, &all, &job.sheet_scales);
    // A plan nothing scaled is always asked for its scale, and a level too small to be a
    // building is a high finding, always asked (Q6360): never built at the sheet's units.
    let mut regions = regions;
    scale_questions(job, stage, &mut regions, &paper, &all, super::perceive::units_per_inch(s.doc()?));
    clock.done("answers and scale questions");
    // Each plan sheet's view (Q6515): which one is the plan, its rectangle and scale; a sheet of
    // several views none of which is titled as its plan is a finding, never taken whole silently.
    let (views, unclear) = plan_view_report(s.doc()?, &regions, &typical_sheets, &job.sheet_scales);
    clock.done("each plan sheet's view");
    if !views.is_empty() {
        let list: Vec<String> = views
            .iter()
            .take(MAX_QUESTIONS_PER_STAGE)
            .map(|v| format!("{} \"{}\" {} at {}", v["sheet"].as_str().unwrap_or(""), v["plan_view"].as_str().unwrap_or(""), v["rect"], v["scale"]))
            .collect();
        progress_line(&format!("  plan views: {} sheet(s) read in their plan's view only: {}", views.len(), list.join("; ")));
    }
    for (sheet, at, blocks) in unclear.iter().take(MAX_QUESTIONS_PER_STAGE) {
        job.add_finding(
            stage,
            &format!("Sheet {sheet} prints {} views and none is titled as its plan: the whole sheet is read as the plan", blocks.len()),
            "Details, sections, schedules and notes read as the plan put their lines in the walls and their words in the rooms, and the level's footprint takes the whole sheet",
            3,
            vec!["Give the plan view's rectangle (one of the blocks listed)".into(), "Keep the whole sheet as the plan".into()],
            Some(QuestionEvidence {
                crop_png_path: None,
                sheet: Some(sheet.clone()),
                at: Some(*at),
                values: Some(json!({"views": blocks.iter().map(|b| b.map(|v| v.round())).collect::<Vec<_>>()})),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            false,
        );
    }
    if !views.is_empty() || !unclear.is_empty() {
        job.audit(
            "plan_views",
            "pipeline",
            None,
            None,
            Some(json!({"views": views, "unclear": unclear.iter().map(|(s, _, b)| json!({"sheet": s, "views": b})).collect::<Vec<_>>()})),
        );
    }
    job.sheet_regions = regions;
    job.sheets_loaded = true;
    job.audit(
        "sheets_loaded",
        "pipeline",
        None,
        None,
        Some(json!({
            "plan_sheets": total,
            "pages": total,
            "imported": imported,
            "same_pages": same,
            "total_sheets": sheet_arr.len(),
            "sheets": placed,
        })),
    );
    Ok(())
}

/// Each sheet's import result: its objects, span and scale registered on the job, failures kept (a step of [`ensure_sheets_loaded`]).
fn sheets_imported_registered<'v>(
    results: &[crate::cmd::exchange::PageImport],
    names: &[String],
    all: &[&Value],
    imported: &mut usize,
    scales: &mut Vec<SheetScale>,
    kind: &dyn Fn(&Value) -> String,
    level_of: &dyn Fn(&Value) -> String,
    typical: &mut Vec<bool>,
    regions: &mut Vec<SheetRegion>,
    placed: &mut Vec<Value>,
    same: &mut usize,
    s: &mut Session,
    failed: &mut Vec<String>,
    index_entry: &dyn Fn(&str) -> Option<&'v Value>,
    rcp_title: &dyn Fn(&Value) -> bool,
    legend_title: &dyn Fn(&Value) -> bool,
) -> Result<()> {
    for ((r, name), sh) in results.iter().zip(names).zip(all) {
        match r {
            super::exchange::PageImport::Done(rep) => {
                *imported += 1;
                scales.push(SheetScale {
                    sheet: name.clone(),
                    kind: kind(sh),
                    scale: rep.get("scale").and_then(Value::as_f64).unwrap_or(1.0),
                    source: rep.get("scaleSource").and_then(Value::as_str).unwrap_or("").chars().take(240).collect(),
                    plan_scale: rep.get("planPrintScale").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0),
                    paper: rep.get("sheet").and_then(Value::as_array).and_then(|a| match a.as_slice() {
                        [w, h] => Some([w.as_f64()?, h.as_f64()?]),
                        _ => None,
                    }),
                });
                let rect = rep.get("rect").and_then(Value::as_array).and_then(|r| {
                    let v: Vec<f64> = r.iter().filter_map(Value::as_f64).collect();
                    <[f64; 4]>::try_from(v).ok()
                });
                if let Some(rect) = rect {
                    let number = sh.get("number").and_then(Value::as_str).unwrap_or("");
                    let discipline = sh
                        .get("discipline")
                        .and_then(Value::as_str)
                        .filter(|d| !d.is_empty())
                        .map_or_else(|| number.chars().take_while(char::is_ascii_alphabetic).take(2).collect(), str::to_string);
                    let base = number.split('/').next().unwrap_or(number);
                    let level = level_of(sh);
                    let field =
                        |k: &str| index_entry(base).and_then(|x| x.get(k)).or_else(|| sh.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
                    let levels: Vec<String> = sh
                        .get("levels")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                        .unwrap_or_default();
                    let (level, levels, not_built) = region_levels(base, &discipline, &field("title"), level, levels, &field("level_source"));
                    typical.push(cadaddy_mepfix::sheet_reader::says_typical(&field("title")));
                    regions.push(SheetRegion {
                        number: base.to_string(),
                        level,
                        discipline: discipline.to_ascii_uppercase(),
                        // A ceiling plan (by its kind or its title) is read for its ceiling heights only.
                        kind: if rcp_title(sh) {
                            "rcp".to_string()
                        } else if legend_title(sh) {
                            "legend".to_string()
                        } else {
                            kind(sh)
                        },
                        rect,
                        area: None,
                        title_block: None,
                        levels,
                        not_built: not_built.to_string(),
                        view: None,
                    });
                }
                if placed.len() < MAX_QUESTIONS_PER_STAGE {
                    placed.push(json!({"sheet": name, "rect": rep.get("rect")}));
                }
            }
            super::exchange::PageImport::Same(_) => *same += 1,
            super::exchange::PageImport::Failed(e) => {
                s.echo(format!("guided: could not import sheet {name}: {e}"));
                failed.push(format!("{name}: {}", e.chars().take(200).collect::<String>()));
            }
        }
    }
    Ok(())
}

/// The plans rescaled by their peers or their fits said and asked, with the fits thinned (a step of [`ensure_sheets_loaded`]).
fn sheets_rescaled_said(
    fits: &crate::cmd::grids::FitStats,
    job: &mut GuidedJob,
    stage: StageName,
    rescaled: &[crate::cmd::planscale::Rescaled],
    s: &mut Session,
    regions: &mut Vec<SheetRegion>,
    clock: &mut crate::cmd::guided::StepClock,
) -> Result<f64> {
    if fits.thinned > 0 {
        let what = format!(
            "{} of the plan-scale checks' trial scales weighed an even sample of their linework: every pair was more than {} (a sheet tried at a site scale)",
            fits.thinned,
            super::grids::MAX_FIT_VOTES
        );
        progress_line(&format!("  sheets: {what}"));
        job.add_finding(
            stage,
            &format!("Plan-scale check capped: {what}"),
            "The check stays within its time and memory; a sampled trial scale reads its fit a little less surely, so a plan it gave no scale to is asked for one as usual",
            1,
            vec!["Nothing to do: the plans' scales are read and asked as usual".into()],
            None,
            false,
        );
    }
    for r in rescaled {
        progress_line(&format!(
            "  sheet {}: scale {} ({:.2}x, was {}) from {}, the plan of its floor that prints its scale: their outlines agree at one ratio, {:.0}% of their lines on each other{}",
            r.sheet,
            r.note.as_deref().unwrap_or("measured"),
            r.scale,
            if r.was == "none" { "paper size".to_string() } else { format!("{:.2}x from its {}", r.from_scale, r.was) },
            r.onto,
            r.score * 100.0,
            r.view.as_deref().filter(|v| !v.is_empty()).map_or_else(String::new, |v| format!(" (weighed view by view: its view \"{v}\")"))
        ));
    }
    if !rescaled.is_empty() {
        let list: Vec<String> = rescaled
            .iter()
            .take(MAX_QUESTIONS_PER_STAGE)
            .map(|r| format!("{} at {} from {}", r.sheet, r.note.clone().unwrap_or_else(|| format!("{:.2}x", r.scale)), r.onto))
            .collect();
        job.add_finding(
            stage,
            &format!(
                "{} plan sheet(s) scaled from a plan of the same floor that prints its scale (derived, not printed): {}",
                rescaled.len(),
                list.join("; ")
            ),
            "No scale note read on them (or only their dimension strings): their outline matched the other plan's at one ratio, so they take its printed scale; check the scale if the two plans are drawn at different scales on purpose",
            2,
            vec!["Keep the derived scale".into(), "Give the sheet's scale (its scale note as printed)".into()],
            None,
            false,
        );
        let said: Vec<Value> = rescaled
            .iter()
            .map(|r| json!({"sheet": r.sheet, "from": r.onto, "scale": r.scale, "note": r.note, "was": r.was, "was_scale": r.from_scale, "score": r.score, "view": r.view}))
            .collect();
        job.audit("plan_scale_same_floor", "pipeline", None, Some(stage), Some(json!(said)));
    }
    let k_in = super::perceive::units_per_inch(s.doc()?);
    // A note, or dimension strings, its floor's plan overruled: asked, the candidates listed
    // (Q6518); the default keeps the scale the fit gave.
    for r in rescaled.iter().filter(|r| r.was != "none").take(MAX_QUESTIONS_PER_STAGE) {
        let (took, read) = (super::planscale::scale_name(r.scale, k_in), super::planscale::scale_name(r.from_scale, k_in));
        super::planscale::ask(
            job,
            stage,
            super::planscale::doubted_scale_question(
                &r.sheet,
                &format!("its {} read {read}, its linework fits {}'s plan of its floor at {took} (taken)", r.was, r.onto),
            ),
            "A plan at the wrong scale is built the wrong size; the scale its linework fits on its floor's plan is taken over the one read".into(),
            &r.sheet,
            super::planscale::scale_candidates(&[took.clone(), read.clone()], &job.sheet_scales),
            json!({"scale": r.scale, "was": r.from_scale, "was_how": r.was, "from": r.onto, "candidates": {"fit": took, "read": read}}),
            Some(super::planscale::KEEP_SCALE.into()),
        );
    }
    // A plan none of those scaled takes the scale the plans of its trade on paper of its size
    // print (Q6518): derived, said, and asked about with the alternatives.
    let by_peers = super::planscale::scale_from_peers(s.doc_mut()?, regions, &mut job.sheet_scales, &job.sheet_spans);
    clock.done(&format!("plan scales from their peers ({} sheet(s))", by_peers.len()));
    for p in by_peers.iter().take(MAX_QUESTIONS_PER_STAGE) {
        let took = super::planscale::scale_name(p.scale, k_in);
        progress_line(&format!(
            "  sheet {}: scale {took} ({:.2}x, was paper size) from its peers, the plans of its trade and paper size that print it: {}",
            p.sheet,
            p.scale,
            p.peers.join(", ")
        ));
        let mut first = vec![took.clone()];
        first.extend(p.others.iter().map(|(k, _)| super::planscale::scale_name(*k, k_in)));
        super::planscale::ask(
            job,
            stage,
            super::planscale::doubted_scale_question(
                &p.sheet,
                &format!(
                    "no note, dimension strings or plan of its floor gave it a scale; {} plan(s) of its trade and paper size print {took} (taken)",
                    p.peers.len()
                ),
            ),
            "A set draws a trade's plans at one scale, so the plan takes theirs; give its scale as printed if it is drawn at another".into(),
            &p.sheet,
            super::planscale::scale_candidates(&first, &job.sheet_scales),
            json!({"scale": p.scale, "was": "paper size", "peers": p.peers, "others": p.others}),
            Some(super::planscale::KEEP_SCALE.into()),
        );
    }
    if !by_peers.is_empty() {
        let list: Vec<String> = by_peers
            .iter()
            .take(MAX_QUESTIONS_PER_STAGE)
            .map(|p| format!("{} at {} from {}", p.sheet, super::planscale::scale_name(p.scale, k_in), p.peers.join(", ")))
            .collect();
        job.add_finding(
            stage,
            &format!("{} plan sheet(s) scaled from the plans of their trade and paper size (derived, not printed): {}", by_peers.len(), list.join("; ")),
            "No scale note, dimension strings or plan of their floor gave them a scale; the plans of their trade on paper of their size agree on one, so they take it",
            2,
            vec![super::planscale::KEEP_SCALE.into(), "Give the sheet's scale (its scale note as printed)".into()],
            None,
            false,
        );
        let said: Vec<Value> =
            by_peers.iter().map(|p| json!({"sheet": p.sheet, "scale": p.scale, "note": p.note, "peers": p.peers, "others": p.others})).collect();
        job.audit("plan_scale_peers", "pipeline", None, Some(stage), Some(json!(said)));
    }
    Ok(k_in)
}

/// The sheets whose plans read at another scale than the set's other plans, and those left at paper size, said and asked (a step of [`ensure_sheets_loaded`]).
fn sheets_scale_findings(job: &mut GuidedJob, s: &mut Session, stage: StageName, k_in: f64) -> Result<Vec<String>> {
    // A plan left at paper size (no scale note, none in its lettering, no dimension strings that
    // agree, no plan of its floor to take it from) can't be measured: a finding, never silent.
    let paper: Vec<String> = job.sheet_scales.iter().filter(|sc| sc.plan_at_paper_size()).map(|sc| sc.sheet.clone()).collect();
    // A plan read at another scale than the set's other plans of its paper size comes in a
    // different size from them (Q6395): a finding, never silent.
    let off = plans_off_set_scale(&job.sheet_scales);
    if !off.is_empty() {
        let list = off_set_scale_list(&off);
        s.echo(format!("guided: {} plan sheet(s) read at another scale than the set's other plans: {list}", off.len()));
        job.add_finding(
            stage,
            &format!("{} plan sheet(s) read at another scale than the set's other plans of their paper size ({list})", off.len()),
            "A plan at the wrong scale is built the wrong size: its rooms, walls, openings and devices come out that much too small or too large, and its level loses what falls outside",
            4,
            vec![
                "Check the sheet's scale note as printed and give the sheet's scale".into(),
                "Keep the scale read when the sheet really is drawn at another scale".into(),
            ],
            None,
            false,
        );
        // Each one asked, its candidates listed (Q6518): never only a line in the log.
        for o in off.iter().take(MAX_QUESTIONS_PER_STAGE) {
            let (read, set) = (super::planscale::scale_name(o.scale, k_in), super::planscale::scale_name(o.set_scale, k_in));
            super::planscale::ask(
                job,
                stage,
                super::planscale::doubted_scale_question(
                    &o.sheet,
                    &format!("read at {read} ({}), {} other plan(s) of its paper size print {set}", o.how, o.set_sheets),
                ),
                "A plan at the wrong scale is built the wrong size; no plan of its floor confirmed either scale. Give its scale as printed, or keep the one read if the sheet really is drawn at another".into(),
                &o.sheet,
                super::planscale::scale_candidates(&[set.clone(), read.clone()], &job.sheet_scales),
                json!({"scale": o.scale, "how": o.how, "set_scale": o.set_scale, "set_sheets": o.set_sheets, "candidates": {"set": set, "read": read}}),
                Some(super::planscale::KEEP_SCALE.into()),
            );
        }
    }
    if !paper.is_empty() {
        let list = paper.iter().take(MAX_QUESTIONS_PER_STAGE).cloned().collect::<Vec<_>>().join(", ");
        s.echo(format!("guided: {} plan sheet(s) left at paper size (no scale read): {list}", paper.len()));
        job.add_finding(
            stage,
            &format!(
                "{} plan sheet(s) imported at paper size: no scale note, no dimension strings that agree and no plan of the same floor to take it from ({list})",
                paper.len()
            ),
            "A plan at paper size can't be measured: its rooms, openings and runs come out a fraction of their size",
            4,
            vec!["Give the sheet's scale (its scale note as printed)".into(), "Check that the sheet is a plan".into()],
            None,
            false,
        );
    }
    Ok(paper)
}

/// Plan views one sheet's answer makes regions of, at most.
pub(super) const MAX_ANSWERED_VIEWS: usize = 40;

/// The job's sheet map, read off the sheets it loaded: each sheet's own objects (its handles)
/// as a page, a few pages at a time.
pub(super) fn job_links(s: &Session, job: &GuidedJob) -> Option<cadaddy_mepfix::printlinks::SheetLinks> {
    let (sheets, pages, _) = job_link_pages(s, job)?;
    Some(cadaddy_mepfix::printlinks::link_set(&sheets, &pages))
}

/// The set's sheets and each loaded sheet's page as the sheet map reads it, with the sheet's name
/// in the job (its span's).
pub(super) fn job_link_pages(
    s: &Session,
    job: &GuidedJob,
) -> Option<(Vec<cadaddy_mepfix::printlinks::SetSheet>, Vec<cadaddy_mepfix::printlinks::LinkPage>, Vec<String>)> {
    use cadaddy_mepfix::printlinks::{self, LinkPage, SetSheet};
    let d = s.doc().ok()?;
    let store = d.space(&s.space())?;
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let sheets: Vec<SetSheet> = job
        .index
        .as_ref()
        .and_then(|i| i.get("sheets"))
        .and_then(Value::as_array)?
        .iter()
        .map(|v| SetSheet {
            number: text(v, "number"),
            title: text(v, "title"),
            discipline: text(v, "discipline"),
            sheet_type: text(v, "type"),
            level: text(v, "level"),
        })
        .collect();
    let mut spans = job.sheet_spans.clone();
    spans.sort_by_key(|sp| sp.lo);
    if spans.is_empty() {
        return None;
    }
    #[cfg(not(target_arch = "wasm32"))]
    let batch = rayon::current_num_threads().clamp(1, super::exchange::MAX_PAGES_AT_ONCE);
    #[cfg(target_arch = "wasm32")]
    let batch = 1usize;
    let mut pages: Vec<LinkPage> = Vec::with_capacity(spans.len());
    for chunk in spans.chunks(batch) {
        let mut parts: Vec<Vec<cadaddy_doc::Entity>> = vec![Vec::new(); chunk.len()];
        for e in store.iter() {
            if let Some(i) = chunk.iter().position(|sp| (sp.lo..sp.hi).contains(&e.handle.0))
                && let Some(v) = parts.get_mut(i)
            {
                v.push((**e).clone());
            }
        }
        let read = |(sp, ents): (&SheetSpan, Vec<cadaddy_doc::Entity>)| -> LinkPage {
            let base = sp.sheet.split('/').next().unwrap_or(&sp.sheet).to_string();
            let mut sub = cadaddy_doc::Drawing { blocks: d.blocks.clone(), ..cadaddy_doc::Drawing::default() };
            sub.model.push_many(ents);
            let k = printlinks::norm_sheet(&base);
            let sheet = sheets
                .iter()
                .find(|x| printlinks::norm_sheet(&x.number) == k)
                .cloned()
                .unwrap_or(SetSheet { number: base.clone(), ..SetSheet::default() });
            LinkPage { read: printlinks::read_page(&sub, &base), sheet }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            use rayon::prelude::*;
            pages.extend(chunk.par_iter().zip(parts.into_par_iter()).map(read).collect::<Vec<_>>());
        }
        #[cfg(target_arch = "wasm32")]
        pages.extend(chunk.iter().zip(parts).map(read));
    }
    let names = spans.iter().map(|sp| sp.sheet.clone()).collect();
    Some((sheets, pages, names))
}

/// The job's imported sheets for the print-set readers: where each sits, the handles its
/// import made, and its discipline, type and printed scale from classify.
pub(crate) fn job_sheet_refs(job: &GuidedJob) -> Vec<super::printmep::SheetRef> {
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let mut used = vec![false; job.sheet_spans.len()];
    let mut prev: Option<(String, [f64; 4], Option<(u64, u64)>)> = None;
    job.sheet_regions
        .iter()
        .map(|r| {
            let base = |n: &str| n.split('/').next().unwrap_or(n).trim().to_string();
            let entry = classified.iter().find(|c| base(&text(c, "number")).eq_ignore_ascii_case(&r.number));
            let discipline = entry
                .map(|c| text(c, "discipline"))
                .filter(|d| !d.is_empty())
                .unwrap_or_else(|| cadaddy_mepfix::sheet_facts::discipline_of(&r.number));
            let kind = entry.map(|c| {
                let t = text(c, "type");
                if t.is_empty() { text(c, "sheet_type") } else { t }
            });
            // The views of a several-view sheet share its import's objects.
            let same_page = r.view.is_some() && prev.as_ref().is_some_and(|p| p.0 == r.number && p.1 == r.rect);
            let span = if same_page {
                prev.as_ref().and_then(|(_, _, sp)| *sp)
            } else {
                let span = job
                    .sheet_spans
                    .iter()
                    .enumerate()
                    .find(|(i, sp)| !used.get(*i).copied().unwrap_or(true) && base(&sp.sheet).eq_ignore_ascii_case(&r.number));
                span.map(|(i, sp)| {
                    if let Some(u) = used.get_mut(i) {
                        *u = true;
                    }
                    (sp.lo, sp.hi)
                })
            };
            prev = Some((r.number.clone(), r.rect, span));
            super::printmep::SheetRef {
                number: r.number.clone(),
                level: r.level.clone(),
                discipline,
                kind: kind.filter(|k| !k.is_empty()).unwrap_or_else(|| "plan".into()),
                rect: r.rect,
                span,
                scale_text: entry.and_then(|c| c.get("scale")).and_then(Value::as_str).map(str::to_string),
                levels: r.levels.clone(),
                view: r.view.as_ref().map(|v| v.rect),
                title: entry.map(|c| text(c, "title")).unwrap_or_default(),
            }
        })
        .collect()
}

/// Drawing units per foot of the job's drawing: the stored spec's, else inches.
pub(super) fn job_units_per_foot(s: &Session) -> f64 {
    match super::bspec::current(s, "mep_read") {
        Ok((sp, true)) if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 => sp.units_per_foot,
        _ => 12.0,
    }
}

/// The PDF reader the build's I/O offers (`cadaddy_io::pdf_read`).
pub(super) type ReadPdf = super::file::PdfHook;

/// One sheet of the set's index (`printset.sheets`' entry: its file and page), read off its file
/// (`files` keeps the files read so far), or why it can't be.
pub(super) fn sheet_page(
    job: &GuidedJob,
    c: &Value,
    files: &mut BTreeMap<String, Vec<u8>>,
    read_pdf: ReadPdf,
) -> std::result::Result<cadaddy_doc::Drawing, String> {
    sheet_page_read(job, c, files, read_pdf, false)
}

/// The path of one of the set's files (`file` as the sheet index names it): in the prints
/// folder, or beside the PDF when the set is one PDF (a combined bid set given as its file).
pub(super) fn set_file_path(pdfs: &str, file: &str) -> std::path::PathBuf {
    let named = std::path::Path::new(file);
    if named.is_absolute() {
        return named.to_path_buf();
    }
    let set = std::path::Path::new(pdfs);
    let dir = if set.is_file() { set.parent().unwrap_or_else(|| std::path::Path::new(".")) } else { set };
    dir.join(named)
}

/// A sheet's page read again with its raster images (a table pasted as a picture shows in it),
/// and where it is in the set (`file p.<n>`): for the picture a question about its tables
/// carries (Q6703). `None` when the sheet index gives no file and page or the page can't be read.
pub(crate) fn sheet_page_with_images(job: &GuidedJob, number: &str) -> Option<(cadaddy_doc::Drawing, String)> {
    let read_pdf = super::file::io().and_then(|h| h.read_pdf)?;
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let c = classified.iter().find(|c| c.get("number").and_then(Value::as_str).is_some_and(|n| n.trim().eq_ignore_ascii_case(number)))?;
    let (file, page) = (c.get("file").and_then(Value::as_str)?, c.get("page").and_then(Value::as_u64)?);
    let bytes = crate::readfile::read(set_file_path(&job.pdfs_path, file)).ok()?;
    let (d, _) = read_pdf(&bytes, &json!({"page": page, "text": true, "images": true})).ok()?;
    Some((d, format!("{file} p.{page}")))
}

/// [`sheet_page`], `as_drawn`: every stroke kept as the PDF draws it (no lettering read off
/// strokes, no repeated clusters made blocks).
pub(super) fn sheet_page_read(
    job: &GuidedJob,
    c: &Value,
    files: &mut BTreeMap<String, Vec<u8>>,
    read_pdf: ReadPdf,
    as_drawn: bool,
) -> std::result::Result<cadaddy_doc::Drawing, String> {
    let (Some(file), Some(page)) = (c.get("file").and_then(Value::as_str), c.get("page").and_then(Value::as_u64)) else {
        return Err("the sheet index gives it no file and page".into());
    };
    if !files.contains_key(file) {
        let bytes = crate::readfile::read(set_file_path(&job.pdfs_path, file)).map_err(|e| format!("{file}: {e}"))?;
        files.insert(file.to_string(), bytes);
    }
    let bytes = files.get(file).ok_or_else(|| format!("{file}: not read"))?;
    let mut opts = json!({"page": page, "text": true, "images": false});
    if as_drawn {
        opts["recoverText"] = json!(false);
    }
    read_pdf(bytes, &opts).map(|(d, _)| d).map_err(|e| format!("{file} page {page}: {e}"))
}

/// The plan sheets never built into a building level, as `A010: not built: site/civil` (a
/// trade's plan of the site is built as site work: it is listed by [`site_work_sheets`]).
pub(super) fn not_built_sheets(job: &GuidedJob) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in job.sheet_regions.iter().filter(|r| !r.not_built.is_empty() && r.not_built != super::sitework::SITE_WORK).take(MAX_QUESTIONS_PER_STAGE) {
        let line = format!("{}: not built: {}", if r.number.is_empty() { "?" } else { &r.number }, r.not_built);
        if !out.contains(&line) {
            out.push(line);
        }
    }
    out
}

/// Floor to floor when the sections give none, feet.
pub(super) const DEFAULT_STOREY_FT: f64 = 10.0;

/// The building's levels for `bspec.draft`: one per level that has an architectural floor plan
/// (discipline A, type plan; the first such sheet of each level), lowest first, its region the
/// plan's drawing area on the job's drawing (inside the border, off the title block, so sheet
/// furniture builds nothing). Elevations and floor-to-floor heights from the sheet
/// index (read off the sections); else stacked at [`DEFAULT_STOREY_FT`] and marked as guessed,
/// so the build stage asks. Empty when the set has no architectural floor plans (the build reads
/// whatever was imported, as for one sheet).
/// A plan's level as the building's levels name it: `Level 3`, `Roof`, `B1`.
/// Uses the canonical level mapping so every alias resolves to one name:
/// R/RF/ROOF/T.O. → Roof, B/B1 → Basement, PH → Penthouse, M/MEZZ → Mezzanine, etc.
pub(crate) fn level_name(code: &str) -> String {
    // Try canonical_level first; fall back to common short codes that the canonical
    // function doesn't handle as bare single-word inputs.
    let canonical = cadaddy_walk3d::levels::canonical_level(code).map(|(c, _)| c).or_else(|| {
        let u = code.trim().to_ascii_uppercase();
        match u.as_str() {
            "PH" => Some("PENTHOUSE".into()),
            "RF" | "T.O." => Some("ROOF".into()),
            "G" => Some("LEVEL 1".into()),
            "M" | "MEZZ" => Some("MEZZANINE".into()),
            "MPH" => Some("PENTHOUSE".into()),
            _ => None,
        }
    });
    if let Some(canonical) = canonical {
        // Title-case the canonical name: "ROOF" → "Roof", "LEVEL 3" → "Level 3", etc.
        let mut out = String::with_capacity(canonical.len());
        for (i, word) in canonical.split_whitespace().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                out.push(first);
                for c in chars {
                    out.push(c.to_ascii_lowercase());
                }
            }
        }
        out
    } else if !code.is_empty() && code.chars().all(|c| c.is_ascii_digit()) {
        format!("Level {code}")
    } else {
        code.to_string()
    }
}

/// Most sheets the job lists in the spec.
pub(super) const MAX_SHEET_LINKS: usize = 2_000;

/// The specifications the job reads: those given, else those it found ([`look_for_specs`]; a
/// job from before the search looks now, by name only).
/// Whether a sheet of the index is a specification printed on the drawings (by its title, or
/// made one by the project manual: [`mark_spec_sheets`]).
pub(super) fn is_spec_sheet(sh: &Value) -> bool {
    sh.get("type").or_else(|| sh.get("sheet_type")).and_then(Value::as_str) == Some(SPEC_SHEET)
}

/// [`is_spec_sheet`], for the sheet-index checkpoint.
pub(crate) fn spec_sheet(sh: &Value) -> bool {
    is_spec_sheet(sh)
}

/// The sheet type of a specification printed on the drawings.
pub(super) const SPEC_SHEET: &str = "specification";

/// A sheet number's key for matching (`EL-4.1` is `EL41`).
pub(super) fn sheet_match_key(n: &str) -> String {
    let base = n.split('/').next().unwrap_or(n);
    base.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase()
}

/// The sheets of `index` (`{sheets: [...]}`) the manual makes a division's specification:
/// typed [`SPEC_SHEET`] with the division they speak for. The numbers marked.
pub(crate) fn apply_spec_sheets(pointers: &[super::products::DivisionSheet], index: &mut Value) -> Vec<String> {
    let mut marked = Vec::new();
    let Some(sheets) = index.get_mut("sheets").and_then(Value::as_array_mut) else { return marked };
    for sh in sheets.iter_mut() {
        let number = sh.get("number").and_then(Value::as_str).unwrap_or("").to_string();
        let Some(d) = pointers.iter().find(|d| sheet_match_key(&d.sheet) == sheet_match_key(&number)) else { continue };
        if let Some(o) = sh.as_object_mut() {
            o.insert("type".into(), json!(SPEC_SHEET));
            o.insert("spec_division".into(), json!(format!("{} {}", d.division, d.title).trim()));
            o.insert("level".into(), json!(""));
            o.remove("levels");
            o.remove("level_source");
        }
        if !marked.contains(&number) {
            marked.push(number);
        }
    }
    marked
}

/// The project manual's divisions that point to drawing sheets for their specification (`Refer
/// Sheet E4.1`): those sheets are typed specification in the job's sheet lists, so they are read
/// as their division's specification after the build and never as plans (Q6295).
pub(super) fn mark_spec_sheets(s: &mut Session, job: &mut GuidedJob, classified: &mut Value) {
    let specs = job_specs(job);
    job.spec_sheets = if specs.is_empty() { Vec::new() } else { super::products::manual_division_sheets(&specs) };
    if job.spec_sheets.is_empty() {
        return;
    }
    let mut marked = apply_spec_sheets(&job.spec_sheets, classified);
    for v in [job.sheets.as_mut(), job.index.as_mut()].into_iter().flatten() {
        for n in apply_spec_sheets(&job.spec_sheets, v) {
            if !marked.contains(&n) {
                marked.push(n);
            }
        }
    }
    let said: Vec<String> = job.spec_sheets.iter().map(|d| format!("Division {} {} → sheet {}", d.division, d.title, d.sheet)).collect();
    let missing: Vec<&str> = job
        .spec_sheets
        .iter()
        .filter(|d| !marked.iter().any(|m| sheet_match_key(m) == sheet_match_key(&d.sheet)))
        .map(|d| d.sheet.as_str())
        .collect();
    let line = format!(
        "job: the specification points {} to the drawings: {} read as specifications, not plans{}",
        said.join("; "),
        if marked.is_empty() { "none of those sheets is in the set, so none is".to_string() } else { marked.join(", ") },
        if missing.is_empty() { String::new() } else { format!(" (not in the set: {})", missing.join(", ")) }
    );
    report_progress(s, json!({"step": "spec_sheets", "sheets": marked}), &line);
    s.echo(line);
    job.audit("spec_sheets", "pipeline", None, Some(StageName::Classify), Some(json!({"pointers": job.spec_sheets, "marked": marked})));
}

/// The specification sheets' pages for `bim.products` (`[{number, file, page}]`): each sheet the
/// manual points a division to, where the set has it.
pub(super) fn spec_sheet_pages(job: &GuidedJob) -> Vec<Value> {
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    job.spec_sheets
        .iter()
        .filter_map(|d| {
            let c =
                classified.iter().find(|c| sheet_match_key(c.get("number").and_then(Value::as_str).unwrap_or("")) == sheet_match_key(&d.sheet))?;
            let file = c.get("file").and_then(Value::as_str)?;
            let page = c.get("page").and_then(Value::as_u64).unwrap_or(1);
            Some(json!({"number": d.sheet, "file": set_file_path(&job.pdfs_path, file).to_string_lossy(), "page": page}))
        })
        .collect()
}

pub(super) fn job_specs(job: &GuidedJob) -> Vec<String> {
    if !job.specs.is_empty() {
        return job.specs.clone();
    }
    match &job.specs_found {
        Some(found) => found.clone(),
        None => super::products::find_project_specs(&job.pdfs_path, &job.submittals, false).paths,
    }
}

/// The question a job found no specification for asks at classify.
pub(super) const NO_SPEC_QUESTION: &str = "No specification found";

/// Whether the job's goal builds the model (the specifications' requirements go onto it).
pub(super) fn builds_model(job: &GuidedJob) -> bool {
    job.stage(StageName::BimBuild).is_some_and(|st| st.status != StageStatus::Skipped)
}

/// The job's specifications (Q6168), looked for once: those given; else the project manual in
/// the prints folder, a folder beside it or beside the submittals' (named like a specification,
/// or a PDF whose pages carry CSI section headers). The job says where, and reads Divisions 22,
/// 23, 26, 27 and 28 from it after the build. None found: with `ask`, a question at classify
/// (the project manual's path, or "none" to go on without one); auto mode (or no `ask`: a
/// resumed job past classify) goes on with a high finding.
pub(super) fn look_for_specs(s: &mut Session, job: &mut GuidedJob, ask: bool) {
    if !builds_model(job) {
        return;
    }
    if !job.specs.is_empty() {
        job.specs_how = vec![format!("given: {}", job.specs.join("; "))];
        job.specs_found = Some(Vec::new());
        return;
    }
    if job.specs_declined {
        job.specs_found = Some(Vec::new());
        no_spec_finding(job, "started with specs: none");
        return;
    }
    let found = super::products::find_project_specs(&job.pdfs_path, &job.submittals, true);
    job.specs_found = Some(found.paths.clone());
    if !found.paths.is_empty() {
        // An earlier look that found none (a resumed job): its finding is gone with it.
        let stale: BTreeSet<String> = job.findings.iter().filter(|f| f.description == NO_SPEC_FINDING).map(|f| f.id.clone()).collect();
        job.findings.retain(|f| !stale.contains(&f.id));
        job.worklist.retain(|w| !stale.contains(&w.id));
        job.specs_how = found.how.iter().map(|h| format!("found {h}")).collect();
        let line = format!("job: specification found: {}", found.how.join("; "));
        report_progress(s, json!({"step": "specs", "found": found.paths}), &line);
        s.echo(line);
        job.audit("specs_found", "pipeline", None, Some(StageName::Classify), Some(json!({"paths": found.paths, "how": found.how})));
        return;
    }
    let line = "job: no specification found in the prints folder, beside it or beside the submittals".to_string();
    report_progress(s, json!({"step": "specs", "found": []}), &line);
    s.echo(line);
    if ask && !job.auto {
        let q = Question {
            id: job.next_qid(StageName::Classify),
            stage: StageName::Classify,
            question: format!("{NO_SPEC_QUESTION} — give the project manual path, or answer 'none' to continue without it"),
            why: "Neither the prints folder, the folders beside it nor the submittals' hold a file or folder named like a specification or project manual, or a PDF whose pages carry CSI section headers (SECTION 26 05 19 …): without it no maker, grade or rating requirement reaches the model, Validate or the estimate".into(),
            choices: vec!["none".into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: None,
                at: None,
                values: Some(json!({"prints": job.pdfs_path, "submittals": job.submittals})),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("none".into()),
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
        return;
    }
    no_spec_finding(job, if job.auto { "auto mode goes on without one" } else { "the job was past classify when it looked" });
}

/// The finding a job without a specification carries.
pub(super) const NO_SPEC_FINDING: &str = "No specification: the job runs without the project manual";

/// The job goes on without a specification: a high finding (once), said in the report.
pub(super) fn no_spec_finding(job: &mut GuidedJob, why: &str) {
    job.specs_how = vec![format!("none: {why}")];
    if job.findings.iter().any(|f| f.description == NO_SPEC_FINDING) {
        return;
    }
    job.add_finding(
        StageName::Classify,
        NO_SPEC_FINDING,
        &format!("No specification was given or found ({why}): no section's makers, grades or ratings reach the model, Validate or the estimate"),
        4,
        vec!["Start the job again with specs: the project manual (a PDF, or the folder of section PDFs)".into()],
        None,
        false,
    );
}

/// A view's part of its sheet when its linework can't be told from its neighbours' (views in a
/// row sharing grid lines): from its title right to the next title of its row and up to the next
/// title over it (else to the sheet's edge, less the title block's strip).
pub(super) fn title_cell(at: [f64; 2], titles: &[[f64; 2]], sheet: [f64; 4]) -> Option<[f64; 4]> {
    let (w, h) = (sheet[2] - sheet[0], sheet[3] - sheet[1]);
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return None;
    }
    let row = 0.05 * h;
    let left = (at[0] - 0.02 * w).max(sheet[0]);
    let right = titles
        .iter()
        .filter(|t| (t[1] - at[1]).abs() <= row && t[0] > at[0] + 0.02 * w)
        .map(|t| t[0] - 0.02 * w)
        .fold(sheet[2] - TITLE_BLOCK_SHARE * w, f64::min);
    let bottom = (at[1] - 0.02 * h).max(sheet[1]);
    let top = titles.iter().filter(|t| t[1] > at[1] + row && t[0] >= left && t[0] <= right).map(|t| t[1] - 0.02 * h).fold(sheet[3], f64::min);
    (right > left && top > bottom).then_some([left, bottom, right, top])
}

/// The strip of a sheet its title block takes (a share of its width, at the right).
pub(super) const TITLE_BLOCK_SHARE: f64 = 0.12;

/// The views of one unit type kept at most.
pub(super) const MAX_UNIT_VIEWS: usize = 40;

/// The words a table's heading names a trade by (`PLUMBING` for the plumbing sheets).
pub(super) fn trade_names(trade: &str) -> &'static [&'static str] {
    cadaddy_mepfix::wordrules::group("sheets.trade_heading_words", trade)
}

/// How far round a mark its sheet's text is quoted for a question about it, in text heights.
pub(super) const NEAR_TEXT_H: f64 = 8.0;
/// Texts quoted round a mark, at most, and the quote's length.
pub(super) const NEAR_TEXTS: usize = 6;
pub(super) const NEAR_TEXT_LEN: usize = 160;

/// What a legend or schedule row makes a device marked with its type: a plumbing fixture when
/// its table is a plumbing fixture schedule; a luminaire when its table is a light fixture
/// schedule, whatever else its description names (only a lighting kind, an exit sign, is
/// closer); else its description's kind ([`legend_kind`]); else a luminaire when the row is a
/// light fixture's (`6" LED DOWNLIGHT`); else an equipment connection when its table schedules
/// equipment. None: the row names no device.
/// The kind a legend's or schedule's row names: a known kind ([`row_kind`]), else one minted from
/// the row's text ([`super::inventory::legend_kind`]).
pub(crate) fn kind_of_row(row: &cadaddy_mepfix::device_types::LegendRow, plumbing: bool) -> Option<String> {
    row_kind(row, plumbing).map(|(k, _)| k.to_string()).or_else(|| super::inventory::legend_kind(&row.description))
}

/// Why a mark on a civil or landscape sheet with no device legend of its own is no device
/// (Q6596): the sheet letters its lines and keys its plants with marks a device shares.
pub(crate) const SITE_MARK_WHY: &str = "a line label or plant key on a civil or landscape sheet (no device legend of its own)";

/// Whether a sheet of `discipline` is a trade's that draws devices (`sheets.device_disciplines`;
/// no discipline known: it may).
pub(super) fn draws_devices(discipline: &str) -> bool {
    let d = discipline.trim().to_ascii_uppercase();
    d.is_empty() || cadaddy_mepfix::wordrules::words("sheets.device_disciplines").contains(&d.as_str())
}

/// A sheet's discipline (`A-101`, or a view of it `A-101/2`): its region's, else the set
/// index's, else its number's letters.
pub(super) fn sheet_discipline(job: &GuidedJob, sheet: &str) -> String {
    let number = sheet.split('/').next().unwrap_or(sheet).trim();
    if let Some(r) = job.sheet_regions.iter().find(|r| r.number.eq_ignore_ascii_case(number) && !r.discipline.trim().is_empty()) {
        return r.discipline.trim().to_string();
    }
    let listed = job
        .index
        .as_ref()
        .into_iter()
        .chain(job.sheets.as_ref())
        .filter_map(|i| i.get("sheets").and_then(Value::as_array))
        .flatten()
        .find(|sh| sh.get("number").and_then(Value::as_str).is_some_and(|n| n.trim().eq_ignore_ascii_case(number)))
        .and_then(|sh| sh.get("discipline").and_then(Value::as_str))
        .map(str::trim)
        .filter(|d| !d.is_empty());
    listed.map_or_else(|| cadaddy_mepfix::sheet_facts::discipline_of(number), str::to_string)
}

/// A legend of a sheet that draws no devices (Q6683), kept to the rows that may type a device
/// mark: a row naming a device kind ([`row_kind`]: a device's words, a fixture or equipment
/// schedule's row) or one of a table that names a device trade (`devices.trade_table_words`,
/// an `ELECTRICAL LEGEND` printed on an architectural sheet). A door, wall type, section or
/// abbreviation row keeps its mark a mark of that sheet's trade.
pub(super) fn device_rows_only(l: &mut cadaddy_mepfix::device_types::Legend) {
    let trade_words = cadaddy_mepfix::wordrules::words("devices.trade_table_words");
    l.rows.retain(|_, r| {
        let table = r.table.to_ascii_uppercase();
        row_kind(r, false).is_some() || trade_words.iter().any(|w| table.contains(w))
    });
    let rows = &l.rows;
    l.types.retain(|t| rows.contains_key(t));
}

/// Whether a legend row keys a line, not a device (Q6596): a utility, grading or boundary line's
/// key (`S` SANITARY SEWER, `UGE` UNDERGROUND ELECTRIC LINE). Its description has a word of
/// `devices.line_key_words`, none of `devices.line_key_device_phrases` (a LINE VOLTAGE dimmer),
/// and names no device, or ends with the line (a TELEPHONE LINE is a line, a LINE VOLTAGE
/// THERMOSTAT a thermostat).
pub(crate) fn line_key_row(row: &cadaddy_mepfix::device_types::LegendRow) -> bool {
    let up = row.description.to_ascii_uppercase();
    if cadaddy_mepfix::wordrules::words("devices.line_key_device_phrases").iter().any(|p| up.contains(p)) {
        return false;
    }
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let line = |w: &&str| cadaddy_mepfix::wordrules::words("devices.line_key_words").contains(w);
    words.iter().any(line) && (words.last().is_some_and(line) || row_kind(row, false).is_none())
}

/// Whether a sheet's own legends list devices (Q6596): a row (not a line's key) that names a
/// device or sits in a device schedule. A civil sheet's LEGEND of its line types or a landscape
/// sheet's of its plants lists none.
pub(crate) fn device_legend(legend: &cadaddy_mepfix::device_types::Legend) -> bool {
    legend.rows.values().any(|r| !line_key_row(r) && row_kind(r, false).is_some())
}

/// Whether a sheet of `discipline` titled `title` is a civil, landscape or site sheet (Q6596):
/// its discipline is a site one, or its title a site sheet's and its discipline draws no devices
/// (an ELECTRICAL SITE PLAN is the electrical trade's).
pub(crate) fn site_trade(discipline: &str, title: &str) -> bool {
    let d = discipline.trim().to_ascii_uppercase();
    !cadaddy_mepfix::wordrules::words("sheets.device_disciplines").contains(&d.as_str()) && cadaddy_mepfix::sheet_facts::is_site_sheet(&d, title)
}

/// [`site_trade`] for a sheet of the job (`Q-9`, or a view of it `Q-9/2`): its discipline its
/// region's, else the index's, else its number's; its title the index's.
pub(crate) fn site_sheet(job: &GuidedJob, sheet: &str) -> bool {
    let number = sheet.split('/').next().unwrap_or(sheet).trim();
    let listed = job
        .index
        .as_ref()
        .into_iter()
        .chain(job.sheets.as_ref())
        .filter_map(|i| i.get("sheets").and_then(Value::as_array))
        .flatten()
        .find(|sh| sh.get("number").and_then(Value::as_str).is_some_and(|n| n.trim().eq_ignore_ascii_case(number)));
    let text = |k: &str| listed.and_then(|sh| sh.get(k)).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let discipline = job
        .sheet_regions
        .iter()
        .find(|r| r.number.eq_ignore_ascii_case(number) && !r.discipline.trim().is_empty())
        .map(|r| r.discipline.clone())
        .or_else(|| Some(text("discipline")).filter(|d| !d.is_empty()))
        .unwrap_or_else(|| cadaddy_mepfix::sheet_facts::discipline_of(number));
    site_trade(&discipline, &text("title"))
}

/// The electrical sheets' pages: the job's drawing's E sheets and those it didn't import.
pub(super) fn electrical_pages(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<(String, cadaddy_doc::Drawing)> {
    discipline_pages(d, job, "E")
}

/// One discipline's sheets of the set (`E`, `P`), plans and the rest, each once.
pub(super) fn discipline_pages(d: &cadaddy_doc::Drawing, job: &GuidedJob, discipline: &str) -> Vec<(String, cadaddy_doc::Drawing)> {
    discipline_pages_upto(d, job, discipline, MAX_LEGEND_SHEETS)
}

/// [`discipline_pages`], at most `cap` of the job's drawing's sheets.
pub(super) fn discipline_pages_upto(d: &cadaddy_doc::Drawing, job: &GuidedJob, discipline: &str, cap: usize) -> Vec<(String, cadaddy_doc::Drawing)> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pages: Vec<(String, cadaddy_doc::Drawing)> = job_sheet_refs(job)
        .iter()
        .filter(|r| r.discipline.eq_ignore_ascii_case(discipline) && seen.insert(r.number.split('/').next().unwrap_or("").to_string()))
        .take(cap)
        .map(|sh| {
            (
                sh.number.split('/').next().unwrap_or("").to_string(),
                super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() }),
            )
        })
        .collect();
    pages.extend(non_plan_pages(job, discipline).into_iter().filter(|(n, _)| !seen.contains(n)));
    pages
}

/// Most sheets looked at for the set's panel schedules: in the job's drawing, and read again.
pub(super) const MAX_PANEL_SHEETS: usize = 24;

/// The designations on the set's electrical sheets that aren't plans (a legend on the one-line
/// diagram's sheet, or the schedules'; the job's drawing keeps the plans).
pub(super) fn unimported_designations(job: &GuidedJob) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (_, d) in non_plan_pages(job, "E") {
        for (k, v) in cadaddy_mepfix::device_types::designations(&cadaddy_mepfix::sheet_facts::texts(&d)) {
            out.entry(k).or_insert(v);
        }
    }
    out
}

/// The pages of a discipline's sheets that aren't plans (legends, schedules, diagrams: the job's
/// drawing keeps the plans), each read again from its file, schedules first then in sheet order,
/// at most [`MAX_PAGES_READ_AGAIN`].
pub(super) fn non_plan_pages(job: &GuidedJob, discipline: &str) -> Vec<(String, cadaddy_doc::Drawing)> {
    let rank = |_: &str, d: &str, _: &str, _: &str| d.eq_ignore_ascii_case(discipline).then_some(0);
    sheet_pages_ranked(job, &rank, false, MAX_PAGES_READ_AGAIN, &BTreeSet::new())
}

/// The pages of the set's numbered sheets that `want` picks by their number, discipline, type
/// (lower case) and title, each read again from its file, schedules first then in sheet order,
/// at most [`MAX_PAGES_READ_AGAIN`].
pub(super) fn pages_where(job: &GuidedJob, want: &dyn Fn(&str, &str, &str, &str) -> bool) -> Vec<(String, cadaddy_doc::Drawing)> {
    let rank = |number: &str, d: &str, kind: &str, title: &str| want(number, d, kind, title).then_some(0);
    sheet_pages_ranked(job, &rank, true, MAX_PAGES_READ_AGAIN, &BTreeSet::new())
}

/// Whether the number the job gave a sheet is a sheet number (not a page known only by its
/// file): `E-6`, `A122`, `FP-1.1`, and a designator dotted to its number as some sets print
/// them (`S.0`, `S.1`, Q6771).
pub(super) fn set_sheet_number(number: &str) -> bool {
    if cadaddy_mepfix::sheet_facts::is_sheet_number(number) {
        return true;
    }
    let t = number.trim();
    let letters = t.chars().take_while(char::is_ascii_uppercase).count();
    let rest = t.get(letters..).and_then(|r| r.strip_prefix('.')).unwrap_or("");
    (1..=3).contains(&letters)
        && !rest.is_empty()
        && rest.len() <= 5
        && rest.chars().next().is_some_and(|c| c.is_ascii_digit())
        && rest.chars().all(|c| c.is_ascii_digit() || c == '.')
}

/// The set's sheets `rank` keeps (by number, discipline, type and title; lower ranks first, then
/// by number), read again from the PDFs: those that aren't plans (`plans`: plans too), at most
/// `cap`, none of `skip`.
pub(super) fn sheet_pages_ranked(
    job: &GuidedJob,
    rank: &dyn Fn(&str, &str, &str, &str) -> Option<u8>,
    plans: bool,
    cap: usize,
    skip: &BTreeSet<String>,
) -> Vec<(String, cadaddy_doc::Drawing)> {
    let mut out = Vec::new();
    let Some(read_pdf) = super::file::io().and_then(|h| h.read_pdf) else {
        progress_line("  the sheets' legends and schedules: no PDF reader in this build");
        return out;
    };
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    // The numbered ones (a page known only by its file isn't a sheet of the set), in sheet order.
    let mut sheets: Vec<(u8, String, &Value)> = classified
        .iter()
        .filter_map(|c| {
            let text = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
            let kind = if text("type").is_empty() { text("sheet_type") } else { text("type") };
            let number = c.get("number").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if (kind.contains("plan") && !plans) || !set_sheet_number(&number) || skip.contains(&number) {
                return None;
            }
            let title = c.get("title").and_then(Value::as_str).unwrap_or("");
            rank(&number, &text("discipline"), &kind, title).map(|k| (k, number, c))
        })
        .collect();
    // Within a rank, the schedules first and the details, sections and elevations last (a set's
    // E sheets numbered details before schedules: its panel schedules were past the cap), then in
    // sheet order.
    let kind_rank = |c: &Value| {
        let kind = c.get("type").or_else(|| c.get("sheet_type")).and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
        if kind.contains("schedule") {
            0
        } else if ["detail", "section", "elevation"].iter().any(|k| kind.contains(k)) {
            2
        } else {
            1
        }
    };
    sheets.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| kind_rank(a.2).cmp(&kind_rank(b.2))).then(a.1.cmp(&b.1)));
    let mut missed: Vec<String> = Vec::new();
    for (_, number, c) in sheets.into_iter().take(cap) {
        // Its current copy's file and page (`printset.sheets`).
        if c.get("file").and_then(Value::as_str).is_none() || c.get("page").and_then(Value::as_u64).is_none() {
            continue;
        }
        match sheet_page(job, c, &mut files, read_pdf) {
            Ok(d) => out.push((number, d)),
            Err(e) => missed.push(format!("{number} ({e})")),
        }
    }
    if !missed.is_empty() {
        progress_line(&format!("  the sheets' legends and schedules not read: {}", missed.join(", ")));
    }
    out
}

/// The handle ranges of the job's architectural plan sheets, `(lo, hi, sheet)`: the sheets of
/// discipline A whose region is a plan (or that have no region of their own).
pub(super) fn arch_plan_spans(job: &GuidedJob) -> Vec<(u64, u64, String)> {
    job.sheet_spans
        .iter()
        .filter(|sp| cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(&sp.sheet)).eq_ignore_ascii_case("A"))
        .filter(|sp| {
            let regions: Vec<&SheetRegion> = job.sheet_regions.iter().filter(|r| sheet_key(&r.number) == sheet_key(&sp.sheet)).collect();
            regions.is_empty() || regions.iter().any(|r| matches!(r.kind.as_str(), "plan" | "enlarged_plan"))
        })
        .map(|sp| (sp.lo, sp.hi, sp.sheet.clone()))
        .collect()
}

/// Levels listed by name in the finding on piped floors with no fixtures, at most.
pub(super) const MAX_FIXTURELESS_LISTED: usize = 12;
pub(crate) fn add_sheet_links(sp: &mut cadaddy_walk3d::BuildingSpec, regions: &[SheetRegion]) {
    for r in regions.iter().take(MAX_SHEET_LINKS) {
        // A ceiling plan or a sheet of details is no level's plan: the sheets are registered onto
        // the floor plans without it (it prints every room's number, and its level took it for
        // its reference); the ceilings stage registers it itself.
        if !r.rect.iter().all(|v| v.is_finite()) || matches!(r.kind.as_str(), "rcp" | "detail" | "legend") {
            continue;
        }
        let level = Some(r.level.trim()).filter(|l| super::printmep::building_level(l)).map(level_name);
        let level = level.map(|n| sp.level(&n).map_or(n.clone(), |l| l.name.clone()));
        // The views of a several-view sheet: one link each, on its own level.
        let same = |x: &cadaddy_walk3d::levels::SheetLink| {
            x.number.eq_ignore_ascii_case(&r.number)
                && x.rect.is_none_or(|q| q == r.rect)
                && (r.view.is_none() || x.view.is_none() || x.view == r.view)
        };
        match sp.sheets.iter_mut().find(|x| same(x)) {
            Some(x) => {
                x.rect = Some(r.rect);
                if x.level.is_none() || (r.view.is_some() && x.view.is_none()) {
                    x.level = level;
                }
                if r.view.is_some() {
                    x.view.clone_from(&r.view);
                    x.levels = r.levels.iter().map(|c| level_name(c)).collect();
                }
            }
            None => sp.sheets.push(cadaddy_walk3d::levels::SheetLink {
                number: r.number.clone(),
                title: String::new(),
                discipline: Some(r.discipline.clone()).filter(|d| !d.is_empty()),
                level,
                source: "model".into(),
                rect: Some(r.rect),
                levels: r.levels.iter().map(|c| level_name(c)).collect(),
                registration: None,
                view: r.view.clone(),
            }),
        }
    }
}

/// A plan region's title: its view's, else its sheet's as the set's index (or sheet list) gives it.
pub(super) fn region_title(job: &GuidedJob, r: &SheetRegion) -> String {
    if let Some(v) = r.view.as_ref().filter(|v| !v.title.trim().is_empty()) {
        return v.title.clone();
    }
    let same = |x: &&Value| x.get("number").and_then(Value::as_str).is_some_and(|n| n.split('/').next().unwrap_or(n).eq_ignore_ascii_case(&r.number));
    [job.index.as_ref(), job.sheets.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|list| list.get("sheets").and_then(Value::as_array).and_then(|a| a.iter().find(same)))
        .find_map(|x| x.get("title").and_then(Value::as_str))
        .unwrap_or("")
        .to_string()
}

/// A level's plan among its architectural plans `(rect, titled as a floor plan, its title names
/// no part or other kind of plan, levels it draws)`: the index of the one [`level_plan_index`]
/// takes, its rectangle.
pub(super) fn level_plan_rect(rects: Vec<([f64; 4], bool, bool, usize)>) -> Option<[f64; 4]> {
    level_plan_index(&rects).and_then(|i| rects.get(i)).map(|x| x.0)
}

/// Which of a level's architectural plans `(rect, titled as a floor plan, its title names no part
/// or other kind of plan, levels it draws)` is its floor plan: one titled as its floor plan over
/// its other plans; then one whose title qualifies it as no part of the building or other kind of
/// plan (`FIRST FLOOR PLAN` over `FIRST FLOOR PLAN - SHELL BUILDING AND SLAB`: rule data
/// `sheets.part_floor_plan_title_words` and `sheets.not_floor_plan_title_words`, Q6676); then one
/// of this level alone over one that draws others too (one plan of an upper floor and a canopy
/// is neither the floor's plan nor the roof plan); then the largest (a several-view sheet's floor
/// plan, not its enlarged plans); the first of plans alike. Sheets come in at their plans'
/// scales, so a 1/8" sheet is twice the size of a 1/4" one and its size alone says nothing of
/// which plan is the level's (Q6396). One choice for the level's draft (what its wall layers
/// hold) and its region (what its walls are built from): two choices built one storey from one
/// plan with the wall layers typed off another (Q6676).
pub(super) fn level_plan_index(rects: &[([f64; 4], bool, bool, usize)]) -> Option<usize> {
    let area = |a: &[f64; 4]| (a[2] - a[0]).abs() * (a[3] - a[1]).abs();
    let better = |a: &([f64; 4], bool, bool, usize), b: &([f64; 4], bool, bool, usize)| {
        (a.1, a.2, std::cmp::Reverse(a.3)).cmp(&(b.1, b.2, std::cmp::Reverse(b.3))).then_with(|| area(&a.0).total_cmp(&area(&b.0))).is_gt()
    };
    let mut best: Option<usize> = None;
    for (i, x) in rects.iter().enumerate() {
        if best.and_then(|b| rects.get(b)).is_none_or(|b| better(x, b)) {
            best = Some(i);
        }
    }
    best
}

/// Whether a plan's title names it no part of the building (its shell, its core, its slab) nor
/// another kind of plan of the storey (a finish, furniture or code plan): rule data
/// `sheets.part_floor_plan_title_words`, `sheets.not_floor_plan_title_words` (Q6676).
pub(super) fn plain_plan_title(title: &str) -> bool {
    use cadaddy_mepfix::sheet_reader::title_names;
    use cadaddy_mepfix::wordrules;
    !title_names(title, wordrules::words("sheets.part_floor_plan_title_words"))
        && !title_names(title, wordrules::words("sheets.not_floor_plan_title_words"))
}

/// A plan region's place among its level's plans for [`level_plan_index`].
pub(super) fn plan_rank(job: &GuidedJob, r: &SheetRegion) -> ([f64; 4], bool, bool, usize) {
    let title = region_title(job, r);
    (r.plan_rect(), cadaddy_mepfix::sheet_reader::names_floor_plan(&title), plain_plan_title(&title), r.all_levels().len().max(1))
}

/// Each level's floor plans among `plans`: where a level has a plan titled as its floor plan, its
/// other plans (the finish, furniture and slab plans of the same floor, drawn again with their
/// legends, notes and tags) are no floor plan of it. A plan of several levels stays while one of
/// them has no titled floor plan.
pub(super) fn floor_plans_first<'a>(job: &GuidedJob, plans: Vec<&'a SheetRegion>) -> Vec<&'a SheetRegion> {
    let key = |l: &str| level_name(l).to_ascii_uppercase();
    let floor: Vec<bool> = plans.iter().map(|r| cadaddy_mepfix::sheet_reader::names_floor_plan(&region_title(job, r))).collect();
    let titled: BTreeSet<String> = plans.iter().zip(&floor).filter(|(_, f)| **f).flat_map(|(r, _)| r.all_levels()).map(|l| key(&l)).collect();
    plans.into_iter().zip(floor).filter(|(r, f)| *f || r.all_levels().iter().any(|l| !titled.contains(&key(l)))).map(|(r, _)| r).collect()
}

/// A sheet region that is a floor plan of the building (not site, civil or landscape, and naming
/// its level: MUST 3).
pub(super) fn is_floor_plan(r: &SheetRegion) -> bool {
    r.kind == "plan" && super::printmep::building_level(&r.level) && r.not_built.is_empty()
}

/// The discipline whose plans give the building its floors: architecture's; else (no
/// architectural floor plans) the one discipline's plans that cover the most levels (their
/// background shows the walls), never a discipline that draws no building walls (Q6037: life
/// safety, fire protection, fire alarm, general/civil, structural, telecom). `None`: no floor
/// plans at all.
pub(super) fn level_plan_discipline(job: &GuidedJob) -> Option<String> {
    if job.sheet_regions.iter().any(|r| is_floor_plan(r) && r.discipline == "A") {
        return Some("A".to_string());
    }
    let non_building = cadaddy_mepfix::wordrules::words("sheets.non_building_disciplines");
    let mut by: BTreeMap<&str, std::collections::BTreeSet<&str>> = BTreeMap::new();
    for r in job.sheet_regions.iter().filter(|r| is_floor_plan(r) && !non_building.contains(&r.discipline.as_str())) {
        by.entry(r.discipline.as_str()).or_default().insert(r.level.as_str());
    }
    by.iter().filter(|(_, l)| l.len() > 1).max_by_key(|(d, l)| (l.len(), std::cmp::Reverse(*d))).map(|(d, _)| (*d).to_string())
}

/// The discipline whose plans the other sheets are put onto (Q6284): architecture's when the set
/// has an architectural plan, else the plans the floors were taken from
/// ([`level_plan_discipline`]); `None` when there is nothing to put them onto (they stay where
/// their sheets draw them, and no level has an outline to be outside of).
pub(super) fn placement_discipline(job: &GuidedJob) -> Option<String> {
    if job.sheet_regions.iter().any(|r| r.kind == "plan" && r.discipline.eq_ignore_ascii_case("A")) {
        return Some("A".to_string());
    }
    level_plan_discipline(job)
}

/// The roof levels' framing and parapets into the drafted spec: the framing the notes on each
/// roof level's sheets name (trusses or joists, their spacing and depth; the rule's usual values
/// where a note gives none), bearing at the level's elevation, which then rises to the roof's
/// surface on the members and deck (the storey under keeps its floor to the bearing); and the
/// lowest top of parapet the sections and elevations mark above the bearing, as a height over
/// the roof's surface (the higher ones reported). A parapet an elevation read already gave the
/// level is kept. What was put in (null: nothing).
/// Revision currency between disciplines (Q6650, [`super::revcurrency`]): each sheet's revision
/// table and clouds read; every other discipline's sheet of the level that draws a clouded
/// object (or what carries it) and carries no row of that revision or later is an RFI naming
/// both sheets and the revision. The check's items of an earlier run are replaced. The audit
/// entry (null when no model spec is stored yet).
pub(crate) fn revision_currency(s: &mut Session, job: &GuidedJob) -> Result<Value> {
    let (mut sp, true) = super::bspec::current(s, "bim_build")? else { return Ok(Value::Null) };
    let report = super::revcurrency::check(s.doc()?, &job.sheet_regions, sp.units_per_foot);
    sp.rfis.retain(|r| !(r.id.starts_with(super::revcurrency::ID_PREFIX) && r.topic == super::revcurrency::TOPIC));
    let mut added = 0usize;
    for rfi in &report.rfis {
        if sp.rfis.len() >= cadaddy_walk3d::rfi::MAX_RFIS {
            break;
        }
        sp.rfis.push(rfi.clone());
        added += 1;
    }
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    let out = report.json();
    progress_line(&format!(
        "  revision currency: {} sheets read ({} with a revision table), {} revision clouds, {} clouded equipment marks; {added} sheet(s) not revised for another discipline's revision",
        out["sheets_read"], out["sheets_with_revisions"], report.clouds, report.clouded_marks
    ));
    Ok(out)
}

/// The plan sheets the job built from, `{sheet, level, discipline, type}` each (`bim.from_pdf`).
pub(crate) fn job_plan_pages(s: &Session) -> Vec<Value> {
    load_job(s).ok().flatten().map_or_else(Vec::new, |job| {
        job.sheet_regions.iter().map(|r| json!({"sheet": r.number, "level": r.level, "discipline": r.discipline, "type": r.kind})).collect()
    })
}
