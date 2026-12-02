//! Devices stage: the stage's driver (run_devices), the census's questions, the schedules and readers, the class checks.

use super::*;
use cadaddy_mepfix::key;

pub(super) fn run_devices(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    // Load sheets so the drawing has PDF-SYM block inserts from pdfnative symbol detection.
    ensure_sheets_loaded(s, job)?;

    let mut results = json!({});
    let mut total_items = 0usize;
    let mut reader_errors = Vec::new();

    // ── Primary source: PDF-SYM block inserts (pdfnative-rw2 symbol detection) ──
    // After pdfimport, repeated symbol clusters become block inserts named PDF-SYM-N
    // with a TAG attribute holding the nearby device-mark text.
    // Device types come from the sheets' legends and schedules (plus the marks every set
    // uses); notes, sheet numbers, keynotes, switch legs and dimensions never count.
    // The submittals' product types, read once: device types too.
    if !job.submittals.is_empty() && job.submittal_types.is_empty() {
        let started = web_time::Instant::now();
        let marks = super::submittals::product_marks(s, &job.submittals);
        (job.submittal_types, job.luminaire_types, job.wall_luminaire_types) = (marks.types, marks.ceiling, marks.wall);
        progress_line(&format!(
            "  submittal product types (device types too): {} in {:.1} s",
            job.submittal_types.join(", "),
            started.elapsed().as_secs_f64()
        ));
    }
    // The sheet map: what the sheets' callouts point at, where the enlarged plans sit. Its bubbles
    // are no devices (a bubble's sheet reference reads like a circuit).
    let links = job_links(s, job);
    // The census reads which enlarged views have a level off the job's sheet map (Q6700).
    if let Some(l) = &links {
        job.links = Some(super::printset::links_summary(l));
    }
    let bubbles: Vec<([f64; 2], f64, String, String)> =
        links.iter().flat_map(|l| l.callouts.iter()).map(|c| (c.at, c.radius, c.detail.clone(), c.target_sheet.clone())).collect();
    let mut census = device_census(s, job, &bubbles, &[]);
    census_questions(s, job, &mut census, links, &bubbles, &mut results)?;
    // Tags are identities: a device another sheet of its level shows at the same spot (once the
    // sheets are put onto the level's plan by the door and room numbers they share) is counted
    // once.
    let merged = device_identity(s, job, &mut census);
    if merged > 0 {
        results["identity"] = json!({"devices_merged": merged});
    }
    // The plumbing plans' fixture tags no schedule row lists, built by their letters (Q6878):
    // devices this stage reads and counts like the rest (Q6916), so the model's fixtures and the
    // stage's count are one reading. Not a mark the set's read schedules, legends or equipment
    // name, nor one read as a device already.
    let plan_tags = plan_tag_devices(s, job, &census)?;
    if !plan_tags.fixtures.is_empty() || !plan_tags.left.is_empty() {
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for r in &plan_tags.rows.rows {
            *by.entry(r.fixture.to_ascii_lowercase()).or_default() += 1;
        }
        progress_line(&format!(
            "  plumbing fixture tags no schedule row is read for, named by their letters ({TAG_PREFIX_BASIS}; inferred): {} tags {by:?}; letters a plan's note names: {:?}; fixtures {}, tags left out {}",
            plan_tags.rows.rows.len(),
            plan_tags.rows.noted,
            plan_tags.fixtures.len(),
            plan_tags.left.len()
        ));
        results["plan_tag_fixtures"] = json!({
            "tags": plan_tags.rows.rows.iter().map(|r| json!({"tag": r.tag, "fixture": r.fixture})).collect::<Vec<_>>(),
            "fixtures": plan_tags.fixtures.len(),
            "left_out": plan_tags.left.len(),
            "made": "inferred",
        });
    }
    for dv in &plan_tags.fixtures {
        *census.by_type.entry(dv.tag.clone()).or_default() += 1;
    }
    census.placed.extend(plan_tags.fixtures);
    job.plan_tag_fixtures = plan_tags.rows.to_job();
    job.plan_tag_left = plan_tags.left;
    results["circuit_tagged_symbols"] = json!(census.circuit);
    results["circuit_tagged_retyped"] = json!(census.retyped);
    results["luminaires_by_mark_alone"] = json!(census.lone_marks);
    results["luminaires_by_bare_mark"] = json!(census.bare_marks);
    if !census.inner_labels.is_empty() {
        results["luminaires_by_mark_beside_inner_lettering"] =
            json!({"by_lettering": census.inner_labels, "mark_symbols_left_out_as_copies": census.inner_label_copies});
        progress_line(&format!(
            "  luminaires typed by the schedule mark printed by their symbol, the lettering inside it an attribute: {:?}; symbols made of those marks over the same drawing left out as copies: {}",
            census.inner_labels, census.inner_label_copies
        ));
    }
    let not_devices: usize = census.not_device.values().sum();
    results["non_device_tags"] = json!(not_devices);
    results["device_types"] = json!({
        "legend_tables": census.legend_tables,
        "legend_types": census.legend_types,
        "legend_samples": census.legend_samples,
        "untagged_symbols": census.untagged,
        "not_devices": census.not_device,
        "unlisted_repeated": census.unlisted.iter().map(|(t, u)| (t.clone(), json!(u.count))).collect::<serde_json::Map<String, Value>>(),
    });
    let sym_count: usize = census.by_type.values().sum();
    if sym_count > 0 || !census.unlisted.is_empty() {
        total_items += sym_count;
        let items: Vec<Value> =
            census.by_type.iter().map(|(tag, &count)| json!({"tag": tag, "type": tag, "count": count, "source": "pdf_symbol"})).collect();
        let by_type: serde_json::Map<String, Value> = census.by_type.iter().map(|(k, v)| (k.clone(), json!(*v))).collect();
        // Unlisted tags printed again and again: ask which device each is, with a crop.
        let mut unlisted: Vec<(&String, &UnlistedTag)> = census.unlisted.iter().collect();
        unlisted.sort_by(|a, b| b.1.count.cmp(&a.1.count).then_with(|| a.0.cmp(b.0)));
        let crop_dir = super::jobtemp::dir(&job.id).join("device-tags");
        let unknowns: Vec<Value> = unlisted
            .iter()
            .enumerate()
            .map(|(i, (tag, u))| {
                let crop =
                    if i < MAX_TAG_CROPS { tag_crop(s, u.at, u.span, u.handles.first().map(String::as_str), &crop_dir, tag, &u.sheet) } else { None };
                json!({"description": tag, "tag": tag, "count": u.count, "at": u.at, "sheet": u.sheet, "handles": u.handles, "crop_path": crop})
            })
            .collect();
        results["devices"] = json!({
            "items": items,
            "count": sym_count,
            "by_type": by_type,
            "unknowns": unknowns,
            "source": "pdf_symbol_blocks",
        });
    }

    // A switch is a lighting or power plan's (Q6707): an `S` printed on another trade's plan (a
    // mechanical or plumbing plan's supply, sensor or note mark) is no switch.
    let other_trade_switches = drop_other_trade_switches(job, &mut census.placed);
    if other_trade_switches > 0 {
        results["switch_marks_on_other_trades_plans"] = json!(other_trade_switches);
        progress_line(&format!("  switch marks on other trades' plans (not electrical plans: no switch there), left out: {other_trade_switches}"));
    }
    // Every confirmed device goes in the model on its sheet's level (MUST 1): now when there is
    // a building model, and again by the bim_build stage after it drafts the spec.
    job.devices = census.placed.clone();
    // The devices each sheet gave, by kind (Q6885): a lighting plan that yields receptacles shows.
    let by_sheet = devices_by_sheet(&job.devices);
    if !by_sheet.is_empty() {
        progress_line(&format!("  devices read by sheet and kind: {}", Value::Object(by_sheet.clone())));
        results["devices_by_sheet"] = Value::Object(by_sheet);
    }
    job.enlarged_left_out = std::mem::take(&mut census.enlarged_left_out);
    // Read again: the last build's placement of the devices no longer holds (Q6645).
    job.device_placement = None;
    let has_model = s.doc().is_ok_and(|d| d.building_spec.as_deref().is_some_and(|t| !t.trim().is_empty()));
    results["model"] = if job.devices.is_empty() {
        json!({"inserted": 0})
    } else if has_model {
        super::readers::place_devices(s, &job.devices, "guided job").unwrap_or_else(|e| json!({"inserted": 0, "why_not": e.to_string()}))
    } else {
        json!({"inserted": 0, "pending": job.devices.len(), "why_not": "no building model yet: the bim_build stage puts them in after drafting it"})
    };
    devices_schedules_and_readers(s, job, &mut results, &mut total_items, &mut reader_errors, &census, sym_count)?;
    device_class_checks(job, &mut results, &census)?;

    job.audit(
        "stage_run",
        "pipeline",
        None,
        Some(StageName::Devices),
        Some(json!({"total_items": total_items, "reader_errors": reader_errors.len()})),
    );
    Ok(results)
}

/// The marks no legend lists asked about (with crops), the sheets' links' bubbles read again (a step
/// of [`run_devices`]).
pub(super) fn census_questions(
    s: &mut Session,
    job: &mut GuidedJob,
    census: &mut DeviceCensus,
    links: Option<cadaddy_mepfix::printlinks::SheetLinks>,
    bubbles: &[([f64; 2], f64, String, String)],
    results: &mut Value,
) -> Result<()> {
    // Marks the loaded sheets' legends don't list may be a luminaire schedule's on a sheet the
    // drawing doesn't hold (the set's electrical schedules sheet): read those, and count again
    // when they list any. The marks are a symbol's tag, or lettering the electrical plans print
    // again and again by plain linework (`LA-1` over `P1-6` by a rectangle drawn loose, Q6639).
    // A mark counted already (`by_type`, a symbol read by its shape) that no loaded legend lists
    // asks too: the set's legends are read whether or not an unlisted mark asks for them, so a
    // plumbing legend's `FW` types the plans' `FW`s with no junk mark to send for it (Q6952).
    let (plan_tags, asking) = marks_asking_unloaded(census);
    if !asking.is_empty() {
        let unloaded = schedule_legends_on(&unloaded_schedule_pages(job), &plan_tags);
        let listed: Vec<&String> = asking.iter().filter(|t| unloaded.iter().any(|(_, l)| l.types.contains(t.as_str()))).collect();
        if !unloaded.is_empty() {
            progress_line(&format!(
                "  luminaire schedules and legends on sheets not loaded: {} on {:?}; the plans' marks no loaded legend lists that they list: {:?}",
                unloaded.len(),
                unloaded.iter().map(|(n, _)| n.as_str()).collect::<BTreeSet<_>>(),
                listed
            ));
        }
        if !listed.is_empty() {
            results["schedules_not_loaded"] = schedule_legends_json(&unloaded);
            *census = device_census(s, job, bubbles, &unloaded);
        }
    }
    // Inside a registered enlarged plan's boundary its sheet is the authority: its devices move
    // onto the overall plan there, and the overall plan's own copies there are left out.
    if let Some(links) = links {
        let summary = super::printset::links_summary(&links);
        results["links"] = summary.clone();
        job.links = Some(summary);
        let registered: Vec<String> = links
            .enlarged
            .iter()
            .filter(|e| e.registered)
            .take(MAX_UNREGISTERED_LISTED)
            .map(|e| {
                let scale = e.scale.map(|k| format!(" at {k}x")).unwrap_or_default();
                format!("{} view {} \"{}\" onto {} by {}{scale}", e.sheet, e.detail, e.title.trim(), e.overall_sheet, e.method)
            })
            .collect();
        if !registered.is_empty() {
            progress_line(&format!("  enlarged views registered onto their overall plans: {}", registered.join("; ")));
        }
        let (moved, dropped) = enlarged_authority(job, &links, census);
        if moved + dropped > 0 {
            results["enlarged_devices"] = json!({"moved_onto_overall_plans": moved, "overall_copies_left_out": dropped});
        }
        let unplaced = unregistered_enlarged(job, &links);
        if !unplaced.is_empty() {
            results["enlarged_unregistered"] = json!(unplaced);
        }
    }
    Ok(())
}

/// The marks the plans print (upper case: counted devices, unlisted tags, stray lettering and
/// unread marks printed often enough) and, of them, those no loaded legend or schedule lists: the
/// marks that send the devices stage to the legends on the sheets not loaded (Q6639, Q6952).
pub(super) fn marks_asking_unloaded(census: &DeviceCensus) -> (BTreeSet<String>, BTreeSet<String>) {
    let unread = census.unread_marks.iter().filter(|(_, n)| **n >= MIN_UNREAD_MARK_REPEATS).map(|(t, _)| t);
    let loaded: BTreeSet<String> = census.legend_types.iter().chain(census.listed_marks.iter()).map(|t| t.trim().to_ascii_uppercase()).collect();
    let plan_tags: BTreeSet<String> = census
        .by_type
        .keys()
        .chain(census.unlisted.keys())
        .chain(census.stray.iter())
        .chain(unread)
        .map(|t| t.trim().to_ascii_uppercase())
        .filter(|t| !t.is_empty())
        .collect();
    let asking = plan_tags.iter().filter(|t| !loaded.contains(t.as_str())).cloned().collect();
    (plan_tags, asking)
}

/// The schedules read for device marks, the window types off the sheets, the MEP, conduit and gear
/// readers run, and the finding when the electrical plans gave no devices (a step of
/// [`run_devices`]).
pub(super) fn devices_schedules_and_readers(
    s: &mut Session,
    job: &mut GuidedJob,
    results: &mut Value,
    total_items: &mut usize,
    reader_errors: &mut Vec<String>,
    census: &DeviceCensus,
    sym_count: usize,
) -> Result<()> {
    // ── Secondary: schedules.read for device marks in schedule tables ──
    // Each sheet's frame goes with it: its title block and border are never schedule rows.
    let frames: Vec<Value> = job.sheet_regions.iter().map(|r| json!({"rect": r.rect, "area": r.area, "title_block": r.title_block})).collect();
    let params = if frames.is_empty() { json!({}) } else { json!({"sheets": frames}) };
    match s.execute("schedules.read", &params) {
        Ok(v) => {
            if let Some(items) = v.get("items").and_then(Value::as_array) {
                *total_items += items.len();
            }
            results["schedules"] = v;
        }
        Err(e) => {
            reader_errors.push(format!("schedules.read: {e}"));
        }
    }
    // The window types on the sheets the drawing doesn't hold (Q6711): a window schedule sheet,
    // a graphical schedule or storefront elevations are no plans, so the job never loaded them
    // and every window took the default 5'-0" height. Each is read again off its file; its window
    // rows go after the plans' own (a mark a plan sheet's schedule types keeps that row).
    let typed = window_types_off_sheets(job, s.doc().ok());
    if !typed.is_empty() {
        let rows: usize = typed.iter().map(|t| t.get("rows").and_then(Value::as_array).map_or(0, Vec::len)).sum();
        let list: Vec<String> = typed
            .iter()
            .map(|t| {
                format!(
                    "{} ({}, {} rows)",
                    t.get("title").and_then(Value::as_str).unwrap_or(""),
                    t.get("from").and_then(Value::as_str).unwrap_or(""),
                    t.get("rows").and_then(Value::as_array).map_or(0, Vec::len)
                )
            })
            .collect();
        progress_line(&format!("  window types and door schedules read off sheets the drawing doesn't hold: {rows} rows: {}", list.join("; ")));
        if !results.get("schedules").is_some_and(Value::is_object) {
            results["schedules"] = json!({"schedules": [], "tags": []});
        }
        if let Some(a) = results.get_mut("schedules").and_then(|v| v.get_mut("schedules")).and_then(Value::as_array_mut) {
            a.extend(typed);
        } else {
            results["schedules"]["schedules"] = Value::Array(typed);
        }
    }

    // ── Tertiary: existing readers (may be stubs but call them for completeness) ──
    for (cmd, key) in [("mep.read_devices", "mep_devices"), ("conduit.read", "conduit"), ("gear.read", "gear")] {
        match s.execute(cmd, &json!({})) {
            Ok(v) => {
                if let Some(items) = v.get("items").and_then(Value::as_array) {
                    *total_items += items.len();
                }
                if results.get(key).is_none() {
                    results[key] = v;
                }
            }
            Err(e) => {
                let msg = e.to_string();
                reader_errors.push(format!("{cmd}: {msg}"));
                results[key] = json!({"error": msg});
            }
        }
    }

    // MUST 1: No empty success — 0 devices found is a finding. On electrical plans no device
    // symbol at all is one too, and always asked.
    let e_plans = plan_sheets(job, "E");
    // The question is about devices: plumbing fixtures read off a plan (its schedule's tubs and
    // lavatories) are the plumbing trade's, and say nothing of the electrical devices (Q6829).
    let fixtures = census.placed.iter().filter(|dv| plumbing_kind(dv)).count().min(sym_count);
    let (device_syms, device_items) = (sym_count - fixtures, total_items.saturating_sub(fixtures));
    let no_symbols = device_syms == 0 && census.unlisted.is_empty() && !e_plans.is_empty();
    if device_items == 0 || no_symbols {
        let mut msg = if reader_errors.is_empty() {
            "Devices stage found 0 devices on all sheets".to_string()
        } else {
            format!("Devices stage found 0 devices; reader errors: {}", reader_errors.join("; "))
        };
        if fixtures > 0 {
            msg.push_str(&format!(" ({fixtures} plumbing fixtures read, no other device)"));
        }
        job.add_finding(
            StageName::Devices,
            &msg,
            "No E-sheets found in the project or readers returned empty; check that classify tagged electrical sheets",
            4,
            vec!["Check that classify identified E-discipline sheets".into(), "Try mep.read_devices directly".into()],
            None,
            false,
        );
        let qid = job.next_qid(StageName::Devices);
        if !e_plans.is_empty() {
            // Asked when someone is there; its default ("no devices") builds the model with no
            // devices, listed in the findings, so an unattended job assumes it (Q6668).
            job.always_ask.insert(qid.clone());
            job.assume_in_auto.insert(qid.clone());
        }
        let q = Question {
            id: qid,
            stage: StageName::Devices,
            question: if e_plans.is_empty() {
                "No devices detected. Are there device symbols on the electrical sheets?".into()
            } else {
                format!("No device symbols counted on the electrical plans ({}). Are there devices on them?", e_plans.join(", "))
            },
            why: "The device reader found 0 items; the takeoff needs device counts".into(),
            choices: vec!["There should be devices — re-check".into(), "No devices on these sheets".into()],
            evidence: zero_evidence(&e_plans),
            default: Some("No devices on these sheets".into()),
            answer_schema: Some(json!({"type": "string"})),
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Completeness,
        };
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::Devices) {
            st.completeness.push(q);
        }
    }
    Ok(())
}

/// The devices' completeness by class (every class the plans should show, with the questions and
/// findings when one is missing), and samples of the devices read to verify (a step of
/// [`run_devices`]).
pub(super) fn device_class_checks(job: &mut GuidedJob, results: &mut Value, census: &DeviceCensus) -> Result<()> {
    // MUST 9: Completeness checkpoints per device class.
    let device_classes = [
        ("duplex_receptacle", "duplex receptacles"),
        (key::GFCI, "GFCI receptacles"),
        ("ef", "exhaust fans"),
        ("light", "light fixtures"),
        ("switch", "switches"),
        ("data", "data outlets"),
        ("fire_alarm", "fire alarm devices"),
    ];

    if let Some(devices) = results.get("devices") {
        // Collect unlisted tag names for "they are drawn as <tag>" choices.
        let unlisted_tags: Vec<String> = census.unlisted.keys().take(10).cloned().collect();
        for (class_key, class_label) in &device_classes {
            let count = devices.get("by_type").and_then(|bt| bt.get(*class_key)).and_then(Value::as_u64).unwrap_or(0);
            // MUST 9: Always ask — even for 0 ("I counted 0 X — anything not counted?").
            // Build choices: "count is complete", "none on this sheet", or "they are drawn as <tag>"
            // for each unlisted tag, plus "there are uncounted devices".
            let mut choices = vec!["Count is complete".into()];
            if count == 0 {
                choices.push("None on these sheets".into());
            }
            for tag in &unlisted_tags {
                choices.push(format!("They are drawn as '{tag}'"));
            }
            choices.push("There are uncounted devices".into());
            let qid = job.next_qid(StageName::Devices);
            let q = Question {
                id: qid,
                stage: StageName::Devices,
                question: format!("I counted {count} {class_label}. Are there any {class_label} I did not count?",),
                why: format!("Completeness checkpoint for {class_label}"),
                choices,
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: None,
                    values: Some(json!({
                        "class": class_key,
                        "count": count,
                        "legend_entry": census.legend_types.contains(*class_key),
                    })),
                    handles: Vec::new(),
                    // MUST 9: tiled_crops with every counted item boxed.
                    tiled_crops: devices
                        .get("tiled_crops")
                        .and_then(|tc| tc.get(*class_key))
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect()),
                    // MUST 9: leftover clusters that might be uncounted.
                    leftovers: devices.get("unknowns").and_then(Value::as_array).map_or_else(Vec::new, |unknowns| {
                        unknowns
                            .iter()
                            .take(10)
                            .map(|u| LeftoverCandidate {
                                description: u.get("description").and_then(Value::as_str).unwrap_or("?").to_string(),
                                crop_path: u.get("crop_path").and_then(Value::as_str).map(String::from),
                                at: u.get("at").and_then(|a| {
                                    let arr = a.as_array()?;
                                    Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
                                }),
                                sheet: u.get("sheet").and_then(Value::as_str).map(String::from),
                                count: u.get("count").and_then(Value::as_u64).unwrap_or(1) as usize,
                            })
                            .collect()
                    }),
                }),
                default: Some("Count is complete".into()),
                answer_schema: None,
                answer: None,
                answered_by: None,
                answered_at: None,
                kind: QuestionKind::Completeness,
            };
            job.add_question_to_worklist(&q);
            if let Some(st) = job.stage_mut(StageName::Devices) {
                st.completeness.push(q);
            }
        }

        // MUST 10: Unknown/foreign symbols — ask to learn them, with choices from the legend.
        // Q6021 MUST 2: never create a question with empty text; skip symbols with no tag.
        if let Some(unknowns) = devices.get("unknowns").and_then(Value::as_array) {
            for unk in unknowns.iter().take(MAX_QUESTIONS_PER_STAGE) {
                let desc = unk.get("description").and_then(Value::as_str).unwrap_or("");
                // Q6021 MUST 2: skip if the description/tag is empty or whitespace-only.
                if desc.trim().is_empty() {
                    continue;
                }
                let count = unk.get("count").and_then(Value::as_u64).unwrap_or(1);
                let tagged = unk.get("tag").and_then(Value::as_str).is_some_and(|t| !t.trim().is_empty());
                let sheet = unk.get("sheet").and_then(Value::as_str).map(String::from);
                // Build choices: legend device types (near-matching first, then the rest),
                // plus non-device and skip.
                let mut choices: Vec<String> = Vec::new();
                let desc_lower = desc.to_ascii_lowercase();
                // Near-matches first: types whose name shares a prefix or substring with the tag.
                let mut near: Vec<&String> = Vec::new();
                let mut rest: Vec<&String> = Vec::new();
                for lt in &census.legend_types {
                    let lt_lower = lt.to_ascii_lowercase();
                    if lt_lower.contains(&desc_lower) || desc_lower.contains(&lt_lower) {
                        near.push(lt);
                    } else {
                        rest.push(lt);
                    }
                }
                for lt in near.iter().take(8) {
                    choices.push(lt.to_string());
                }
                for lt in rest.iter().take(12usize.saturating_sub(choices.len())) {
                    choices.push(lt.to_string());
                }
                choices.push("a window/door/room/equipment tag (not a device)".into());
                choices.push("skip".into());
                let qid = job.next_qid(StageName::Devices);
                let q = Question {
                    id: qid,
                    stage: StageName::Devices,
                    question: if tagged {
                        format!("Unknown symbol tag '{desc}' printed by {count} symbols, but no legend or schedule lists it — which device is it?")
                    } else {
                        format!("Unknown symbol: '{desc}' found {count} time(s) — which device is it?")
                    },
                    why: if tagged {
                        "Device types come from the legend and schedules; answering adds this tag's symbols to the count".into()
                    } else {
                        "Foreign/unknown symbol not matched to any library entry; learning it adds to future counts".into()
                    },
                    choices,
                    evidence: Some(QuestionEvidence {
                        crop_png_path: unk.get("crop_path").and_then(Value::as_str).map(String::from),
                        // Q6021 MUST 2: always include the sheet reference.
                        sheet: sheet.clone(),
                        at: unk.get("at").and_then(|a| {
                            let arr = a.as_array()?;
                            Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
                        }),
                        values: Some(json!({"description": desc, "count": count, "sheet": sheet})),
                        handles: unk
                            .get("handles")
                            .and_then(Value::as_array)
                            .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                            .unwrap_or_default(),
                        tiled_crops: None,
                        leftovers: Vec::new(),
                    }),
                    default: Some("skip".into()),
                    answer_schema: Some(
                        json!({"type": "object", "properties": {key::DEVICE_TYPE: {"type": "string"}, "symbol_name": {"type": "string"}}}),
                    ),
                    answer: None,
                    answered_by: None,
                    answered_at: None,
                    kind: QuestionKind::Completeness,
                };
                job.add_question_to_worklist(&q);
                if let Some(st) = job.stage_mut(StageName::Devices) {
                    st.completeness.push(q);
                }
            }
        }
    }

    // Verify samples for detected devices.
    if let Some(devices) = results.get("devices")
        && let Some(items) = devices.get("items").and_then(Value::as_array)
    {
        for item in items.iter().take(MAX_VERIFY_SAMPLES) {
            let dev_type = item.get("type").and_then(Value::as_str).unwrap_or("?");
            let tag = item.get("tag").and_then(Value::as_str).unwrap_or("?");
            let qid = job.next_qid(StageName::Devices);
            let q = Question {
                id: qid,
                stage: StageName::Devices,
                question: format!("Device '{tag}' detected as {dev_type} — type right?"),
                why: "Verify sample: spot-checking device detection".into(),
                choices: vec!["Correct".into(), "Wrong type".into(), "Not a device".into()],
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: item.get("at").and_then(|a| {
                        let arr = a.as_array()?;
                        Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
                    }),
                    values: Some(item.clone()),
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
            if let Some(st) = job.stage_mut(StageName::Devices) {
                st.verify.push(q);
            }
        }
    }
    Ok(())
}
