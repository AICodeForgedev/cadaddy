//! Walls and rooms: rooms traced, numbered and named, building shells, storeys and wall types.

use super::*;

/// The imported plan sheets of a discipline (`A`, `E`…): their numbers.
pub(super) fn plan_sheets(job: &GuidedJob, discipline: &str) -> Vec<String> {
    let mut out: Vec<String> = job
        .sheet_regions
        .iter()
        .filter(|r| r.discipline.eq_ignore_ascii_case(discipline) && matches!(r.kind.as_str(), "plan" | "enlarged_plan"))
        .map(|r| r.number.clone())
        .collect();
    out.dedup();
    out.truncate(MAX_VERIFY_SAMPLES);
    out
}

/// Where room names may be when none were read on the architectural plans (Q6668), for review.
pub(super) fn zero_rooms_hints() -> Vec<String> {
    vec![
        "Room names or numbers may be tagged on another architectural sheet (an equipment, finish or furniture plan) rather than the floor plan"
            .into(),
        "Room names may be drawn as stroked lettering (lines, not text), which the reader can't read as names".into(),
        "Room tags may sit outside the plan's view (in a schedule or a key plan); answer \"There should be rooms — re-check\" to read them again"
            .into(),
    ]
}

/// Evidence for a stage that read nothing: the plans it read (the first is the sheet to look at).
pub(super) fn zero_evidence(plans: &[String]) -> Option<QuestionEvidence> {
    let first = plans.first()?;
    Some(QuestionEvidence {
        crop_png_path: None,
        sheet: Some(first.clone()),
        at: None,
        values: Some(json!({"plans": plans, "found": 0})),
        handles: Vec::new(),
        tiled_crops: None,
        leftovers: Vec::new(),
    })
}

/// A room's floor area read by `rooms.list` (`areaSqFt`; `area_sqft` as older callers gave it),
/// square feet; 0 when none is given or it isn't a number.
pub(super) fn room_sq_ft(room: &Value) -> f64 {
    room.get("areaSqFt").or_else(|| room.get("area_sqft")).and_then(Value::as_f64).filter(|a| a.is_finite()).unwrap_or(0.0)
}

/// Q6582: the room tags whose room traces to 0 sq ft (no enclosed outline around the tag), said
/// once as one finding with each tag's sheet and place, never asked as "name and area right?".
pub(super) fn tags_with_no_room(job: &mut GuidedJob, rooms: &[Value]) {
    let none: Vec<&Value> = rooms.iter().filter(|r| room_sq_ft(r) <= 0.0).collect();
    if none.is_empty() {
        return;
    }
    let said: Vec<String> = none
        .iter()
        .take(MAX_QUESTIONS_PER_STAGE)
        .map(|r| {
            let text = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim().chars().take(40).collect::<String>();
            let at = r.get("at").and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?]));
            let sheet = text("sheet");
            format!(
                "{} '{}'{}{}",
                text("number"),
                text("name"),
                if sheet.is_empty() { String::new() } else { format!(" on {sheet}") },
                at.map_or_else(String::new, |[x, y]| format!(" at ({x:.0}, {y:.0})"))
            )
        })
        .collect();
    let more = none.len().saturating_sub(said.len());
    let first = none.first().copied();
    job.add_finding(
        StageName::Rooms,
        &format!(
            "{} room tag(s) with no enclosed room: {}{}",
            none.len(),
            said.join("; "),
            if more > 0 { format!("; and {more} more") } else { String::new() }
        ),
        "The tag is read but no closed outline of walls, doors and openings around it traces (a wall gap, a door drawn as a swing only, the tag outside its room): its room has no floor area, so its finishes, ceiling and devices have no room",
        3,
        vec!["Close the room's outline on the plan (or move the tag into its room) and run the rooms stage again".into(), "Not a room: leave the tag out".into()],
        Some(QuestionEvidence {
            crop_png_path: None,
            sheet: first.and_then(|r| r.get("sheet").and_then(Value::as_str)).map(str::to_string),
            at: first.and_then(|r| r.get("at")).and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?])),
            values: Some(json!({"tags": none.iter().take(MAX_QUESTIONS_PER_STAGE).map(|r| json!({
                "number": r.get("number"), "name": r.get("name"), "sheet": r.get("sheet"), "at": r.get("at"), "level": r.get("level"),
            })).collect::<Vec<_>>()})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        false,
    );
}

/// Whether a rooms stage room is a room tag no outline was traced round on the plan
/// ([`add_untraced_tags`]): the build traces it on its storey's floor from where the tag is.
pub(super) fn untraced_tag(r: &Value) -> bool {
    r.get("traced").and_then(Value::as_bool) == Some(false)
}

/// The room tags `rooms.list` read in the plans' tag style with no outline traced round them
/// (`untraced`) into its rooms (Q6899): a room is its tag, so each is a room of the stage, with no
/// area here and `traced: false`; the build traces it on its storey's floor. A number a room
/// already has is not added again. How many were added.
pub(super) fn add_untraced_tags(rooms_result: &mut Value) -> usize {
    let Some(o) = rooms_result.as_object_mut() else { return 0 };
    let Some(Value::Array(tags)) = o.remove("untraced") else { return 0 };
    let key = |r: &Value| r.get("number").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let Some(list) = o.get_mut("rooms").and_then(Value::as_array_mut) else { return 0 };
    let mut have: BTreeSet<String> = list.iter().map(key).filter(|n| !n.is_empty()).collect();
    let mut added = 0usize;
    let point = |v: Option<&Value>| v.and_then(|a| Some(cadaddy_geom::Vec2::new(a.get(0)?.as_f64()?, a.get(1)?.as_f64()?))).filter(|p| p.is_finite());
    for t in tags {
        let n = key(&t);
        if n.is_empty() || !have.insert(n) {
            continue;
        }
        // A room traced with no number round the tag is the tag's room: it takes the number.
        let at = point(t.get("at"));
        let holder = list.iter_mut().find(|r| {
            key(r).is_empty()
                && at.is_some_and(|at| {
                    let outline: Vec<cadaddy_geom::Vec2> =
                        r.get("outline").and_then(Value::as_array).into_iter().flatten().filter_map(|q| point(Some(q))).collect();
                    outline.len() >= 3 && cadaddy_geom::point_in_polygon(&outline, at)
                })
        });
        if let Some(r) = holder.and_then(Value::as_object_mut) {
            r.insert("number".into(), t.get("number").cloned().unwrap_or(Value::Null));
            continue;
        }
        list.push(json!({
            "name": t.get("name").cloned().unwrap_or(Value::Null),
            "number": t.get("number").cloned().unwrap_or(Value::Null),
            "at": t.get("at").cloned().unwrap_or(Value::Null),
            "area": 0.0,
            "areaSqFt": 0.0,
            "traced": false,
            "basis": t.get("basis").cloned().unwrap_or(Value::Null),
        }));
        added += 1;
    }
    let n = list.len();
    o.insert("count".into(), json!(n));
    added
}

/// A finish or material tag (GYP 01, CPT-1, VCT 2, ACT-1) traced in its room: a room read with a
/// finish code for a name and a short number, or none.
pub(super) fn finish_tag(r: &Value) -> bool {
    let name = r.get("name").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let first = name.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("");
    let short_number = r.get("number").and_then(Value::as_str).is_none_or(|n| n.trim().len() <= 2);
    short_number && cadaddy_mepfix::wordrules::words("rooms.finish_codes").contains(&first)
}

pub(super) fn run_rooms(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    // Load plan-sheet PDFs into the drawing so rooms.list finds entities.
    ensure_sheets_loaded(s, job)?;
    let mut clock = StepClock::new("rooms");
    // A roof plan makes no rooms: its labels are roof areas, canopies and notes (Q6285).
    let roof = roof_plan_test(job);
    // Each floor plan's labels read in full, sheet by sheet (a whole set's labels are more than
    // one reading traces: the last floors were left out).
    // (A level's floor plan, not its finish or furniture plan: those print the floor again with
    // legends and tags no room has.)
    let plans = |arch_only: bool| room_plans(job, arch_only);
    // The plans no room is read on, and why: a floor plan with no level reads none (its rooms
    // would be on no floor), a roof plan none.
    let not_read: Vec<Value> = job
        .sheet_regions
        .iter()
        .filter(|r| r.kind == "plan")
        .filter_map(|r| {
            let why = if !r.not_built.is_empty() {
                format!("the sheet is not built ({})", r.not_built)
            } else if roof(r) {
                "a roof plan makes no rooms".to_string()
            } else {
                return None;
            };
            Some(json!({"sheet": r.number, "level": r.level, "discipline": r.discipline, "why": why}))
        })
        .take(MAX_QUESTIONS_PER_STAGE)
        .collect();
    let (regions, read_on) = room_regions(job);
    // With outlines: the typical-room plans' devices are stamped into each room of the type. And
    // the room tags no outline traces round on the plan: a room is its tag (Q6899).
    let mut params = json!({"outline": true, "untraced_tags": true});
    if !regions.is_empty() {
        params["regions"] = json!(regions);
    }
    // A print set with no floor plan view to read names no room: its other sheets' notes,
    // schedules and title blocks are no room's (Q6324: all of a set's ~80 sheets' notes were
    // traced as one storey's names). A drawing that is no print set is its own plan.
    let no_plan_view = regions.is_empty() && !job.sheet_regions.is_empty();
    let (mut rooms_result, read_on) = if no_plan_view {
        (json!({"rooms": [], "count": 0}), "none: the set has no floor plan view to read rooms on")
    } else if regions.is_empty() {
        (s.execute("rooms.list", &params)?, "the whole drawing (no print set)")
    } else {
        (s.execute("rooms.list", &params)?, read_on)
    };
    clock.done("rooms traced on the floor plans");
    let name_candidates = rooms_result.as_object_mut().and_then(|o| o.remove("nameCandidates"));
    let untraced = add_untraced_tags(&mut rooms_result);
    if let Some(c) = &name_candidates {
        let n = |k: &str| c.get(k).and_then(Value::as_u64).unwrap_or(0);
        progress_line(&format!(
            "  room names read on {read_on}: {} texts, {} outside the plan views, {} kept, dropped {}",
            n("texts"),
            n("outside_plan_views"),
            n("kept"),
            c.get("dropped").map(Value::to_string).unwrap_or_default()
        ));
    }
    // Architecture gives the rooms; the other disciplines' plans of a floor may give their numbers
    // (an architectural plan can tag guest rooms with the unit type only). From those plans only a
    // numbered room whose number the architectural plans didn't give is taken: a room they'd add
    // without one is a phantom (their notes, their equipment rooms drawn again).
    // Added after the checks below: they are where their own sheet draws them, not on the
    // architectural plan the building's outline is read from.
    let mut extra_rooms: Vec<Value> = Vec::new();
    // (The trades' plans: not the general, code, life safety or structural sheets, which carry
    // no building of their own - a project information sheet's tables traced for minutes.)
    let non_building = cadaddy_mepfix::wordrules::words("sheets.non_building_disciplines");
    let others: Vec<[f64; 4]> = job
        .sheet_regions
        .iter()
        .filter(|r| r.kind == "plan" && r.not_built.is_empty() && !roof(r) && !r.discipline.eq_ignore_ascii_case("A"))
        .filter(|r| !non_building.contains(&r.discipline.to_ascii_uppercase().as_str()))
        .map(SheetRegion::plan_rect)
        .collect();
    if !others.is_empty()
        && plans(true).len() == regions.len()
        // Numbered tags only: another trade's plan numbers a room, its notes name none (Q6324).
        && let Ok(more) = s.execute("rooms.list", &json!({"outline": false, "regions": others, "numbered_only": true}))
    {
        let extra: Vec<Value> = more
            .get("rooms")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|r| r.get("number").and_then(Value::as_str).is_some_and(|n| !n.trim().is_empty()))
            // On its floor by the floor's numbering: a guest floor's rooms start with its
            // number (205 on level 2); a note's or a schedule's number doesn't.
            .filter_map(|r| {
                let at = r.get("at").and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?]));
                // The floor of the sheet it was read on (the whole sheet: a room by its edge is
                // outside the plan area).
                let sheet = at.and_then(|at| job.sheet_regions.iter().filter(|r| r.kind == "plan").find(|r| in_rect(&r.rect, at)))?;
                let floor = sheet.level.chars().find(char::is_ascii_digit)?;
                let number = r.get("number").and_then(Value::as_str).unwrap_or("").trim();
                if number.len() < 3 || !number.starts_with(floor) {
                    return None;
                }
                // On that sheet's level, not the one the read guessed (a third-floor number
                // numbered a first-floor room).
                let mut r = r.clone();
                if let Some(o) = r.as_object_mut() {
                    o.insert("level".into(), json!(sheet.level));
                    o.insert("sheet".into(), json!(sheet.number));
                }
                Some(r)
            })
            .collect();
        // Each number once (every discipline's plan of the floor gives it).
        let mut seen = BTreeSet::new();
        extra_rooms = extra
            .into_iter()
            .filter(|r| seen.insert(r.get("number").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase()))
            .map(|mut r| {
                if let Some(o) = r.as_object_mut() {
                    o.insert("other_trade".into(), json!(true));
                }
                r
            })
            .collect();
    }
    clock.done("other trades' plans read for room numbers");
    // A room carries the level of the sheet it was read on (Q5291 MUST 2): the sheet's level
    // wins over a spec's guess.
    if let Some(list) = rooms_result.get_mut("rooms").and_then(Value::as_array_mut) {
        for room in list.iter_mut() {
            let at = room.get("at").and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?]));
            let Some(region) = at.and_then(|at| job.level_at(at)) else { continue };
            if let Some(o) = room.as_object_mut() {
                if !region.level.is_empty() {
                    o.insert("level".into(), json!(region.level));
                }
                o.insert("sheet".into(), json!(region.number));
            }
        }
    }
    let dropped = rooms_off_the_building(job, &mut rooms_result);
    if !not_read.is_empty() {
        progress_line(&format!("  plans no room is read on: {}", not_read.len()));
    }
    if let Some(o) = rooms_result.as_object_mut() {
        if !not_read.is_empty() {
            o.insert("plans_not_read".into(), json!(not_read));
        }
        o.insert("not_rooms".into(), dropped);
        // The plan views read (none: the whole drawing): the later stages read the rooms there.
        o.insert("read_regions".into(), json!(regions));
        let mut names = name_candidates.unwrap_or_else(|| json!({}));
        if let Some(c) = names.as_object_mut() {
            c.insert("read_on".into(), json!(read_on));
        }
        o.insert("name_candidates".into(), names);
        if let Some(n) = o.get("rooms").and_then(Value::as_array).map(Vec::len) {
            o.insert("count".into(), json!(n));
        }
    }
    if let Some(list) = rooms_result.get_mut("rooms").and_then(Value::as_array_mut) {
        list.retain(|r| !finish_tag(r));
    }
    if !no_plan_view {
        let n = rooms_on_other_plans(s, job, &mut rooms_result, &regions)?;
        if n > 0 {
            progress_line(&format!("  rooms read on another plan of their level (its floor plan names none): {n}"));
        }
        clock.done("other plans of the levels with no room read for their names");
    }
    let duplicates = one_room_per_number(job, &mut rooms_result);
    if !extra_rooms.is_empty()
        && let Some(list) = rooms_result.get_mut("rooms").and_then(Value::as_array_mut)
    {
        // Only numbers the architectural plans' rooms (as checked) don't have.
        let key = |r: &Value| r.get("number").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        let have: BTreeSet<String> = list.iter().map(key).filter(|n| !n.is_empty()).collect();
        list.extend(extra_rooms.into_iter().filter(|r| !have.contains(&key(r))));
        let n = list.len();
        if let Some(o) = rooms_result.as_object_mut() {
            o.insert("count".into(), json!(n));
        }
    }
    let (removed, renamed) = apply_room_answers(job, &mut rooms_result);
    clock.done("rooms checked against the building, numbers and answers");
    if let Some(o) = rooms_result.as_object_mut() {
        if duplicates > 0 {
            o.insert("duplicates_merged".into(), json!(duplicates));
        }
        if removed > 0 {
            o.insert("removed_by_answers".into(), json!(removed));
        }
        if renamed > 0 {
            o.insert("renamed_by_answers".into(), json!(renamed));
        }
        if duplicates + removed > 0
            && let Some(n) = o.get("rooms").and_then(Value::as_array).map(Vec::len)
        {
            o.insert("count".into(), json!(n));
        }
    }

    let rooms = rooms_result.get("rooms").and_then(Value::as_array);
    let room_count = rooms.map_or(0, Vec::len);
    {
        let mut by: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
        for r in rooms.into_iter().flatten() {
            let e = by.entry(r.get("level").and_then(Value::as_str).unwrap_or("?").to_string()).or_default();
            e.0 += 1;
            if r.get("number").and_then(Value::as_str).is_some_and(|n| !n.trim().is_empty()) {
                e.1 += 1;
            }
            if untraced_tag(r) {
                e.2 += 1;
            }
        }
        progress_line(&format!(
            "  rooms per level (rooms, with a number, room tags with no outline traced on the plan: the build traces them on the floor): {by:?}"
        ));
        if untraced > 0 {
            progress_line(&format!("  room tags in the plans' tag style with no outline traced round them, kept as rooms: {untraced}"));
        }
    }

    // MUST 1: No empty success — 0 rooms is a finding.
    rooms_none_read(room_count, job)?;

    rooms_questions(&rooms, job)?;

    // The keys the documents state (a cover sheet's or code analysis's "96 KEY HOTEL") against
    // the guest rooms read: a gate.
    rooms_against_stated(&mut rooms_result, job, s)?;

    job.audit("stage_run", "pipeline", None, Some(StageName::Rooms), Some(json!({"rooms_found": room_count})));
    Ok(rooms_result)
}

/// The rooms read against the counts the documents state (the code sheet, the schedules), the keys gate and the rooms out of reach (a step of [`run_rooms`]).
fn rooms_against_stated(rooms_result: &mut Value, job: &mut GuidedJob, s: &mut Session) -> Result<()> {
    let read: Vec<Value> = rooms_result.get("rooms").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut stated: Vec<(u32, String, String)> = {
        let refs = job_sheet_refs(job);
        cadaddy_mepfix::sheet_facts::texts(s.doc()?)
            .into_iter()
            .filter_map(|t| {
                let n = stated_keys(&t.value)?;
                let sheet = refs
                    .iter()
                    .find(|r| t.at.x >= r.rect[0] && t.at.x <= r.rect[2] && t.at.y >= r.rect[1] && t.at.y <= r.rect[3])
                    .map_or_else(String::new, |r| r.number.clone());
                Some((n, sheet, t.value.chars().take(120).collect()))
            })
            .take(MAX_KEY_STATEMENTS)
            .collect()
    };
    // The cover sheet and code analysis the job didn't import: the general sheets read off their files.
    if stated.is_empty() {
        for (number, page) in non_plan_pages(job, "G") {
            for t in cadaddy_mepfix::sheet_facts::texts(&page) {
                if let Some(n) = stated_keys(&t.value)
                    && stated.len() < MAX_KEY_STATEMENTS
                {
                    stated.push((n, number.clone(), t.value.chars().take(120).collect()));
                }
            }
        }
    }
    if let Some(gate) = keys_gate(&stated, &read) {
        if gate["gate"] == "fail" {
            job.add_finding(
                StageName::Rooms,
                "Guest rooms read differ from the keys the documents state",
                &format!(
                    "The documents state {} keys ({} {:?}); the plans gave {} guest rooms ({} numbered). Missing or merged guest rooms lose their devices, panels and circuits.",
                    gate["stated"], gate["source"]["sheet"].as_str().unwrap_or(""), gate["source"]["text"].as_str().unwrap_or(""), gate["guest_rooms"], gate["numbered"]
                ),
                3,
                vec!["Check the guest-room labels on the architectural plans (a label on furniture, a merged outline)".into()],
                None,
                false,
            );
        }
        progress_line(&format!(
            "  keys: stated {} ({}), guest rooms read {} ({} numbered): {}",
            gate["stated"],
            gate["source"]["sheet"].as_str().unwrap_or(""),
            gate["guest_rooms"],
            gate["numbered"],
            gate["gate"].as_str().unwrap_or("")
        ));
        if let Some(o) = rooms_result.as_object_mut() {
            o.insert("keys".into(), gate);
        }
    }

    // A name whose trace stopped at its reach was not searched farther: its room may be bigger.
    if let Some(n) = rooms_result.get("beyondReachCount").and_then(Value::as_u64).filter(|n| *n > 0) {
        let names: Vec<&str> =
            rooms_result.get("beyondReach").and_then(Value::as_array).into_iter().flatten().filter_map(|r| r["name"].as_str()).take(5).collect();
        job.add_finding(
            StageName::Rooms,
            &format!("{n} room names closed no room within the plan they are on"),
            &format!(
                "The room trace looked across the whole plan each name is on and found no closed outline round {} ({}{}); it searched no farther. Their rooms are not built.",
                if n == 1 { "it" } else { "them" },
                names.join(", "),
                if n as usize > names.len() { ", ..." } else { "" }
            ),
            2,
            vec!["Check the plan's walls round these names (a gap, a wall on another layer), or the sheet's plan area".into()],
            None,
            false,
        );
    }
    Ok(())
}

/// No rooms read: why (no tags, no outlines, the plans not loaded) and the question asked (a step of [`run_rooms`]).
fn rooms_none_read(room_count: usize, job: &mut GuidedJob) -> Result<()> {
    if room_count == 0 {
        // Raise a question rather than silently proceeding. With architectural plans in the set
        // there should be rooms: that is always asked when someone is there to answer. Its
        // default ("no room tags") still builds the walls, slab and MEP, with no rooms, so an
        // unattended job takes it as an assumption and goes on (Q6668).
        let plans = plan_sheets(job, "A");
        let (title, detail, hints): (String, String, Vec<String>) = if plans.is_empty() {
            (
                "Rooms stage found 0 rooms".into(),
                "The rooms reader found no room labels or outlines in the loaded sheets".into(),
                vec!["Check that the loaded sheets contain room tags".into(), "Try rooms.list directly on individual sheets".into()],
            )
        } else {
            (
                format!("Rooms stage found 0 rooms on the architectural plans ({})", plans.join(", ")),
                "No room names were read on these plans; the building is built with its walls, slab and MEP and no rooms, for review".into(),
                zero_rooms_hints(),
            )
        };
        job.add_finding(StageName::Rooms, &title, &detail, 4, hints, None, false);
        let qid = job.next_qid(StageName::Rooms);
        if !plans.is_empty() {
            job.always_ask.insert(qid.clone());
            job.assume_in_auto.insert(qid.clone());
        }
        let q = Question {
            id: qid,
            stage: StageName::Rooms,
            question: if plans.is_empty() {
                "No rooms detected on any sheet. Are there room tags on the plans?".into()
            } else {
                format!("No rooms read on the architectural plans ({}). Are there room tags on them?", plans.join(", "))
            },
            why: "The rooms reader found 0 rooms; the building model needs room boundaries".into(),
            choices: vec!["There should be rooms — re-check".into(), "No room tags on these sheets".into()],
            evidence: zero_evidence(&plans),
            default: Some("No room tags on these sheets".into()),
            answer_schema: Some(json!({"type": "string"})),
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Completeness,
        };
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::Rooms) {
            st.completeness.push(q);
        }
    }
    Ok(())
}

/// A question for each room read whose name or number is unsure, with its crop (a step of [`run_rooms`]).
fn rooms_questions(rooms: &Option<&Vec<Value>>, job: &mut GuidedJob) -> Result<()> {
    if let Some(rooms) = rooms {
        // Check for equipment labels.
        let equipment_patterns = cadaddy_mepfix::wordrules::words("rooms.equipment_label_words");
        for room in rooms.iter().take(MAX_QUESTIONS_PER_STAGE) {
            let name = room.get("name").and_then(Value::as_str).unwrap_or("?");
            let number = room.get("number").and_then(Value::as_str).unwrap_or("");

            let looks_like_equipment = equipment_patterns.iter().any(|p| name.to_uppercase().contains(p));
            if looks_like_equipment {
                let qid = job.next_qid(StageName::Rooms);
                let q = Question {
                    id: qid,
                    stage: StageName::Rooms,
                    question: format!("Room {number} label '{name}' looks like equipment, not a room name — use a different name?"),
                    why: "Label matches an equipment pattern; may not be a room name".into(),
                    choices: vec![format!("Keep '{name}' as room name"), "Use a different name".into(), "Not a room — remove it".into()],
                    evidence: Some(QuestionEvidence {
                        crop_png_path: None,
                        sheet: None,
                        at: room.get("at").and_then(|a| {
                            let arr = a.as_array()?;
                            Some([arr.first()?.as_f64()?, arr.get(1)?.as_f64()?])
                        }),
                        values: Some(json!({"room_name": name, "room_number": number})),
                        handles: Vec::new(),
                        tiled_crops: None,
                        leftovers: Vec::new(),
                    }),
                    default: Some(format!("Keep '{name}' as room name")),
                    answer_schema: None,
                    answer: None,
                    answered_by: None,
                    answered_at: None,
                    kind: QuestionKind::Doubt,
                };
                if let Some(st) = job.stage_mut(StageName::Rooms) {
                    st.questions.push(q);
                }
            }
        }

        // Verify samples: the rooms read with an outline. A tag whose room traces to nothing
        // (0 sq ft) is one finding, never a "name and area right?" sample (Q6582).
        let traced: Vec<Value> = rooms.iter().filter(|r| !untraced_tag(r)).cloned().collect();
        tags_with_no_room(job, &traced);
        for room in rooms.iter().filter(|r| room_sq_ft(r) > 0.0).take(MAX_VERIFY_SAMPLES) {
            let name = room.get("name").and_then(Value::as_str).unwrap_or("?");
            let number = room.get("number").and_then(Value::as_str).unwrap_or("");
            let area = room_sq_ft(room);
            let qid = job.next_qid(StageName::Rooms);
            let q = Question {
                id: qid,
                stage: StageName::Rooms,
                question: format!("Room {number} '{name}': {area:.0} sq ft — name and area right?"),
                why: "Verify sample: spot-checking detected rooms".into(),
                choices: vec!["Correct".into(), "Wrong name".into(), "Wrong area".into(), "Not a room".into()],
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: None,
                    values: Some(json!({"room": name, "number": number, "area_sqft": area})),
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
            if let Some(st) = job.stage_mut(StageName::Rooms) {
                st.verify.push(q);
            }
        }
    }
    Ok(())
}

/// Most other plans read for the names of a level whose floor plans name no room.
pub(super) const MAX_OTHER_PLANS: usize = 16;

/// The rooms of a level whose floor plans ([`room_regions`], `read`) name none, read on the
/// level's other architectural plans (Q6854: the names printed only on an equipment plan, at
/// another scale than the floor plan, beside an enlarged plan and a life safety plan). Each is
/// where its own sheet draws it, so it is marked `other_sheet` (and `other_trade`: as with another
/// trade's tag, nothing reads its place as on its level's plan) and the build puts it onto its
/// level's plan by its sheet's placement ([`anchor_other_trade_rooms`]); a sheet nothing places
/// gives no room. The same name read twice on a level (an enlarged plan of the sheet names its
/// room again) is one room: the build takes the reading it can place. Added to `rooms_result`
/// after the same checks as the floor plans' rooms; how many.
pub(super) fn rooms_on_other_plans(s: &mut Session, job: &GuidedJob, rooms_result: &mut Value, read: &[[f64; 4]]) -> Result<usize> {
    let key = |l: &str| level_name(l).to_ascii_uppercase();
    let named: BTreeSet<String> = rooms_result
        .get("rooms")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| r.get("level").and_then(Value::as_str))
        .map(key)
        .collect();
    let roof = roof_plan_test(job);
    let unnamed = |r: &SheetRegion| {
        let levels = r.all_levels();
        !levels.is_empty() && levels.iter().all(|l| super::printmep::building_level(l) && !named.contains(&key(l)))
    };
    let (sheets, titles): (Vec<[f64; 4]>, Vec<(&str, String)>) = job
        .sheet_regions
        .iter()
        .filter(|r| r.kind == "plan" && r.not_built.is_empty() && !roof(r) && r.discipline.eq_ignore_ascii_case("A") && unnamed(r))
        .map(|r| (r.plan_rect(), (r.number.as_str(), region_title(job, r))))
        .filter(|(r, _)| !read.contains(r))
        .take(MAX_OTHER_PLANS)
        .unzip();
    if sheets.is_empty() {
        return Ok(0);
    }
    // Each sheet's own plan, not the enlarged plans, life safety plans and notes beside it (they
    // name its rooms again, and their notes are no rooms): its biggest plan view, the one whose
    // scale the sheet came in at ([`cadaddy_mepfix::sheet_facts::plan_print_scale`]); the sheet
    // whole when no view of it is found.
    let views = {
        let d = s.doc()?;
        read_sheet_views(d, &sheets)
    };
    let area = |r: &[f64; 4]| (r[2] - r[0]).abs() * (r[3] - r[1]).abs();
    // A code, life safety or key plan names no room (rule data `rooms.no_room_names_plan_title_words`):
    // by the title of the view read, else the sheet's.
    let no_names = |t: &str| cadaddy_mepfix::sheet_reader::title_names(t, cadaddy_mepfix::wordrules::words("rooms.no_room_names_plan_title_words"));
    let (others, read_on): (Vec<[f64; 4]>, Vec<String>) = sheets
        .iter()
        .zip(&views)
        .zip(&titles)
        .filter_map(|((sheet, v), (number, title))| {
            let view = v.iter().filter(|(t, _)| cadaddy_mepfix::sheet_facts::names_a_plan(t)).max_by(|a, b| area(&a.1).total_cmp(&area(&b.1)));
            match view {
                Some((t, _)) if no_names(t) => None,
                Some((t, r)) => Some((*r, format!("{number} {t:?}"))),
                None if no_names(title) => None,
                None => Some((*sheet, format!("{number} (whole)"))),
            }
        })
        .unzip();
    if others.is_empty() {
        return Ok(0);
    }
    // Their names with or without numbers (a small building's plans often number no room): the
    // level's floor plans read none, so no number can be asked of them.
    let mut more = s.execute("rooms.list", &json!({"outline": true, "regions": others, "unnumbered_names": true}))?;
    if let Some(c) = more.get("nameCandidates") {
        let n = |k: &str| c.get(k).and_then(Value::as_u64).unwrap_or(0);
        progress_line(&format!(
            "  room names read on other plans of the levels whose floor plans name none ({}): {} texts, {} outside their plan views, {} kept, dropped {}",
            read_on.join(", "),
            n("texts"),
            n("outside_plan_views"),
            n("kept"),
            c.get("dropped").map(Value::to_string).unwrap_or_default()
        ));
    }
    if let Some(list) = more.get_mut("rooms").and_then(Value::as_array_mut) {
        for room in list.iter_mut() {
            let at = room.get("at").and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?]));
            let Some(region) = at.and_then(|at| job.level_at(at)) else { continue };
            let (level, sheet) = (region.level.clone(), region.number.clone());
            if let Some(o) = room.as_object_mut() {
                o.insert("level".into(), json!(level));
                o.insert("sheet".into(), json!(sheet));
            }
        }
    }
    let _ = rooms_off_the_building(job, &mut more);
    let Some(list) = more.get_mut("rooms").and_then(Value::as_array_mut) else { return Ok(0) };
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let mut seen: BTreeSet<(String, String, String)> = BTreeSet::new();
    let found: Vec<Value> = list
        .drain(..)
        .filter(|r| !finish_tag(r) && !named.contains(&key(&text(r, "level"))) && !text(r, "level").is_empty())
        .filter(|r| !text(r, "name").is_empty() || !text(r, "number").is_empty())
        .map(|mut r| {
            let inside = room_middle(&r);
            if let Some(o) = r.as_object_mut() {
                o.insert("other_sheet".into(), json!(true));
                o.insert("other_trade".into(), json!(true));
                // Where the build takes the room from: the middle of the room its sheet traced
                // (a label's insertion point can stand on the room's wall: a narrow mechanical
                // room's name was refused as on a wall), else its label. Its outline stays its
                // sheet's: nothing reads it on the level's plan.
                if let Some(m) = inside {
                    o.insert("inside".into(), json!(m));
                }
                o.remove("outline");
            }
            r
        })
        .collect();
    let n = found.iter().filter(|r| seen.insert((key(&text(r, "level")), text(r, "number"), text(r, "name")))).count();
    if let Some(list) = rooms_result.get_mut("rooms").and_then(Value::as_array_mut) {
        list.extend(found);
    }
    Ok(n)
}

/// The middle of a room read with its outline (`rooms.list` `outline`): its outline's centroid,
/// when that lies inside it.
pub(super) fn room_middle(r: &Value) -> Option<[f64; 2]> {
    let outline: Vec<cadaddy_geom::Vec2> = r
        .get("outline")?
        .as_array()?
        .iter()
        .filter_map(|p| Some(cadaddy_geom::Vec2::new(p.get(0)?.as_f64()?, p.get(1)?.as_f64()?)))
        .filter(|p| p.is_finite())
        .collect();
    let c = cadaddy_geom::polygon_centroid(&outline).filter(|c| c.is_finite())?;
    (outline.len() >= 3 && cadaddy_geom::point_in_polygon(&outline, c)).then_some([c.x, c.y])
}

/// The floor plan views of a job's set that rooms are read on (`arch_only`: the architectural
/// ones), floor plans first: each level's plan, not its finish or furniture plan, nor a roof
/// plan or a sheet that is not built.
pub(super) fn room_plans(job: &GuidedJob, arch_only: bool) -> Vec<[f64; 4]> {
    let roof = roof_plan_test(job);
    let of: Vec<&SheetRegion> = job
        .sheet_regions
        .iter()
        .filter(|r| r.kind == "plan" && r.not_built.is_empty() && !roof(r) && (!arch_only || r.discipline.eq_ignore_ascii_case("A")))
        .collect();
    floor_plans_first(job, of).into_iter().map(SheetRegion::plan_rect).collect()
}

/// The plan views the rooms stage reads the rooms on, and what they are: the architectural floor
/// plans (other trades' plans show the same rooms again, and phantom ones), any floor plan when
/// the set has no architectural one.
pub(super) fn room_regions(job: &GuidedJob) -> (Vec<[f64; 4]>, &'static str) {
    let arch = room_plans(job, true);
    if !arch.is_empty() {
        (arch, "architectural floor plans")
    } else {
        (room_plans(job, false), "other trades' floor plans (the set has no architectural floor plan)")
    }
}

/// Most plan views read from a saved rooms stage's result (a hostile job file is capped).
pub(super) const MAX_SETTLED_REGIONS: usize = 4096;

/// What the job's rooms stage read, for the stages after it ([`super::perceive::geometry::SettledRooms`]):
/// none before the stage has read the rooms (or while it reads them again), nor when it failed.
pub(super) fn settled_rooms_of(job: &GuidedJob) -> Option<super::perceive::geometry::SettledRooms> {
    let st = job.stage(StageName::Rooms)?;
    if !matches!(st.status, StageStatus::Done | StageStatus::Paused) {
        return None;
    }
    let result = st.result.as_ref()?;
    let rooms = result.get("rooms").and_then(Value::as_array).map(Vec::len)?;
    // The views it read on (a job saved before it recorded them: as it reads them).
    let regions = match result.get("read_regions").and_then(Value::as_array) {
        Some(rs) => rs
            .iter()
            .filter_map(|r| {
                let r = r.as_array()?;
                let v = |i: usize| r.get(i).and_then(Value::as_f64).filter(|x| x.is_finite());
                Some([v(0)?, v(1)?, v(2)?, v(3)?])
            })
            .take(MAX_SETTLED_REGIONS)
            .collect(),
        None if job.sheet_regions.is_empty() => Vec::new(),
        None => room_regions(job).0,
    };
    Some(super::perceive::geometry::SettledRooms { regions, rooms })
}

/// Whether a sheet region is a roof plan of a building with storeys under it: every level it
/// covers is a roof ([`cadaddy_walk3d::levels::DatumKind::Roof`]: `R`, `ROOF`, `LOW ROOF`) and
/// the job's plans give more than one level. A set of one level named so is still a storey
/// (as the build has it, [`super::wallgen::roof_level`]).
pub(super) fn roof_plan_test(job: &GuidedJob) -> impl Fn(&SheetRegion) -> bool + use<> {
    let is_roof = |l: &str| cadaddy_walk3d::levels::canonical_level(l).is_some_and(|(_, k)| k == cadaddy_walk3d::levels::DatumKind::Roof);
    let levels: BTreeSet<String> = job
        .sheet_regions
        .iter()
        .filter(|r| r.kind == "plan" && r.not_built.is_empty())
        .flat_map(SheetRegion::all_levels)
        .map(|l| level_name(&l).to_ascii_uppercase())
        .collect();
    let storeys = levels.len() > 1;
    move |r: &SheetRegion| {
        let all = r.all_levels();
        storeys && !all.is_empty() && all.iter().all(|l| is_roof(l))
    }
}

/// Statements of the key count read at most (every text of a print set is looked at).
pub(super) const MAX_KEY_STATEMENTS: usize = 50;
/// The most keys (guest rooms) a stated count may give.
pub(super) const MAX_KEYS: u32 = 10_000;

/// The number of keys (guest rooms) a text states: "NEW 96 KEY HOTEL", "96-KEY", "96 GUEST
/// ROOMS", "GUEST ROOMS: 96", "TOTAL KEYS 96". A count of keys for a lock or a panel ("PROVIDE
/// 2 KEYS PER LOCK") is none: "n KEY(S)" counts only in a text about the building.
pub(super) fn stated_keys(text: &str) -> Option<u32> {
    let up = text.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let about_building = words.iter().any(|w| cadaddy_mepfix::wordrules::words("keys.building_words").contains(w))
        && !words.iter().any(|w| cadaddy_mepfix::wordrules::words("keys.not_building_words").contains(w));
    let at = |i: usize| words.get(i).copied();
    for (i, w) in words.iter().enumerate() {
        let Some(n) = w.parse::<u32>().ok().filter(|n| (2..=MAX_KEYS).contains(n)) else { continue };
        let (next, next2) = (at(i + 1), at(i + 2));
        let (prev, prev2) = (i.checked_sub(1).and_then(at), i.checked_sub(2).and_then(at));
        let guest_rooms_after =
            matches!(next, Some("GUESTROOM" | "GUESTROOMS")) || (next == Some("GUEST") && matches!(next2, Some("ROOM" | "ROOMS")));
        let guest_rooms_before = prev == Some("GUESTROOMS") || (prev == Some("ROOMS") && prev2 == Some("GUEST"));
        let keys_after = about_building && matches!(next, Some("KEY" | "KEYS"));
        let keys_before = prev == Some("KEYS") && matches!(prev2, Some("TOTAL" | "OF"));
        if guest_rooms_after || guest_rooms_before || keys_after || keys_before {
            return Some(n);
        }
    }
    None
}

/// Whether a room's name names a guest room or dwelling unit (a key): a sleeping room's type
/// ([`sleeping_room`]: QUEEN, KING, SUITE, UNIT…), GUEST only as GUEST ROOM or GUEST SUITE (a
/// GUEST LAUNDRY is none), in a name of a few words (a note naming guest rooms is none).
pub(crate) fn guest_room_name(name: &str) -> bool {
    if name.split_whitespace().count() > MAX_ROOM_NAME_WORDS {
        return false;
    }
    let mut w = type_words(name, None);
    let guest = w.remove("GUEST");
    sleeping_room(&w) || (guest && (w.contains("ROOM") || w.contains("ROOMS"))) || w.contains("GUESTROOM") || w.contains("GUESTROOMS")
}

/// The most words a room's name has (a longer label is a note).
pub(super) const MAX_ROOM_NAME_WORDS: usize = 4;

/// A variant room's panel (`derived`: by the room, its basis) is derived from its type's plan,
/// never drawn for it: its `STATUS` and `BASIS` say so (the provenance mark), its place the basis.
pub(super) fn mark_derived_panels(gear: &mut [cadaddy_walk3d::MepEquipment], derived: &BTreeMap<String, String>) {
    for g in gear {
        if let Some(basis) = g.properties.get("ROOM").and_then(|r| derived.get(r)).cloned() {
            g.properties.insert("STATUS".into(), "derived".into());
            g.properties.insert("BASIS".into(), basis.clone());
            g.sources.insert("position".into(), basis);
        }
    }
}

/// Most units and panels listed by name in the unit-panel check (the rest counted).
pub(super) const MAX_UNIT_PANELS_LISTED: usize = 200;

/// The unit-panel check (Q6351): every guest unit (a room the rooms stage read that
/// [`guest_room_name`] names) has its own panel, one a typical-room plan letters (`gear`: the
/// stamped rooms' panels, `panel_rooms`: each one's room and whether a typical plan stamped it).
/// Per floor the units and their panels; each unit with none and each unit panel in no guest
/// unit; and the key count the documents state against the units read (a unit whose tag no plan
/// reading gave is counted there, not named).
pub(crate) fn unit_panel_check(
    job: &GuidedJob,
    gear: &[cadaddy_walk3d::MepEquipment],
    panel_rooms: &BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)>,
) -> Value {
    let units: Vec<(String, String, String)> = job_rooms(job)
        .iter()
        .enumerate()
        .filter(|(_, (name, _, _, _))| guest_room_name(name))
        .map(|(i, (name, level, _, number))| (stamped_room(name, number, i), level_name(level), name.clone()))
        .collect();
    let unit_rooms: BTreeSet<&str> = units.iter().map(|(r, _, _)| r.as_str()).collect();
    // The unit panels: those a typical-room plan put in a room (its own load center).
    let mut panelled: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for g in gear.iter().filter(|g| g.kind.eq_ignore_ascii_case("panel")) {
        let Some(room) = g.properties.get("ROOM") else { continue };
        if panel_rooms.get(room).is_some_and(|(_, _, typical)| *typical) {
            panelled.entry(room.clone()).or_default().push(g.tag.clone());
        }
    }
    let mut by_level: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (room, level, _) in &units {
        let e = by_level.entry(level.clone()).or_default();
        e.0 += 1;
        e.1 += usize::from(panelled.contains_key(room));
    }
    let missing: Vec<Value> = units
        .iter()
        .filter(|(room, _, _)| !panelled.contains_key(room))
        .map(|(room, level, name)| json!({"room": room, "level": level, "name": name}))
        .collect();
    let stray: Vec<Value> =
        panelled.iter().filter(|(room, _)| !unit_rooms.contains(room.as_str())).map(|(room, tags)| json!({"room": room, "panels": tags})).collect();
    let keys = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("keys"))
        .and_then(|k| k.get("stated"))
        .and_then(Value::as_u64);
    json!({
        "units": units.len(),
        "units_with_panel": units.len() - missing.len(),
        "stated_keys": keys,
        "by_level": by_level.iter().map(|(l, (u, p))| (l.clone(), json!({"units": u, "with_panel": p}))).collect::<serde_json::Map<_, _>>(),
        "units_without_panel": missing.iter().take(MAX_UNIT_PANELS_LISTED).collect::<Vec<_>>(),
        "units_without_panel_count": missing.len(),
        "panels_without_unit": stray.iter().take(MAX_UNIT_PANELS_LISTED).collect::<Vec<_>>(),
        "panels_without_unit_count": stray.len(),
        "rule": "every guest unit the documents show has its own unit panel (the typical unit's panel schedule) and that schedule's breakers",
    })
}

/// The unit-panel check's findings: each guest unit with no panel, each unit panel in no guest
/// unit, and fewer units read than the documents state (one finding each, the rooms listed).
pub(super) fn unit_panel_findings(job: &mut GuidedJob, check: &Value) {
    let n = |k: &str| check.get(k).and_then(Value::as_u64).unwrap_or(0);
    let names = |k: &str| -> String {
        check
            .get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.get("room").and_then(Value::as_str))
            .take(20)
            .collect::<Vec<_>>()
            .join(", ")
    };
    if n("units_without_panel_count") > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} guest unit(s) without a unit panel: {}", n("units_without_panel_count"), names("units_without_panel")),
            "every guest unit gets its unit panel and the panel schedule's breakers; no typical-room plan stamped one into these rooms",
            2,
            vec!["Give the unit's type its typical-room plan, or name the type it is a variant of".into()],
            None,
            false,
        );
    }
    if n("panels_without_unit_count") > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} unit panel(s) in no guest unit: {}", n("panels_without_unit_count"), names("panels_without_unit")),
            "a typical-room plan's panel was stamped into a room not read as a guest unit",
            2,
            vec!["Check the room's name, or leave the panel out".into()],
            None,
            false,
        );
    }
    let units = n("units");
    if let Some(stated) = check.get("stated_keys").and_then(Value::as_u64).filter(|k| *k > units) {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} guest unit(s) the documents count have no unit panel: {stated} keys stated, {units} units read", stated - units),
            "a unit whose room tag the plan reading gave no room has no unit panel or breakers: its room is not in the model",
            2,
            vec!["Close the unit's outline on the plan or read its tag, and run the rooms stage again".into()],
            None,
            false,
        );
    }
}

/// Whether a room named `name` is a guest room varying the typical room type `words`: its type's
/// words are all of the type's and more (`KING CORNER` of `KING`; not `STUDIO` of `KING`, nor an
/// `OFFICE`).
pub(super) fn variant_of(name: &str, words: &BTreeSet<String>) -> bool {
    let mine = type_words(name, None);
    !words.is_empty() && mine.len() > words.len() && words.is_subset(&mine) && guest_room_name(name)
}

/// The keys gate: the count the documents state most often (`stated`: count, sheet, text) against
/// the guest rooms among `rooms` (the rooms stage's: those [`guest_room_name`] names).
/// None when no document states a count.
pub(super) fn keys_gate(stated: &[(u32, String, String)], rooms: &[Value]) -> Option<Value> {
    let mut votes: BTreeMap<u32, usize> = BTreeMap::new();
    for (n, _, _) in stated {
        *votes.entry(*n).or_default() += 1;
    }
    let (&keys, _) = votes.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))?;
    let source = stated.iter().find(|(n, _, _)| *n == keys)?;
    let guest: Vec<&Value> = rooms
        .iter()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true))
        .filter(|r| r.get("name").and_then(Value::as_str).is_some_and(guest_room_name))
        .collect();
    let mut numbers: BTreeSet<(String, String)> = BTreeSet::new();
    for r in &guest {
        if let Some(n) = r.get("number").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
            numbers.insert((r.get("level").and_then(Value::as_str).unwrap_or("").to_string(), n.to_string()));
        }
    }
    let numbered = numbers.len();
    let pass = numbered == keys as usize && guest.len() == keys as usize;
    Some(json!({
        "stated": keys,
        "source": {"sheet": source.1, "text": source.2},
        "other_counts": votes.keys().filter(|n| **n != keys).collect::<Vec<_>>(),
        "guest_rooms": guest.len(),
        "numbered": numbered,
        "unnumbered": guest.iter().filter(|r| r.get("number").and_then(Value::as_str).is_none_or(|n| n.trim().is_empty())).count(),
        "gate": if pass { "pass" } else { "fail" },
    }))
}

/// Take out what was read as rooms but is not the building's (MUST 1-3): labels in a sheet's
/// title block or border (firm names, addresses, review stamps), rooms read on a site, civil or
/// level-less sheet, the other disciplines' unnumbered labels on a level the architectural plan
/// shows (legends, notes), and labels no room is named (notes, dates, view titles). How many
/// went, by why.
pub(super) fn rooms_off_the_building(job: &GuidedJob, rooms_result: &mut Value) -> Value {
    let Some(list) = rooms_result.get_mut("rooms").and_then(Value::as_array_mut) else { return json!({}) };
    let a_levels: Vec<String> = job
        .sheet_regions
        .iter()
        .filter(|r| r.discipline == "A" && r.kind == "plan" && r.not_built.is_empty())
        .map(|r| r.level.trim().to_ascii_uppercase())
        .collect();
    let (mut sheet_furniture, mut site, mut other_discipline, mut not_a_name) = (0usize, 0usize, 0usize, 0usize);
    list.retain(|room| {
        let at = room.get("at").and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?]));
        let name = room.get("name").and_then(Value::as_str).unwrap_or("");
        if !name.trim().is_empty() && (!super::autospec::room_like_name(name) || !legible_room_name(name)) {
            not_a_name += 1;
            return false;
        }
        let Some(region) = at.and_then(|at| job.level_at(at)) else { return true };
        if at.is_some_and(|at| !region.in_area(at)) {
            sheet_furniture += 1;
            return false;
        }
        if !region.not_built.is_empty() {
            site += 1;
            return false;
        }
        // Another discipline's copy of a level the architectural plan shows: only a numbered
        // room (the copy of one the architectural reading missed; one per number is kept
        // below), never its legends and notes.
        let numbered = room.get("number").and_then(Value::as_str).is_some_and(|n| n.chars().any(|c| c.is_ascii_digit()));
        if region.discipline != "A" && !numbered && a_levels.contains(&region.level.trim().to_ascii_uppercase()) {
            other_discipline += 1;
            return false;
        }
        true
    });
    json!({"title_block_or_border": sheet_furniture, "site_or_no_level": site, "other_discipline": other_discipline, "not_a_room_name": not_a_name})
}

/// Whether a room name reads as words: a run of three letters (`LOBBY`, `IDF`, `CORR`) or a
/// two-letter code (`WC`, `CL`). Text read from a print in a font the reader can't map comes out
/// as `-4--P- -I--Y-`, `Xb` or `D D`, and a dimension string as `22 40 OO`. The rule every room
/// reader shares ([`super::perceive::geometry::legible_name`]).
pub(super) fn legible_room_name(name: &str) -> bool {
    super::perceive::geometry::legible_name(name)
}

/// The rule key of a room answer: `room:<number>|<name>`, upper case.
pub(super) fn room_key(number: &str, name: &str) -> String {
    format!("room:{}|{}", number.trim().to_ascii_uppercase(), name.trim().to_ascii_uppercase())
}

/// The answers given about rooms ("not a room", a new name): rooms removed and renamed.
pub(super) fn apply_room_answers(job: &GuidedJob, rooms_result: &mut Value) -> (usize, usize) {
    let rules: BTreeMap<&str, &str> = job.rules.iter().filter(|r| r.key.starts_with("room:")).map(|r| (r.key.as_str(), r.value.as_str())).collect();
    if rules.is_empty() {
        return (0, 0);
    }
    let Some(list) = rooms_result.get_mut("rooms").and_then(Value::as_array_mut) else { return (0, 0) };
    let key = |r: &Value| room_key(r.get("number").and_then(Value::as_str).unwrap_or(""), r.get("name").and_then(Value::as_str).unwrap_or(""));
    // A room said not to be one (`room:<number>|<name>`) goes under any name its number reads,
    // and as the same name with no number (the model's copy of it: a corridor built from the
    // circulation came back after "Not a room").
    let gone: Vec<(String, String)> = rules
        .iter()
        .filter(|(_, v)| **v == "remove")
        .filter_map(|(k, _)| k.strip_prefix("room:")?.split_once('|').map(|(n, m)| (n.to_string(), m.to_string())))
        .collect();
    let removed_room = |r: &Value| {
        let up = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
        let (number, name) = (up("number"), up("name"));
        rules.get(key(r).as_str()) == Some(&"remove")
            || gone.iter().any(|(n, m)| (!n.is_empty() && *n == number) || (number.is_empty() && !m.is_empty() && *m == name))
    };
    let before = list.len();
    list.retain(|r| !removed_room(r));
    let removed = before - list.len();
    let mut renamed = 0;
    for r in list.iter_mut() {
        if let Some(name) = rules.get(key(r).as_str()).and_then(|v| v.strip_prefix("name:"))
            && let Some(o) = r.as_object_mut()
        {
            o.insert("name".into(), json!(name));
            renamed += 1;
        }
    }
    (removed, renamed)
}

/// One room per number and level: the electrical, mechanical and plumbing plans tag the same
/// rooms as the architectural plan of their level, so a numbered room read on several sheets of
/// one level is one room (the architectural sheet's reading, else the first). Rooms with no
/// number or no level are kept as read. How many copies were dropped.
pub(super) fn one_room_per_number(job: &GuidedJob, rooms_result: &mut Value) -> usize {
    let Some(list) = rooms_result.get_mut("rooms").and_then(Value::as_array_mut) else { return 0 };
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).map(|v| v.trim().to_ascii_uppercase()).unwrap_or_default();
    let architectural = |r: &Value| {
        let sheet = text(r, "sheet");
        job.sheet_regions.iter().any(|g| g.number.eq_ignore_ascii_case(&sheet) && g.discipline == "A")
    };
    // The reading kept for each (level, number): its index in the list.
    let mut best: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (i, r) in list.iter().enumerate() {
        let (level, number) = (text(r, "level"), text(r, "number"));
        if level.is_empty() || number.is_empty() {
            continue;
        }
        match best.get(&(level.clone(), number.clone())).copied() {
            Some(j) if !architectural(r) || list.get(j).is_some_and(architectural) => {}
            _ => {
                best.insert((level, number), i);
            }
        }
    }
    let before = list.len();
    let mut i = 0;
    list.retain(|r| {
        let keep = {
            let (level, number) = (text(r, "level"), text(r, "number"));
            level.is_empty() || number.is_empty() || best.get(&(level, number)) == Some(&i)
        };
        i += 1;
        keep
    });
    before - list.len()
}

/// The rooms only the other disciplines' plans tag (rooms stage `other_trade`): each spec room
/// of such a number gets its tag's place on its level's architectural plan (`at`), so the build
/// traces the room there, and the tag's name when it reads as one (a unit type). A name read on
/// another architectural plan of a level whose floor plans name no room (`other_sheet`, Q6854)
/// anchors the spec room of that name with no number, the first of its readings that is placed.
/// A door's tag is no room's. How many were anchored.
pub(super) fn anchor_other_trade_rooms(
    s: &mut Session,
    job: &GuidedJob,
    place: &dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
) -> Result<usize> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(0) };
    let extras: Vec<(String, String, [f64; 2], String)> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) == Some(true))
        .filter_map(|r| {
            // Another trade's tag by its number; a name read on another architectural plan of its
            // level (`other_sheet`, Q6854) by its name when it has none.
            let n = match r.get("number").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
                Some(n) => n.to_string(),
                None if r.get("other_sheet").and_then(Value::as_bool) == Some(true) => String::new(),
                None => return None,
            };
            let name = r.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            // (Read on another plan of its level: the middle of its room there, when known.)
            let at = r.get("inside").filter(|_| n.is_empty()).or_else(|| r.get("at"))?;
            let at = [at.get(0)?.as_f64()?, at.get(1)?.as_f64()?];
            Some((n, name, at, r.get("level").and_then(Value::as_str).unwrap_or("").to_string()))
        })
        .collect();
    let mut anchored = 0;
    for (number, name, at, level) in extras {
        if name.to_ascii_uppercase().contains("DOOR") || (number.is_empty() && name.is_empty()) {
            continue;
        }
        let Some(m) = place(at, &level) else { continue };
        let this = |r: &cadaddy_walk3d::SpecRoom| {
            let numbered = r.number.as_deref().map(str::trim).filter(|n| !n.is_empty());
            if number.is_empty() {
                numbered.is_none() && r.name.trim().eq_ignore_ascii_case(&name)
            } else {
                numbered.is_some_and(|n| n.eq_ignore_ascii_case(&number))
            }
        };
        let Some(r) = sp.rooms.iter_mut().find(|r| r.at.is_none() && this(r)) else {
            continue;
        };
        r.at = Some(m.apply(at));
        if r.name.trim().is_empty() && legible_room_name(&name) && super::perceive::geometry::room_name_score(&name) > 0 {
            r.name = name;
        }
        anchored += 1;
    }
    if anchored > 0 {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(anchored)
}

/// The numbers the other disciplines' plans gave rooms the architectural plans left unnumbered
/// (rooms stage `other_trade`): each put onto its level's plan, then onto the stacked building,
/// numbers the unnumbered room element there. How many were numbered.
pub(super) fn number_rooms_from_other_trades(
    s: &mut Session,
    job: &GuidedJob,
    place: &dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
) -> Result<(usize, BTreeMap<String, usize>)> {
    let mut missed: BTreeMap<String, usize> = BTreeMap::new();
    let extras: Vec<(String, [f64; 2], String)> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) == Some(true))
        .filter_map(|r| {
            let n = r.get("number").and_then(Value::as_str)?.trim().to_string();
            let at = [r.get("at")?.get(0)?.as_f64()?, r.get("at")?.get(1)?.as_f64()?];
            Some((n, at, r.get("level").and_then(Value::as_str).unwrap_or("").to_string()))
        })
        .collect();
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok((0, missed)) };
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // Each level's plan corner; the stack moved each level's model by the lowest's minus its own.
    let corner = |l: &cadaddy_walk3d::Level| l.region.map(|r| cadaddy_geom::Vec2::new(r[0].min(r[2]), r[1].min(r[3])));
    let lowest = sp.levels.iter().filter(|l| corner(l).is_some()).min_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft)).and_then(corner);
    let mut rooms = super::bspec::room_elements(s.doc()?);
    // And the architectural plans' own numbers no room took: a number printed by a label the trace
    // couldn't start from (an elevator's, under its ELEV. on the shaft's wall). Not a callout's
    // sheet number, nor one a room of the level has.
    let mut extras = extras;
    extras.extend(stray_plan_numbers(s.doc()?, job, &rooms));
    if extras.is_empty() {
        return Ok((0, missed));
    }
    let mut numbered = 0;
    for (number, at, level) in extras {
        let Some(m) = place(at, &level) else {
            *missed.entry(format!("{level}: not placeable")).or_default() += 1;
            continue;
        };
        let q = m.apply(at);
        let Some(lv) = sp.levels.iter().find(|l| !key(&l.name).is_empty() && key(&l.name) == key(&level)) else {
            *missed.entry(format!("{level}: no such level")).or_default() += 1;
            continue;
        };
        let off = match (lowest, corner(lv)) {
            (Some(a), Some(b)) if sp.stack => a - b,
            _ => cadaddy_geom::Vec2::new(0.0, 0.0),
        };
        let q = cadaddy_geom::Vec2::new(q[0], q[1]) + off;
        // In the room, or (a tag by the room's door, in the corridor) the nearest unnumbered room
        // of the level within 6 feet, when the point is in no room.
        let here = |r: &super::bspec::RoomElement| key(&r.level) == key(&level) && r.outline.len() >= 3;
        let inside = rooms.iter().position(|r| here(r) && cadaddy_geom::point_in_polygon(&r.outline, q));
        let near = || {
            rooms
                .iter()
                .enumerate()
                .filter(|(_, r)| r.number.is_none() && here(r))
                .map(|(i, r)| (i, edge_distance(&r.outline, q)))
                .filter(|(_, d)| *d <= 6.0 * upf)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        };
        let pick = match inside {
            Some(i) if rooms[i].number.is_none() => Some(i),
            Some(_) => None,
            None => near(),
        };
        if number_taken(&rooms, &level, &number) {
            *missed.entry(format!("{level}: number already on the level")).or_default() += 1;
            continue;
        }
        let Some(room) = pick.and_then(|i| rooms.get_mut(i)) else {
            // Already numbered there (its own label), or between rooms.
            let numbered_here = rooms
                .iter()
                .any(|r| r.number.is_some() && key(&r.level) == key(&level) && r.outline.len() >= 3 && cadaddy_geom::point_in_polygon(&r.outline, q));
            // How far the nearest unnumbered room of the level was (whole feet).
            let nearest = rooms
                .iter()
                .filter(|r| r.number.is_none() && key(&r.level) == key(&level) && r.outline.len() >= 3)
                .map(|r| edge_distance(&r.outline, q))
                .fold(f64::INFINITY, f64::min)
                / upf;
            let why = if numbered_here {
                "room already numbered".to_string()
            } else if nearest.is_finite() {
                format!("in no room (an unnumbered one {nearest:.0} ft away)")
            } else {
                "in no room (none unnumbered)".to_string()
            };
            *missed.entry(format!("{level}: {why}")).or_default() += 1;
            continue;
        };
        room.number = Some(number.clone());
        let h = room.handle;
        let lk = key(&room.level);
        s.doc_mut()?.modify_entity(h, |e| {
            let mut x = e.common.xdata.to_vec();
            x.push(cadaddy_doc::RawTag { code: 1000, value: format!("number:{number}") });
            e.common.xdata = x.into();
        })?;
        // The number is that room's: a room of the level known by the number alone ("Room 302",
        // traced from the same label) is the same room again.
        let bare = |r: &super::bspec::RoomElement| {
            r.handle != h
                && key(&r.level) == lk
                && r.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(number.trim()))
                && (r.name.trim().eq_ignore_ascii_case("Room") || r.name.trim().eq_ignore_ascii_case(&format!("Room {}", number.trim())))
        };
        let gone: Vec<cadaddy_doc::Handle> = rooms.iter().filter(|r| bare(r)).map(|r| r.handle).collect();
        for g in &gone {
            s.doc_mut()?.remove_entity(*g);
        }
        rooms.retain(|r| !gone.contains(&r.handle));
        numbered += 1;
    }
    Ok((numbered, missed))
}

/// The rooms the other trades' sheets name (Q6180, [`super::traderooms::name_rooms`]): the trades'
/// floor plans of each level and every sheet's enlarged trade room views, put on the model's
/// rooms. A progress line, and a finding each for the rooms the trade names otherwise than the
/// architectural plans (both names kept) and for the names no room takes. The step's result.
pub(super) fn name_rooms_from_other_trades(
    s: &mut Session,
    job: &mut GuidedJob,
    place: &dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
) -> Result<Value> {
    let sheets: Vec<super::traderooms::TradeSheet> = job
        .sheet_regions
        .iter()
        .map(|r| super::traderooms::TradeSheet {
            number: r.number.clone(),
            discipline: r.discipline.clone(),
            // A floor plan of a level (a site sheet or one of no level gives its rooms no level).
            level: if matches!(r.kind.as_str(), "plan" | "enlarged_plan") && r.not_built.is_empty() { r.level.clone() } else { String::new() },
            rect: r.rect,
            plan: r.plan_rect(),
        })
        .collect();
    let out = super::traderooms::name_rooms(s, &sheets, place)?;
    let n = |k: &str| out.get(k).and_then(Value::as_u64).unwrap_or(0);
    progress_line(&format!(
        "  rooms named from other trades' sheets: {} named, {} added, {} agree, {} named otherwise (both kept), {} unplaced; other room labels: {} in rooms the architectural plans named (their name kept), {} in no room; functions {}",
        n("named"),
        n("added"),
        n("agrees"),
        n("conflicts"),
        n("unplaced"),
        n("kept_architectural"),
        n("unmatched"),
        out.get("functions").cloned().unwrap_or(json!({}))
    ));
    let listed: Vec<&Value> = out.get("rooms").and_then(Value::as_array).into_iter().flatten().collect();
    let line = |v: &Value| {
        let f = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let room = match (f("room"), v.get("number").and_then(Value::as_str)) {
            (r, _) if !r.is_empty() => format!("{} room {r}", f("level")),
            (_, Some(num)) => format!("room {num}"),
            _ => f("level"),
        };
        let why = f("why");
        format!("{room}: {} names it {}{}", f("source"), f("name"), if why.is_empty() { String::new() } else { format!(" ({why})") })
    };
    let conflicts: Vec<String> = listed.iter().filter(|v| v.get("how").and_then(Value::as_str) == Some("conflict")).map(|v| line(v)).collect();
    if !conflicts.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Rooms another trade names otherwise than the architectural plans",
            &format!(
                "{} room(s) keep the architectural name with the other trade's beside it (never overwritten): {}",
                conflicts.len(),
                conflicts.iter().take(12).cloned().collect::<Vec<_>>().join("; ")
            ),
            2,
            vec!["Confirm each room's name (and its use) with the architect; the trade's name is the room's other_name".into()],
            None,
            false,
        );
    }
    let unplaced: Vec<String> = listed.iter().filter(|v| v.get("how").and_then(Value::as_str) == Some("unplaced")).map(|v| line(v)).collect();
    if !unplaced.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Room names on other trades' sheets no room takes",
            &format!("{} name(s) were not placed in any room: {}", unplaced.len(), unplaced.iter().take(12).cloned().collect::<Vec<_>>().join("; ")),
            2,
            vec!["Check where the trade's sheet puts each room on the architectural plan".into()],
            None,
            false,
        );
    }
    Ok(out)
}

/// Whether a room of the level (digits of its name) already has the number: one number per level
/// (the other piece of a corridor walls cut in two doesn't take it again). A "Room NNN" traced
/// from the same label doesn't count: it is the room the number goes to, again.
/// The room numbers printed on each level's architectural plan that no room of the level has:
/// (number, where, level), each once.
pub(super) fn stray_plan_numbers(d: &cadaddy_doc::Drawing, job: &GuidedJob, rooms: &[super::bspec::RoomElement]) -> Vec<(String, [f64; 2], String)> {
    let sheets: BTreeSet<String> = job.sheet_regions.iter().map(|r| sheet_key(&r.number)).collect();
    let plans: Vec<&SheetRegion> = job
        .sheet_regions
        .iter()
        .filter(|r| r.discipline.eq_ignore_ascii_case("A") && r.kind == "plan" && r.not_built.is_empty() && !r.level.is_empty())
        .collect();
    let plans: Vec<([f64; 4], String)> = floor_plans_first(job, plans).into_iter().map(|r| (r.plan_rect(), r.level.clone())).collect();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut out = Vec::new();
    if plans.is_empty() {
        return out;
    }
    // A dimension string's plain figure (`2160` beside `3'-0"`) numbers no room (Q6298).
    let texts: Vec<_> =
        d.model.iter().take(4_000_000).filter(|e| matches!(e.kind, cadaddy_doc::EntityKind::Text(_) | cadaddy_doc::EntityKind::MText(_))).collect();
    let dims = super::perceive::geometry::dimension_figures(&texts);
    for e in d.model.iter().take(4_000_000) {
        let cadaddy_doc::EntityKind::Text(t) = &e.kind else { continue };
        let v = t.value.trim();
        if !super::perceive::geometry::room_number(v) || sheets.contains(&v.to_ascii_uppercase()) || dims.contains(&e.handle) {
            continue;
        }
        let p = t.insert.xy();
        let Some((_, level)) = plans.iter().find(|(r, _)| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3]) else { continue };
        if number_taken(rooms, level, v) || !seen.insert((level.clone(), v.to_ascii_uppercase())) {
            continue;
        }
        out.push((v.to_string(), [p.x, p.y], level.clone()));
        if out.len() >= MAX_STAMPED {
            break;
        }
    }
    out
}

pub(super) fn number_taken(rooms: &[super::bspec::RoomElement], level: &str, number: &str) -> bool {
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let number = number.trim();
    rooms.iter().any(|r| {
        key(&r.level) == key(level)
            && r.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(number))
            && !(r.name.trim().eq_ignore_ascii_case("Room") || r.name.trim().eq_ignore_ascii_case(&format!("Room {number}")))
    })
}

/// How much of a level view's linework (its plan's background and its trade's own lines) must lie on
/// the level's architectural plan, both ways (F1), for the view to be laid there.
pub(super) const LEVEL_VIEW_F1: f64 = 0.5;

/// A typical-room plan's room type, as the words its title and a room's type name share: QUEEN
/// is Q, ACC./ACCESSIBLE is ADA, SINGLE is dropped (a QUEEN room is the single one), the rest
/// kept for a room name and, for a title, only the words some room type uses, and the words that
/// mark a unit accessible ([`variant_marks`]) whether a type uses them or not: the plan of an
/// accessible unit is never the plain type's plan (Q6721), even where the job's rooms don't say
/// which of them are the accessible ones.
pub(super) fn type_words(text: &str, vocabulary: Option<&BTreeSet<String>>) -> BTreeSet<String> {
    let upper = text.to_ascii_uppercase().replace("ACC.", "ADA ");
    upper
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(type_alias)
        .filter(|w| !cadaddy_mepfix::wordrules::words("units.dropped_type_words").contains(&w.as_str()))
        .filter(|w| vocabulary.is_none_or(|v| v.contains(w)) || variant_marks().contains(w))
        .collect()
}

/// A room type's word as [`type_words`] writes it (QUEEN as Q, ACCESSIBLE as ADA: rules data).
pub(super) fn type_alias(w: &str) -> String {
    cadaddy_mepfix::wordrules::pair_value("units.type_word_aliases", w).unwrap_or(w).to_string()
}

/// The single words that mark a room or unit accessible (the reach rule's room words, `ADA`,
/// `ACCESSIBLE`, `HANDICAP`…, as [`type_words`] writes them): a unit type with one of them is a
/// variant of the type without it, laid from its own plan.
pub(super) fn variant_marks() -> &'static BTreeSet<String> {
    static MARKS: std::sync::OnceLock<BTreeSet<String>> = std::sync::OnceLock::new();
    MARKS.get_or_init(|| {
        super::reach::Rule::load()
            .room_words
            .iter()
            .take(64)
            .map(|w| w.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect::<Vec<_>>())
            .filter_map(|t| match t[..] {
                [one] => Some(type_alias(&one.to_ascii_uppercase())),
                _ => None,
            })
            .collect()
    })
}

/// The first of the rooms `on` (places in `rooms`) that `hit` takes.
pub(super) fn rooms_get(rooms: &[JobRoom], on: &[usize], hit: impl Fn(usize, &JobRoom) -> bool) -> Option<usize> {
    on.iter().copied().find(|i| rooms.get(*i).is_some_and(|r| hit(*i, r)))
}

/// A fixture tag written plain: its letters and digits, upper case (`wc-1`, `WC 1` are `WC1`).
pub(super) fn plain_tag(tag: &str) -> String {
    tag.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

/// The pieces of a polyline inside a region (`inside`) that hold one of its ends, cut where it
/// leaves: the part of a branch that ends in a room, not a main passing by (both ends outside).
/// Each with the index of its first segment in `points`; all of it when it never leaves.
pub(super) fn end_pieces(points: &[[f64; 2]], inside: &dyn Fn(&[f64; 2]) -> bool) -> Vec<(usize, Vec<[f64; 2]>)> {
    if points.len() < 2 {
        return Vec::new();
    }
    // The last point of `a`→`b` still inside (`a` inside, `b` not).
    let cut = |a: [f64; 2], b: [f64; 2]| {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..12 {
            let m = (lo + hi) / 2.0;
            if inside(&[a[0] + (b[0] - a[0]) * m, a[1] + (b[1] - a[1]) * m]) {
                lo = m;
            } else {
                hi = m;
            }
        }
        [a[0] + (b[0] - a[0]) * lo, a[1] + (b[1] - a[1]) * lo]
    };
    // From the start: the points inside, then the cut where it leaves.
    let from = |pts: &[[f64; 2]]| -> Option<Vec<[f64; 2]>> {
        let first = *pts.first()?;
        if !inside(&first) {
            return None;
        }
        let mut out = vec![first];
        for w in pts.windows(2) {
            let [a, b] = w else { continue };
            if inside(b) {
                out.push(*b);
            } else {
                out.push(cut(*a, *b));
                break;
            }
        }
        Some(out)
    };
    let mut out = Vec::new();
    if let Some(head) = from(points) {
        if head.len() == points.len() && points.last().is_some_and(inside) {
            return vec![(0, points.to_vec())];
        }
        out.push((0, head));
    }
    let back: Vec<[f64; 2]> = points.iter().rev().copied().collect();
    if let Some(mut tail) = from(&back) {
        tail.reverse();
        out.push((points.len() - tail.len(), tail));
    }
    out
}

/// A pipe within this of its room's box (feet) is the room's: in its walls.
pub(super) const ROOM_PIPE_MARGIN_FT: f64 = 1.5;
/// A room already has a system's pipe when this much of it (feet) lies inside the room, a foot in
/// from its walls (not a neighbour's pipe in the wall they share).
pub(super) const ROOM_HAS_PIPE_FT: f64 = 3.0;
/// A copy lying along pipe of its system already there over this share of its length is that
/// pipe, not a second one.
pub(super) const ROOM_PIPE_DRAWN_SHARE: f64 = 0.6;
/// Two rooms are the same size when each side is within this share of the other's.
pub(super) const ROOM_SIZE_SHARE: f64 = 0.2;

/// Each level's building outline (its walls' extent, else its plan region), for gear whose
/// schedule names no room the model has ([`super::gearbuild::RoomBox::building`]).
pub(super) fn building_outlines(d: &cadaddy_doc::Drawing, sp: &cadaddy_walk3d::BuildingSpec) -> Vec<super::gearbuild::RoomBox> {
    use cadaddy_geom::Vec2;
    let mut ext: BTreeMap<String, ([f64; 4], Vec2)> = BTreeMap::new();
    for e in d.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("wall")) {
        let (Some(level), Some((lo, hi))) = (super::bspec::made_level(e), super::fieldview::mesh_box(e)) else { continue };
        if ![lo[0], lo[1], hi[0], hi[1]].iter().all(|v| v.is_finite()) {
            continue;
        }
        let x = ext
            .entry(level.to_ascii_lowercase())
            .or_insert(([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], super::bspec::stacked_by(e)));
        x.0 = [x.0[0].min(lo[0]), x.0[1].min(lo[1]), x.0[2].max(hi[0]), x.0[3].max(hi[1])];
    }
    let mut out = Vec::new();
    for l in &sp.levels {
        let (b, offset) = match ext.get(&l.name.to_ascii_lowercase()) {
            Some((b, off)) => (*b, *off),
            None => match l.region {
                Some(r) => ([r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3])], Vec2::ZERO),
                None => continue,
            },
        };
        if !(b[2] > b[0] && b[3] > b[1]) {
            continue;
        }
        out.push(super::gearbuild::RoomBox {
            level: l.name.clone(),
            outline: vec![Vec2::new(b[0], b[1]), Vec2::new(b[2], b[1]), Vec2::new(b[2], b[3]), Vec2::new(b[0], b[3])],
            offset,
            building: true,
            ..super::gearbuild::RoomBox::default()
        });
    }
    out
}

/// A room of the rooms stage with its outline: name, level, outline, number.
pub(super) type JobRoom = (String, String, Vec<cadaddy_geom::Vec2>, String);

/// The rooms stage's rooms with outlines (not the ones traced from other trades' tags).
pub(super) fn job_rooms(job: &GuidedJob) -> Vec<JobRoom> {
    let mut rooms: Vec<JobRoom> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true))
        .filter_map(|r| {
            let name = r.get("name").and_then(Value::as_str)?.trim().to_string();
            let level = r.get("level").and_then(Value::as_str).unwrap_or("").to_string();
            let outline: Vec<cadaddy_geom::Vec2> = r
                .get("outline")?
                .as_array()?
                .iter()
                .filter_map(|q| Some(cadaddy_geom::Vec2::new(q.get(0)?.as_f64()?, q.get(1)?.as_f64()?)))
                .collect();
            let number = r.get("number").and_then(Value::as_str).unwrap_or("").trim().to_string();
            (outline.len() >= 3 && !name.is_empty()).then_some((name, level, outline, number))
        })
        .collect();
    // A trace that leaked through a wall into its neighbour, cut back.
    trim_swallowed(&mut rooms);
    rooms
}

/// How far (sheet units in feet times this) a room's box may stick out of one it is inside.
pub(super) const SWALLOW_TOL_FT: f64 = 1.0;

/// A room whose traced outline leaked through a wall into its neighbour (unit 328's trace took
/// 326 in as well): where a smaller room of its level lies inside its box, spanning the box's
/// whole depth at one end, that end is cut off (its outline clipped to what is left).
pub(super) fn trim_swallowed(rooms: &mut [JobRoom]) {
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    // Sheet units per foot: the rooms' outlines are in the plan's units (inches on these sets).
    let tol = SWALLOW_TOL_FT * 12.0;
    let area = |b: &[f64; 4]| (b[2] - b[0]) * (b[3] - b[1]);
    for i in 0..rooms.len().min(MAX_STAMPED) {
        let Some(mut a) = boxes.get(i).copied() else { continue };
        let level = rooms.get(i).map(|r| r.1.clone()).unwrap_or_default();
        let mut cut = false;
        for (j, b) in boxes.iter().enumerate() {
            if j == i || rooms.get(j).is_none_or(|r| r.1 != level) || area(b) >= area(&a) * 0.9 {
                continue;
            }
            let inside = b[0] >= a[0] - tol && b[2] <= a[2] + tol && b[1] >= a[1] - tol && b[3] <= a[3] + tol;
            let full_y = b[1] <= a[1] + tol && b[3] >= a[3] - tol;
            let full_x = b[0] <= a[0] + tol && b[2] >= a[2] - tol;
            // Or one reaching in from a side, as deep as the room (a neighbour the trace took
            // half of: 232's took 230's bath side).
            let side = (full_y && ((b[0] < a[0] - tol && b[2] > a[0] + tol) || (b[2] > a[2] + tol && b[0] < a[2] - tol)))
                || (full_x && ((b[1] < a[1] - tol && b[3] > a[1] + tol) || (b[3] > a[3] + tol && b[1] < a[3] - tol)));
            if !inside && !side {
                continue;
            }
            if full_y && b[0] <= a[0] + tol && b[2] < a[2] - tol {
                a[0] = b[2];
                cut = true;
            } else if full_y && b[2] >= a[2] - tol && b[0] > a[0] + tol {
                a[2] = b[0];
                cut = true;
            } else if full_x && b[1] <= a[1] + tol && b[3] < a[3] - tol {
                a[1] = b[3];
                cut = true;
            } else if full_x && b[3] >= a[3] - tol && b[1] > a[1] + tol {
                a[3] = b[1];
                cut = true;
            }
        }
        if cut && let Some(r) = rooms.get_mut(i) {
            let clipped = clip_to_box(&r.2, a);
            if clipped.len() >= 3 {
                r.2 = clipped;
            }
        }
    }
}

/// `poly` clipped to the box `b` (`[x0, y0, x1, y1]`).
pub(super) fn clip_to_box(poly: &[cadaddy_geom::Vec2], b: [f64; 4]) -> Vec<cadaddy_geom::Vec2> {
    let mut out: Vec<cadaddy_geom::Vec2> = poly.to_vec();
    // Each side: inside test and the crossing on the side's line.
    for side in 0..4 {
        let inside = |p: &cadaddy_geom::Vec2| match side {
            0 => p.x >= b[0],
            1 => p.x <= b[2],
            2 => p.y >= b[1],
            _ => p.y <= b[3],
        };
        let cross = |p: cadaddy_geom::Vec2, q: cadaddy_geom::Vec2| {
            let t = match side {
                0 => (b[0] - p.x) / (q.x - p.x),
                1 => (b[2] - p.x) / (q.x - p.x),
                2 => (b[1] - p.y) / (q.y - p.y),
                _ => (b[3] - p.y) / (q.y - p.y),
            };
            p + (q - p) * if t.is_finite() { t } else { 0.0 }
        };
        let input = std::mem::take(&mut out);
        let n = input.len();
        for k in 0..n {
            let (Some(&p), Some(&q)) = (input.get(k), input.get((k + 1) % n)) else { continue };
            match (inside(&p), inside(&q)) {
                (true, true) => out.push(q),
                (true, false) => out.push(cross(p, q)),
                (false, true) => {
                    out.push(cross(p, q));
                    out.push(q);
                }
                (false, false) => {}
            }
        }
    }
    out
}

/// The room types (the words of a name several rooms carry) and every word they use.
/// The job's room types (the words of a name several rooms carry) and their words.
pub(super) type RoomTypes = (BTreeSet<BTreeSet<String>>, BTreeSet<String>);

pub(super) fn room_types(rooms: &[JobRoom]) -> RoomTypes {
    room_types_of(rooms.iter().map(|r| r.0.as_str()))
}

/// [`room_types`] of the rooms' names: a name several rooms carry is a type, and so is an
/// accessible unit of a type even where it is the only one of its kind (one accessible king
/// among the kings): its name is the type's words and a word marking it accessible
/// ([`variant_marks`]), a type of its own laid from its own plan, never the plain type's (Q6721).
pub(super) fn room_types_of<'a>(names: impl Iterator<Item = &'a str>) -> RoomTypes {
    let mut count: BTreeMap<BTreeSet<String>, usize> = BTreeMap::new();
    for name in names {
        *count.entry(type_words(name, None)).or_default() += 1;
    }
    let mut types: BTreeSet<BTreeSet<String>> = count.iter().filter(|(k, n)| **n > 1 && !k.is_empty()).map(|(k, _)| k.clone()).collect();
    let variants: Vec<BTreeSet<String>> = count
        .keys()
        .filter(|k| {
            let plain: BTreeSet<String> = k.iter().filter(|w| !variant_marks().contains(*w)).cloned().collect();
            plain.len() < k.len() && !plain.is_empty() && types.contains(&plain)
        })
        .cloned()
        .collect();
    types.extend(variants);
    let vocabulary: BTreeSet<String> = types.iter().flatten().cloned().collect();
    (types, vocabulary)
}

/// A sheet number without its view (`E-6/2` is on `E-6`), upper case.
pub(super) fn sheet_key(n: &str) -> String {
    n.split('/').next().unwrap_or(n).trim().to_ascii_uppercase()
}

/// The plan views on a sheet that show rooms, not a floor: the typical-room views (title, region,
/// the room type's words) and the views of one room or of the rooms its title lists (title,
/// region, the room's index in `rooms`: one entry a room). A title naming its own rooms is theirs
/// even where their name is a room type's ([`view_room_type`]).
#[allow(clippy::type_complexity)]
pub(super) fn room_views(
    sub: &cadaddy_doc::Drawing,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    types: &BTreeSet<BTreeSet<String>>,
    vocabulary: &BTreeSet<String>,
    rooms: &[JobRoom],
) -> (Vec<(String, [f64; 4], BTreeSet<String>)>, Vec<(String, [f64; 4], usize)>) {
    let mut views = Vec::new();
    let mut one_room = Vec::new();
    for v in cadaddy_mepfix::sheet_facts::view_titles(sub, texts) {
        // A plan of the room, not an elevation of one of its walls or a section.
        let upper = v.title.to_ascii_uppercase();
        let plan = !["WALL", "ELEVATION", "SECTION", "DETAIL", "RCP", "CEILING"].iter().any(|w| upper.contains(w));
        let Some(region) = v.region.filter(|_| plan) else { continue };
        if let Some(words) = view_room_type(&v.title, types, vocabulary) {
            views.push((v.title, region, words));
        } else {
            for i in rooms_of_view(&upper, rooms) {
                one_room.push((v.title.clone(), region, i));
            }
        }
    }
    (views, one_room)
}

/// Whether a run is a circuit's estimated route that starts in one of its sheet's views of rooms
/// (`views`: by [`sheet_key`]).
pub(super) fn in_room_view(r: &cadaddy_walk3d::MepRun, views: &BTreeMap<String, Vec<[f64; 4]>>) -> bool {
    r.system == super::printcond::CIRCUIT_SYSTEM
        && views
            .get(&sheet_key(&r.source_sheet))
            .is_some_and(|vs| r.points.first().is_some_and(|p| vs.iter().any(|v| p[0] >= v[0] && p[0] <= v[2] && p[1] >= v[1] && p[1] <= v[3])))
}

/// Where `sheets` (by [`sheet_key`]) show rooms rather than a floor (their typical-room and
/// one-room plans), in the job's drawing.
pub(super) fn room_view_regions(d: &cadaddy_doc::Drawing, job: &GuidedJob, sheets: &BTreeSet<String>) -> BTreeMap<String, Vec<[f64; 4]>> {
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let refs = job_sheet_refs(job);
    let mut out = BTreeMap::new();
    for sheet in sheets.iter().take(MAX_STAMP_SHEETS) {
        let Some(sh) = refs.iter().find(|r| sheet_key(&r.number) == *sheet && r.view.is_none()) else { continue };
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let (views, one_room) = room_views(&sub, &texts, &types, &vocabulary, &rooms);
        let regions: Vec<[f64; 4]> = views.iter().map(|v| v.1).chain(one_room.iter().map(|v| v.1)).collect();
        if !regions.is_empty() {
            out.insert(sheet.clone(), regions);
        }
    }
    out
}

/// The one-room plan that is the authority over a device of the overall plans (`authority`: each
/// one's level, area and room): one whose area, on the device's level, holds it. A plan of one room
/// is the authority for that room only: a device the build has put in another room (a unit's bath
/// fixture its footprint booked, where a neighbour's leaked area reaches over it) stays that
/// room's (Q6317).
pub(super) fn room_plan_over<'a>(
    authority: &'a [(String, Vec<cadaddy_geom::Vec2>, String)],
    dv: &super::readers::ReadDevice,
) -> Option<&'a (String, Vec<cadaddy_geom::Vec2>, String)> {
    let p = cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]);
    authority.iter().find(|(level, outline, room)| {
        dv.level == *level && (dv.room.trim().is_empty() || dv.room == *room) && cadaddy_geom::point_in_polygon(outline, p)
    })
}

/// What stamping the typical and one-room plans gave: the devices, how many by view, the rooms
/// a one-room plan is the authority in (level, outline, room), each stamped room's panels, the
/// level and outline of each room with panels, and the guest rooms stamped.
pub(super) struct StampedRooms {
    pub(super) devices: Vec<super::readers::ReadDevice>,
    pub(super) report: BTreeMap<String, usize>,
    pub(super) authority: Vec<(String, Vec<cadaddy_geom::Vec2>, String)>,
    pub(super) panels: BTreeMap<String, Vec<(String, [f64; 2])>>,
    pub(super) rooms: BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)>,
    /// The rooms stamped from a typical plan of a room to sleep in (a guest room): level, outline.
    pub(super) sleeping: Vec<(String, Vec<cadaddy_geom::Vec2>)>,
    /// Each stamped unit's whole footprint (its plan's linework laid into the room: the bath and
    /// entry its label's room leaves out): level, room, footprint, the room's own outline.
    pub(super) footprints: Vec<Footprint>,
    /// The fixtures and switches a floor plan shows in a typical room otherwise than its type's
    /// enlarged plan.
    pub(super) differs: Vec<super::lighting::PlanDiff>,
    /// The floor plans' devices (by their index in `placed`) where a typical plan's copy landed:
    /// the same devices, left out; each by the copy's mark (its handle) and room.
    pub(super) duplicates: BTreeMap<usize, (String, String)>,
    /// The guest rooms of a type no typical plan is drawn for whose panels are the typical plan's
    /// of the type they vary ([`variant_of`]): by the room, the basis.
    pub(super) derived_panels: BTreeMap<String, String>,
    /// How each view was laid into each of its rooms.
    pub(super) fits: Vec<ViewFit>,
}

/// Where a level's plan sits in the drawing (its plan's base point, else its region's corner).
pub(super) fn level_anchor(l: &cadaddy_walk3d::Level) -> cadaddy_geom::Vec2 {
    l.base
        .map(|[x, y]| cadaddy_geom::Vec2::new(x, y))
        .or_else(|| l.region.map(|[x0, y0, x1, y1]| cadaddy_geom::Vec2::new(x0.min(x1), y0.min(y1))))
        .unwrap_or(cadaddy_geom::Vec2::ZERO)
}

/// The sheet of the set an object (by its handle) was imported for, among `spans`.
pub(super) fn sheet_of_handle<'a>(spans: &[(&'a str, u64, u64)], h: u64) -> &'a str {
    spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&h)).map_or("", |(s, _, _)| *s)
}

/// Whether a typical room's type (its words, [`type_words`]) is a room to sleep in: a hotel's
/// guest room (QUEEN, KING, SUITE…) or a dwelling unit.
pub(super) fn sleeping_room(words: &BTreeSet<String>) -> bool {
    words.iter().any(|w| cadaddy_mepfix::wordrules::words("rooms.sleeping").contains(&w.as_str()))
}

/// A stamped room's name for its own circuits: its number, else its name and place in the list.
pub(super) fn stamped_room(name: &str, number: &str, i: usize) -> String {
    if number.trim().is_empty() { format!("{} {i}", name.trim()) } else { number.trim().to_string() }
}

/// Whether a view's title says it is a typical one (`TYPICAL`, `TYP.`): it goes into every room
/// of the type it names, whatever room numbers it gives.
pub(super) fn typical_title(title: &str) -> bool {
    let words = cadaddy_mepfix::wordrules::words("units.typical_title_words");
    title.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| words.contains(&w))
}

/// Whether a word is a floor's ordinal (`2ND`, `10TH`).
pub(super) fn ordinal_word(w: &str) -> bool {
    w.len() >= 3 && w.chars().next().is_some_and(|c| c.is_ascii_digit()) && ["ST", "ND", "RD", "TH"].iter().any(|e| w.ends_with(e))
}

/// The room numbers a view's title gives (`ENLARGED STORAGE ROOM #201`, `ROOMS 201, 301 AND
/// 401`): a number after `#` or after a word that leads one (ROOM, RM, NO.), and the numbers
/// listed after it. Upper case, in the title's order.
pub(super) fn titled_room_numbers(title: &str) -> Vec<String> {
    let lead = cadaddy_mepfix::wordrules::words("units.room_number_lead_words");
    let joiners = cadaddy_mepfix::wordrules::words("units.room_list_joiners");
    let up = title.to_ascii_uppercase();
    // Each word with the text between it and the word before.
    let mut words: Vec<(String, String)> = Vec::new();
    let mut gap = String::new();
    let mut word = String::new();
    for c in up.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphanumeric() {
            word.push(c);
        } else {
            if !word.is_empty() {
                words.push((std::mem::take(&mut gap), std::mem::take(&mut word)));
            }
            gap.push(c);
        }
        if words.len() >= MAX_TITLE_WORDS {
            break;
        }
    }
    let number = |w: &str| (2..=5).contains(&w.len()) && w.chars().next().is_some_and(|c| c.is_ascii_digit()) && !ordinal_word(w);
    let listed = |g: &str| g.chars().all(|c| matches!(c, ' ' | ',' | '&' | '/'));
    let mut out: Vec<String> = Vec::new();
    let mut listing = false;
    let mut prev = "";
    for (g, w) in &words {
        if number(w) && (g.contains('#') || lead.contains(&prev) || (listing && listed(g))) {
            if !out.contains(w) {
                out.push(w.clone());
            }
            listing = true;
        } else if !(listing && listed(g) && joiners.contains(&w.as_str())) {
            listing = false;
        }
        prev = w;
    }
    out
}

/// A view title's words looked at, at most.
pub(super) const MAX_TITLE_WORDS: usize = 64;

/// Whether a view's title names its own room or rooms, not a type of room: it gives their numbers
/// ([`titled_room_numbers`]), or a room on a floor (`2ND FLOOR - STORAGE ROOM`), and doesn't say
/// it is a typical one. Such a view goes into the rooms it names only, never into the other rooms
/// of a type its name shares (the same room on the floors above is fed and tagged by its own
/// floor's plans).
pub(super) fn names_its_rooms(title: &str) -> bool {
    if typical_title(title) {
        return false;
    }
    let up = title.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    !titled_room_numbers(&up).is_empty() || (words.contains(&"ROOM") && words.iter().any(|w| ordinal_word(w)))
}

/// The room type a view's title names (its words, [`type_words`]), when the view is that type's
/// (a typical room's plan, elevation, ceiling plan): not one naming its own rooms
/// ([`names_its_rooms`]).
pub(super) fn view_room_type(title: &str, types: &BTreeSet<BTreeSet<String>>, vocabulary: &BTreeSet<String>) -> Option<BTreeSet<String>> {
    let words = type_words(title, Some(vocabulary));
    (!words.is_empty() && types.contains(&words) && !names_its_rooms(title)).then_some(words)
}

/// The rooms a view's title (upper case) names: the rooms its numbers are
/// ([`titled_room_numbers`], each one room's), else [`room_of_view`]'s one.
pub(super) fn rooms_of_view(title: &str, rooms: &[JobRoom]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for n in titled_room_numbers(title) {
        if let [i] = rooms.iter().enumerate().filter(|(_, r)| r.3.trim().eq_ignore_ascii_case(&n)).map(|(i, _)| i).collect::<Vec<_>>()[..] {
            out.push(i);
        }
    }
    if out.is_empty() {
        out.extend(room_of_view(title, rooms));
    }
    out
}

/// The one room a view's title (upper case) names: its number ("ROOM #237", "ROOM 237") when one
/// room has it, else its name ("1ST FLOOR - MEP ROOM": the room called MEP), on the floor the
/// title names when several are.
pub(super) fn room_of_view(title: &str, rooms: &[JobRoom]) -> Option<usize> {
    if !title.contains("ROOM") && !title.contains('#') {
        return None;
    }
    let tokens: Vec<&str> = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let numbered: Vec<usize> = tokens
        .iter()
        .filter(|t| (2..=5).contains(&t.len()) && t.chars().any(|c| c.is_ascii_digit()) && t.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .flat_map(|t| rooms.iter().enumerate().filter(move |(_, r)| r.3.eq_ignore_ascii_case(t)).map(|(i, _)| i))
        .collect();
    if let [i] = numbered[..] {
        return Some(i);
    }
    // The name: the title's words but the view's own (ENLARGED, PLAN, the trade, the floor).
    let ordinal = ordinal_word;
    // An equipment room by any of its names (the trades' plans call it MEP, the architect MECH).
    let same = |w: &str| -> String {
        if cadaddy_mepfix::wordrules::words("rooms.equipment_room_names").contains(&w) { "MEP".to_string() } else { w.to_string() }
    };
    let name: Vec<String> = tokens
        .iter()
        .copied()
        .filter(|w| !cadaddy_mepfix::wordrules::words("sheets.view_title_words").contains(w) && !ordinal(w) && !w.chars().all(|c| c.is_ascii_digit()))
        .map(same)
        .collect();
    if name.is_empty() {
        return None;
    }
    let floor: Option<String> = tokens.iter().find(|w| ordinal(w)).map(|w| w.chars().take_while(char::is_ascii_digit).collect());
    let named: Vec<usize> = rooms
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            let words: Vec<String> =
                r.0.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty() && *w != "ROOM").map(same).collect();
            !words.is_empty() && words.len() == name.len() && name.iter().all(|n| words.iter().any(|w| w == n))
        })
        .map(|(i, _)| i)
        .collect();
    match named[..] {
        [i] => Some(i),
        _ => {
            let on_floor: Vec<usize> =
                named.into_iter().filter(|i| floor.as_deref().is_some_and(|f| rooms.get(*i).is_some_and(|r| r.1.trim() == f))).collect();
            if let [i] = on_floor[..] { Some(i) } else { None }
        }
    }
}

/// A legend mark as a plan prints it: the lettering without the marks a symbol's edge reads as at
/// either end (`<P3>`, `P3.`), upper case (Q6812).
pub(super) fn wall_mark_text(v: &str) -> String {
    v.trim().trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_uppercase()
}

/// A wall tag's lettering on a plan: its middle, and where its leader lands (Q6812).
pub(super) fn wall_tag_points(
    t: &cadaddy_mepfix::sheet_facts::TextItem,
    leaders: &super::walltypes::Leaders,
) -> (cadaddy_geom::Vec2, Option<cadaddy_geom::Vec2>) {
    let (centre, half_w) = super::walltypes::tag_centre(t.at, t.height, t.value.trim().chars().count(), t.rotation);
    (centre, leaders.tip(centre, half_w, t.height))
}

/// The lookup cell for the leaders of tags printed `h` high: a few text heights.
pub(super) fn leader_cell(texts: &[&cadaddy_mepfix::sheet_facts::TextItem]) -> f64 {
    3.0 * texts.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).fold(0.0, f64::max)
}

/// The wall tags of the typical-room plans (unit plans): each legend mark a typical-room view
/// prints, put at the same place in every room of the type the view's title names (as the
/// devices are stamped), and where its leader lands put there too (Q6812). By level (its
/// digits): (mark, where on the level's plan, the sheet and view it was read on, the leader's
/// tip). `not_wall`: the layers a leader may be drawn on (not wall faces).
pub(super) fn typical_wall_tags(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    marks: &BTreeSet<String>,
    not_wall: &dyn Fn(&str) -> bool,
) -> BTreeMap<String, Vec<(String, cadaddy_geom::Vec2, String, Option<cadaddy_geom::Vec2>)>> {
    let mut out: BTreeMap<String, Vec<(String, cadaddy_geom::Vec2, String, Option<cadaddy_geom::Vec2>)>> = BTreeMap::new();
    let rooms: Vec<(String, String, Vec<cadaddy_geom::Vec2>)> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true))
        .filter_map(|r| {
            let name = r.get("name").and_then(Value::as_str)?.trim().to_string();
            let level = r.get("level").and_then(Value::as_str).unwrap_or("").to_string();
            let outline: Vec<cadaddy_geom::Vec2> = r
                .get("outline")?
                .as_array()?
                .iter()
                .filter_map(|q| Some(cadaddy_geom::Vec2::new(q.get(0)?.as_f64()?, q.get(1)?.as_f64()?)))
                .collect();
            (outline.len() >= 3 && !name.is_empty()).then_some((name, level, outline))
        })
        .collect();
    let (types, vocabulary) = room_types_of(rooms.iter().map(|r| r.0.as_str()));
    if types.is_empty() || marks.is_empty() {
        return out;
    }
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let refs = job_sheet_refs(job);
    for sh in refs.iter().filter(|r| r.view.is_none() && r.discipline.eq_ignore_ascii_case("A") && r.kind == "enlarged_plan").take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let views: Vec<([f64; 4], BTreeSet<String>, String)> = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .filter_map(|v| {
                let upper = v.title.to_ascii_uppercase();
                let plan = !["ELEVATION", "SECTION", "DETAIL", "RCP", "CEILING"].iter().any(|w| upper.contains(w));
                let words = view_room_type(&v.title, &types, &vocabulary)?;
                if !plan {
                    return None;
                }
                Some((v.region?, words, format!("{} {}", sh.number, v.title.trim())))
            })
            .collect();
        if views.is_empty() {
            continue;
        }
        let mine: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().filter(|t| marks.contains(&wall_mark_text(&t.value))).collect();
        if mine.is_empty() {
            continue;
        }
        let leaders = super::walltypes::Leaders::of(&sub, None, not_wall, leader_cell(&mine));
        for t in mine {
            let mark = wall_mark_text(&t.value);
            let (centre, tip) = wall_tag_points(t, &leaders);
            let p = [centre.x, centre.y];
            let inside = |r: &[f64; 4]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
            let area = |r: &[f64; 4]| (r[2] - r[0]) * (r[3] - r[1]);
            let Some((view, words, title)) = views.iter().filter(|(r, _, _)| inside(r)).min_by(|a, b| area(&a.0).total_cmp(&area(&b.0))) else {
                continue;
            };
            for (_, level, outline) in rooms.iter().filter(|(n, _, _)| type_words(n, None) == *words) {
                if let Some(q) = into_room(p, *view, bbox(outline)) {
                    let tip = tip.and_then(|w| into_room([w.x, w.y], *view, bbox(outline))).map(|w| cadaddy_geom::Vec2::new(w[0], w[1]));
                    out.entry(key(level)).or_default().push((mark.clone(), cadaddy_geom::Vec2::new(q[0], q[1]), title.clone(), tip));
                }
            }
        }
    }
    out
}

/// At most this many sheets are looked over for typical-room plans, and this many devices stamped.
pub(super) const MAX_STAMP_SHEETS: usize = 40;
pub(super) const MAX_STAMPED: usize = 20_000;

/// A room smaller than this (square feet) is no room of its own when a bigger room of its level
/// carries its number (or, unnumbered, its name): a sliver of that room traced from its label (a
/// tub, a closet's corner).
pub(super) const SCRAP_SF: f64 = 15.0;

/// Numbers each unnumbered room from the same room on another floor (typical floors: room 305
/// over 205 and under 405); how many.
pub(super) fn number_stacked_rooms(s: &mut Session) -> Result<usize> {
    let upf = match super::bspec::current(s, "bim_build") {
        Ok((sp, true)) if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 => sp.units_per_foot,
        _ => 12.0,
    };
    let numbers = stacked_numbers(&super::bspec::room_elements(s.doc()?), upf);
    for (h, n) in &numbers {
        s.doc_mut()?.modify_entity(*h, |e| {
            let mut x = e.common.xdata.to_vec();
            x.push(cadaddy_doc::RawTag { code: 1000, value: format!("number:{n}") });
            e.common.xdata = x.into();
        })?;
    }
    Ok(numbers.len())
}

/// The room finish schedule's finishes onto the room elements the build made or renamed after
/// the model was built (from the rooms stage's trace, by another trade's tag, numbered from the
/// room over them) that don't have them (Q6773): each room's spec room, else the schedule's row
/// of its number or name. How many rooms took some.
pub(super) fn stamp_room_finishes(s: &mut Session) -> Result<usize> {
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(0) };
    if !sp.rooms.iter().chain(&sp.room_finishes).any(|r| r.finishes_source.is_some()) {
        return Ok(0);
    }
    let mut edits: Vec<(cadaddy_doc::Handle, Vec<String>)> = Vec::new();
    for e in s.doc()?.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("room")).take(MAX_ROOM_ELEMENTS) {
        let level = super::bspec::made_level(e).unwrap_or_default();
        let name = super::bspec::room_value(e, "name").unwrap_or_default();
        let number = super::bspec::room_value(e, "number").unwrap_or_default();
        let Some(r) = super::finishsched::spec_room(&sp, &level, &name, &number) else { continue };
        let props = cadaddy_doc::props::read(&e.common.xdata);
        let has = |k: &str| {
            e.common.xdata.iter().any(|t| t.value.starts_with(k)) || (k == "finish:" && props.get("floor_finish").is_some_and(|p| p.has_value()))
        };
        let tags = super::finishsched::element_tags(r, &has);
        if !tags.is_empty() {
            edits.push((e.handle, tags));
        }
    }
    for (h, tags) in &edits {
        s.doc_mut()?.modify_entity(*h, |e| {
            // At the end of the build's tags (another application's, its properties', follow them).
            let mut x = e.common.xdata.to_vec();
            let app = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP)).unwrap_or(0);
            let end = x.iter().skip(app + 1).position(|t| t.code == 1001).map_or(x.len(), |i| app + 1 + i);
            for (i, v) in tags.iter().enumerate() {
                x.insert(end + i, cadaddy_doc::RawTag { code: 1000, value: v.clone() });
            }
            e.common.xdata = x.into();
        })?;
    }
    Ok(edits.len())
}

/// Room elements looked at by [`stamp_room_finishes`], at most.
pub(super) const MAX_ROOM_ELEMENTS: usize = 200_000;

/// The numbers [`number_stacked_rooms`] gives: an unnumbered room of a level takes the number of a
/// room stacked on it on another level (the same name, or that room known by its number alone; its
/// middle within 2 feet; its area within a third: the floors' outlines of one room differ), that
/// level's floor (the digits of its name, the number's first characters) swapped for its own.
/// Only when every such room agrees and the number is new on its level.
pub(super) fn stacked_numbers(rooms: &[super::bspec::RoomElement], upf: f64) -> Vec<(cadaddy_doc::Handle, String)> {
    let floor = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let norm = |n: &str| n.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    // Known by its number alone ("Room 305"): no name to tell it from another.
    let bare = |o: &super::bspec::RoomElement| {
        let n = norm(&o.name);
        n == "ROOM" || o.number.as_deref().is_some_and(|num| n == format!("ROOM {}", num.trim().to_ascii_uppercase()))
    };
    let mid = |r: &super::bspec::RoomElement| {
        let b = cadaddy_geom::Bounds2::from_points(r.outline.iter().copied());
        (!b.is_empty()).then(|| b.center())
    };
    let mut out: Vec<(cadaddy_doc::Handle, String, String)> = Vec::new();
    for r in rooms.iter().filter(|r| r.number.is_none()) {
        let (name, here) = (norm(&r.name), floor(&r.level));
        let Some(m) = mid(r) else { continue };
        if name.is_empty() || name == "ROOM" || here.is_empty() || r.area_sf.is_nan() || r.area_sf <= 0.0 {
            continue;
        }
        let proposed: BTreeSet<String> = rooms
            .iter()
            .filter(|o| o.level != r.level && (norm(&o.name) == name || bare(o)) && (o.area_sf - r.area_sf).abs() <= 0.35 * r.area_sf.max(o.area_sf))
            // Over it: the middles within 2', or each in the other (one floor's trace takes in its
            // bathroom, another's doesn't).
            .filter(|o| {
                mid(o).is_some_and(|c| {
                    c.dist(m) <= 2.0 * upf || (cadaddy_geom::point_in_polygon(&r.outline, c) && cadaddy_geom::point_in_polygon(&o.outline, m))
                })
            })
            .filter_map(|o| {
                let (n, there) = (o.number.as_deref()?.trim(), floor(&o.level));
                let rest = n.strip_prefix(there.as_str()).filter(|_| !there.is_empty() && n.len() >= 3)?;
                (!rest.is_empty()).then(|| format!("{here}{rest}"))
            })
            .collect();
        if proposed.len() == 1
            && let Some(n) = proposed.into_iter().next()
        {
            out.push((r.handle, r.level.clone(), n));
        }
    }
    // New on its level: neither a room of the level has it nor two rooms are given it.
    let taken =
        |level: &str, n: &str| rooms.iter().any(|o| o.level == level && o.number.as_deref().is_some_and(|m| m.trim().eq_ignore_ascii_case(n)));
    let twice = |level: &str, n: &str| out.iter().filter(|(_, l, m)| l == level && m == n).count() > 1;
    out.iter().filter(|(_, l, n)| !taken(l, n) && !twice(l, n)).map(|(h, _, n)| (*h, n.clone())).collect()
}

/// Removes the scraps ([`SCRAP_SF`]); how many.
pub(super) fn drop_numbered_scraps(s: &mut Session) -> Result<usize> {
    let gone = numbered_scraps(&super::bspec::room_elements(s.doc()?));
    for h in &gone {
        s.doc_mut()?.remove_entity(*h);
    }
    Ok(gone.len())
}

/// The scraps ([`SCRAP_SF`]) among `rooms`.
pub(super) fn numbered_scraps(rooms: &[super::bspec::RoomElement]) -> Vec<cadaddy_doc::Handle> {
    let norm = |n: &str| n.trim().to_ascii_uppercase();
    rooms
        .iter()
        .filter(|r| r.area_sf < SCRAP_SF)
        .filter(|r| {
            let bigger = |o: &&super::bspec::RoomElement| o.handle != r.handle && o.level == r.level && o.area_sf >= SCRAP_SF;
            match r.number.as_deref() {
                Some(n) => rooms.iter().filter(bigger).any(|o| o.number.as_deref().is_some_and(|m| norm(m) == norm(n))),
                // Unnumbered: by its name, a real one (not the bare "Room").
                None => !norm(&r.name).is_empty() && norm(&r.name) != "ROOM" && rooms.iter().filter(bigger).any(|o| norm(&o.name) == norm(&r.name)),
            }
        })
        .map(|r| r.handle)
        .collect()
}

/// How far `p` is from the nearest edge of the closed `outline`.
pub(crate) fn edge_distance(outline: &[cadaddy_geom::Vec2], p: cadaddy_geom::Vec2) -> f64 {
    let n = outline.len();
    (0..n)
        .map(|i| {
            let (a, b) = (outline[i], outline[(i + 1) % n]);
            let ab = b - a;
            let len2 = ab.x * ab.x + ab.y * ab.y;
            let t = if len2 > 0.0 { (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let c = cadaddy_geom::Vec2::new(a.x + ab.x * t, a.y + ab.y * t);
            (p.x - c.x).hypot(p.y - c.y)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The placer with the registrations answers gave over it (Q6836): a point of an answered sheet
/// goes where its answer's point pairs put it; each is in the placer's log.
pub(super) fn answered_placer<F>(
    job: &GuidedJob,
    place: F,
    log: &PlacerLog,
) -> impl Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> + 'static + use<F>
where
    F: Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> + 'static,
{
    let regs = super::sheetanswers::registrations(job);
    for r in &regs {
        progress_line(&format!(
            "  placer: {} on {} by the answer's point pairs: scale {:.3}, turned {:.2} deg",
            r.sheet,
            r.onto,
            r.sim.scale(),
            r.sim.rotation_deg()
        ));
        log_sheet(
            log,
            json!({"sheet": r.sheet, "onto": r.onto, "method": "answer", "used": true,
                "transform": {"a": r.sim.a, "b": r.sim.b, "tx": r.sim.tx, "ty": r.sim.ty}, "scale": r.sim.scale(), "turn_deg": r.sim.rotation_deg()}),
        );
    }
    super::sheetanswers::with_registrations(regs, place)
}

/// Each storey's shell ([`super::wallgen::shells`]) the rooms stage's rooms confirm: one holding
/// fewer than [`SHELL_ROOMS`] of its level's rooms is walls the plan didn't close round the
/// building (a part of it), no shell. And the corridors, stairs and hoistways traced inside the
/// shells. With a progress line per level.
pub(super) fn building_shells(
    s: &Session,
    sp: &cadaddy_walk3d::BuildingSpec,
    job: &GuidedJob,
) -> (Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>, Vec<cadaddy_walk3d::Circulation>, Vec<(String, cadaddy_geom::Vec2)>) {
    let Ok(d) = s.doc() else { return (Vec::new(), Vec::new(), Vec::new()) };
    let started = web_time::Instant::now();
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let rooms: Vec<(String, [f64; 2])> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true))
        .filter_map(|r| Some((key(r.get("level")?.as_str()?), [r.get("at")?.get(0)?.as_f64()?, r.get("at")?.get(1)?.as_f64()?])))
        .collect();
    let storeys = super::wallgen::shells(d, sp);
    let mut untrusted = Vec::new();
    let mut circulation = Vec::new();
    let mut missed = Vec::new();
    let mut shells = Vec::new();
    let mut corners = Vec::new();
    for storey in storeys {
        let (l, rects) = (&storey.level, &storey.shell);
        // The level's rooms on its own plan (the rooms stage also reads its other sheets: a
        // schedule's cells, an elevation's notes).
        let region = sp.levels.iter().find(|x| x.name.eq_ignore_ascii_case(l)).and_then(|x| x.region);
        let on_plan = |at: &[f64; 2]| {
            region.is_some_and(|r| at[0] >= r[0].min(r[2]) && at[0] <= r[0].max(r[2]) && at[1] >= r[1].min(r[3]) && at[1] <= r[1].max(r[3]))
        };
        let mine: Vec<[f64; 2]> = rooms.iter().filter(|(k, at)| !k.is_empty() && *k == key(l) && on_plan(at)).map(|(_, at)| *at).collect();
        let (ok, held) = shell_holds_rooms(rects, &mine);
        if !ok {
            untrusted.push(format!("{l} (holds {held} of {} rooms)", mine.len()));
            continue;
        }
        circulation.extend(storey.circulation);
        if !storey.missed.is_empty() {
            missed.push(format!("{} {}", storey.level, storey.missed.join(", ")));
        }
        if let Some(c) = storey.corner {
            corners.push((storey.level.clone(), c));
        }
        shells.push((storey.level, storey.shell));
    }
    if !untrusted.is_empty() {
        progress_line(&format!("  building shell not used (the walls don't close round the building): {}", untrusted.join(", ")));
    }
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let each: Vec<String> =
        shells.iter().map(|(l, r)| format!("{l} {:.0} sf", r.iter().map(|[a, b]| (b.x - a.x) * (b.y - a.y)).sum::<f64>() / (upf * upf))).collect();
    progress_line(&format!("  building shell (exterior walls) in {:.1} s: {}", started.elapsed().as_secs_f64(), each.join(", ")));
    let each: Vec<String> = circulation
        .iter()
        .map(|c| {
            let b = c.rects.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |m, [a, z]| {
                [m[0].min(a[0]), m[1].min(a[1]), m[2].max(z[0]), m[3].max(z[1])]
            });
            format!("{} {:?} '{}' {:.0} sf {:?}", c.level, c.kind, c.name, c.area() / (upf * upf), b.map(|v| v.round()))
        })
        .collect();
    progress_line(&format!("  circulation (corridors, stairs, hoistways) traced: {}: {}", circulation.len(), each.join("; ")));
    if !missed.is_empty() {
        progress_line(&format!("  circulation labels not traced: {}", missed.join("; ")));
    }
    (shells, circulation, corners)
}

/// Per level of the rooms stage: (room tags read, rooms of the model holding their number), for
/// the report of tags read against rooms built (Q6899). Levels as the stage names them.
pub(super) fn tags_read_vs_built(s: &Session, job: &GuidedJob) -> BTreeMap<String, (usize, usize)> {
    let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let Ok(d) = s.doc() else { return out };
    let sp = d.building_spec.as_deref().and_then(|t| cadaddy_walk3d::BuildingSpec::from_json(t).ok());
    let model = super::bspec::room_elements(d);
    let read = job.stage(StageName::Rooms).and_then(|st| st.result.as_ref()).and_then(|r| r.get("rooms")).and_then(Value::as_array);
    for r in read.into_iter().flatten().filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true)) {
        let Some(number) = r.get("number").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) else { continue };
        let level = r.get("level").and_then(Value::as_str).unwrap_or("?").to_string();
        let spec_level = sp.as_ref().and_then(|sp| sp.level(&level)).map_or_else(|| level.clone(), |l| l.name.clone());
        let built = model
            .iter()
            .any(|m| m.level.eq_ignore_ascii_case(&spec_level) && m.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(number)));
        let e = out.entry(level).or_default();
        e.0 += 1;
        e.1 += usize::from(built);
    }
    out
}

/// The most rooms the rooms stage kept that are checked against the model (and reported).
pub(super) const MAX_KEPT_ROOMS: usize = 5_000;
/// The share of the smaller box two rooms' boxes must overlap to be one room.
pub(super) const SAME_ROOM_OVERLAP: f64 = 0.5;

/// Each room the rooms stage kept with an outline (not another trade's, not one taken from the
/// model) that no room element of its level is. A numbered room is in the model when a room
/// element of its level has its number (or, unnumbered, holds its label's point or the middle of
/// its outline, or overlaps it by [`SAME_ROOM_OVERLAP`]); an unnumbered one when any room element
/// does. One a room element of another number runs over (that room's trace leaked through an
/// opening the floor plan's trace closes, Q6535) is no reason to leave it out: that room is laid
/// again on its own floor-plan trace when the stage read one that leaves this room's label out,
/// and this room is built; else this room is reported. Each is built from the stage's trace on
/// its level (stacked as the level is), its basis in its tags; one that can't be is listed with
/// why: its plan has no level, its level is not the model's, it lies outside its level's exterior
/// walls, it lies inside another room's outline, or its outline makes no floor. How many were
/// built, and the ones not built (`name`, `number`, `level`, `sheet`, `why`).
pub(super) fn build_kept_rooms(
    s: &mut Session,
    job: &GuidedJob,
    shells: Option<&[(String, Vec<[cadaddy_geom::Vec2; 2]>)]>,
) -> Result<(usize, Vec<Value>)> {
    let read: Vec<Value> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok((0, Vec::new())) };
    let pt = |v: &Value| Some(cadaddy_geom::Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?)).filter(|p| p.is_finite());
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let bounds = |o: &[cadaddy_geom::Vec2]| cadaddy_geom::Bounds2::from_points(o.iter().copied());
    let overlap = |a: &cadaddy_geom::Bounds2, b: &cadaddy_geom::Bounds2| {
        let w = (a.max.x.min(b.max.x) - a.min.x.max(b.min.x)).max(0.0);
        let h = (a.max.y.min(b.max.y) - a.min.y.max(b.min.y)).max(0.0);
        let least = (a.width() * a.height()).min(b.width() * b.height());
        least > 0.0 && w * h >= SAME_ROOM_OVERLAP * least
    };
    // The model's rooms of each level, back on their level's plan (the levels stacked).
    let offsets = super::bimlook::stack_offsets(s.doc()?);
    let offset = |level: &str| offsets.iter().find(|(l, _)| l.eq_ignore_ascii_case(level)).map_or(cadaddy_geom::Vec2::new(0.0, 0.0), |o| o.1);
    let mut model: Vec<ModelRoom> = super::bspec::room_elements(s.doc()?)
        .into_iter()
        .map(|m| {
            let off = offset(&m.level);
            ModelRoom { handle: m.handle, name: m.name, level: m.level, number: m.number, outline: m.outline.iter().map(|p| *p - off).collect() }
        })
        .collect();
    let kept: Vec<&Value> = read
        .iter()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true) && r.get("from_model").and_then(Value::as_bool) != Some(true))
        .take(MAX_KEPT_ROOMS)
        .collect();
    // The stage's own trace of each numbered room (level, number): what a room laid again takes.
    let traced: Vec<(String, String, Vec<cadaddy_geom::Vec2>, String)> = kept
        .iter()
        .filter_map(|r| {
            let level = sp.level(&text(r, "level"))?.name.clone();
            let number = Some(text(r, "number")).filter(|n| !n.is_empty())?;
            let outline: Vec<cadaddy_geom::Vec2> = r.get("outline").and_then(Value::as_array).into_iter().flatten().filter_map(pt).collect();
            (outline.len() >= 3).then(|| (level, number, outline, text(r, "sheet")))
        })
        .collect();
    let (mut built, mut not_built) = (0, Vec::new());
    for r in kept {
        let outline: Vec<cadaddy_geom::Vec2> = r.get("outline").and_then(Value::as_array).into_iter().flatten().filter_map(pt).collect();
        if outline.len() < 3 {
            // A room tag no outline traced round on the plan (Q6899): the build traced it on its
            // storey's floor from where the tag is; one no room element of its level has is
            // reported (nothing to build it from).
            let (number, level) = (text(r, "number"), text(r, "level"));
            let in_model = || {
                let spec_level = sp.level(&level).map(|l| l.name.clone()).unwrap_or_default();
                model
                    .iter()
                    .any(|m| m.level.eq_ignore_ascii_case(&spec_level) && m.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(&number)))
            };
            if untraced_tag(r) && !number.is_empty() && !in_model() {
                not_built.push(json!({
                    "name": text(r, "name"), "number": number, "level": level, "sheet": text(r, "sheet"),
                    "why": "its tag closes no room: no closed outline round it on the plan, and no floor on its storey's walls (a space narrower than a door's width, on a wall, or outside the shell)",
                }));
            }
            continue;
        }
        let (name, number, level, sheet) = (text(r, "name"), text(r, "number"), text(r, "level"), text(r, "sheet"));
        let at = r.get("at").and_then(pt).unwrap_or_else(|| bounds(&outline).center());
        let mut report = |why: String| not_built.push(json!({"name": name, "number": number, "level": level, "sheet": sheet, "why": why}));
        if level.is_empty() {
            report("its plan has no level".into());
            continue;
        }
        let Some(spec_level) = sp.level(&level).map(|l| l.name.clone()) else {
            report(format!("level {level} is not a level of the model"));
            continue;
        };
        let off = offset(&spec_level);
        let b = bounds(&outline);
        // Its box's middle stands for it only inside it: an outline round a corner (a patio
        // traced round the building, an L-shaped room) has its middle on another room's floor
        // (Q6856).
        let middle = Some(b.center()).filter(|c| cadaddy_geom::point_in_polygon(&outline, *c));
        let inside = |o: &[cadaddy_geom::Vec2]| cadaddy_geom::point_in_polygon(o, at) || middle.is_some_and(|c| cadaddy_geom::point_in_polygon(o, c));
        let same_number = |m: &ModelRoom| !number.is_empty() && m.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(&number));
        // Over it: holding its label's point or its middle, or (an unnumbered element: the same
        // room traced again) overlapping its box; another number's room only by holding it (a
        // small room inside its box is beside it, not over it).
        let holds = |m: &ModelRoom| inside(&m.outline);
        let over = |m: &ModelRoom| holds(m) || overlap(&bounds(&m.outline), &b);
        let on_level: Vec<usize> = (0..model.len()).filter(|i| model.get(*i).is_some_and(|m| m.level.eq_ignore_ascii_case(&spec_level))).collect();
        let have = on_level
            .iter()
            .filter_map(|i| model.get(*i))
            .any(|m| same_number(m) || (over(m) && (number.is_empty() || m.number.as_deref().is_none_or(|n| n.trim().is_empty()))));
        if have {
            continue;
        }
        // Room elements of another number over it: each laid again on its own trace when that
        // trace leaves this room's label out; any left over it, this room is not built.
        let mut blocked: Option<String> = None;
        let overs: Vec<usize> = on_level.iter().copied().filter(|i| model.get(*i).is_some_and(holds)).collect();
        for i in overs {
            let Some(m) = model.get(i) else { continue };
            let (m_name, other) = (m.name.clone(), m.number.clone().unwrap_or_default());
            let own = traced.iter().find(|(l, n, o, _)| l.eq_ignore_ascii_case(&spec_level) && n.eq_ignore_ascii_case(other.trim()) && !inside(o));
            let relaid = match own {
                Some((_, _, o, own_sheet)) => relay_room(s, &sp, m, o, off, own_sheet, &number)?,
                None => false,
            };
            match (relaid, own) {
                (true, Some((_, _, o, _))) => {
                    if let Some(m) = model.get_mut(i) {
                        m.outline = o.clone();
                    }
                }
                _ => blocked = Some(format!("inside room {m_name} {} (its outline runs over this room's)", other.trim())),
            }
        }
        if let Some(why) = blocked {
            report(why);
            continue;
        }
        let outside = shells.and_then(|sh| sh.iter().find(|(l, _)| l.eq_ignore_ascii_case(&spec_level))).is_some_and(|(_, rects)| {
            let c = b.center();
            !rects.iter().any(|[a, z]| c.x >= a.x && c.x <= z.x && c.y >= a.y && c.y <= z.y)
        });
        if outside {
            report(format!("outside the exterior walls of {spec_level}"));
            continue;
        }
        let shown = if name.is_empty() { format!("Room {number}") } else { name.clone() };
        let mut extra = vec![
            format!("name_source:the rooms stage's trace round its label on {sheet}"),
            format!("basis:drawn: the closed outline round the room's label on {sheet}; the build's own trace did not find it"),
        ];
        if !number.is_empty() {
            extra.insert(0, format!("number:{number}"));
        }
        match super::bspec::add_room_element(s.doc_mut()?, &sp, &spec_level, &outline, &shown, off, &extra) {
            Some(h) => {
                built += 1;
                model.push(ModelRoom { handle: h, name: shown, level: spec_level, number: (!number.is_empty()).then(|| number.clone()), outline });
            }
            None => report("its outline makes no floor of the level".into()),
        }
    }
    Ok((built, not_built))
}

/// A room element as [`build_kept_rooms`] compares it: back on its level's plan.
pub(super) struct ModelRoom {
    pub(super) handle: cadaddy_doc::Handle,
    pub(super) name: String,
    pub(super) level: String,
    pub(super) number: Option<String>,
    pub(super) outline: Vec<cadaddy_geom::Vec2>,
}

/// Lay room element `m` again on `outline` (its own trace on the floor plan, on its level's plan;
/// `off` stacks it): the element is replaced by one of the same name, number and tags on that
/// outline, its basis saying why. False when the new outline makes no floor (the old one kept).
pub(super) fn relay_room(
    s: &mut Session,
    sp: &cadaddy_walk3d::BuildingSpec,
    m: &ModelRoom,
    outline: &[cadaddy_geom::Vec2],
    off: cadaddy_geom::Vec2,
    sheet: &str,
    over: &str,
) -> Result<bool> {
    // Its own tags but the ones the new outline gives (name, area, the fixed ones).
    let old: Vec<String> = s
        .doc()?
        .entity(m.handle)
        .map(|e| {
            let x = &e.common.xdata;
            let at = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP));
            let end = at.map_or(0, |a| x.iter().skip(a + 1).position(|t| t.code == 1001).map_or(x.len(), |i| a + 1 + i));
            at.and_then(|a| x.get(a + 4..end))
                .unwrap_or_default()
                .iter()
                .filter(|t| t.code == 1000 && !["type:", "name:", "area_sf:", "basis:"].iter().any(|k| t.value.starts_with(k)))
                .map(|t| t.value.clone())
                .collect()
        })
        .unwrap_or_default();
    let basis = format!("basis:drawn: the closed outline round the room's label on {sheet}; the build's own trace ran over room {over} beside it");
    let Some(h) = super::bspec::add_room_element(s.doc_mut()?, sp, &m.level, outline, &m.name, off, &[basis]) else { return Ok(false) };
    // Its number, ceiling, finish and the rest as they were (the new element's defaults replaced).
    let _ = s.doc_mut()?.modify_entity(h, |e| {
        let mut x = e.common.xdata.to_vec();
        for t in &old {
            if let Some((key, value)) = t.split_once(':') {
                super::bspec::set_made_tag(&mut x, &format!("{key}:"), value);
            }
        }
        e.common.xdata = x.into();
    });
    s.doc_mut()?.remove_entity(m.handle);
    Ok(true)
}

/// Removes the room elements whose middle is outside their level's shell (the levels stacked:
/// back to the level's own plan first); how many.
pub(super) fn drop_rooms_outside_shell(s: &mut Session, shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)]) -> Result<usize> {
    if shells.is_empty() {
        return Ok(0);
    }
    let d = s.doc()?;
    let offsets = super::bimlook::stack_offsets(d);
    let gone: Vec<cadaddy_doc::Handle> = super::bspec::room_elements(d)
        .iter()
        .filter(|r| {
            let Some((_, rects)) = shells.iter().find(|(l, _)| l.eq_ignore_ascii_case(&r.level)) else { return false };
            let b = cadaddy_geom::Bounds2::from_points(r.outline.iter().copied());
            if b.is_empty() {
                return false;
            }
            let off = offsets.iter().find(|(l, _)| l.eq_ignore_ascii_case(&r.level)).map_or(cadaddy_geom::Vec2::new(0.0, 0.0), |o| o.1);
            let c = b.center() - off;
            !rects.iter().any(|[a, z]| c.x >= a.x && c.x <= z.x && c.y >= a.y && c.y <= z.y)
        })
        .map(|r| r.handle)
        .collect();
    for h in &gone {
        s.doc_mut()?.remove_entity(*h);
    }
    Ok(gone.len())
}

/// A ceiling height tag of a reflected ceiling plan, feet: `8' - 0"`, `7'-6" A.F.F.`, `8'-6" AFF`,
/// `CLG HT 8'-6"`, `8'-6" CLG` ([`super::ceilheight::height_note`]), between 6'-6" and 20' and
/// nothing else in the text. Not a stair's `7'-6" ABOVE LANDING` (its height is from the landing)
/// or a dimension's note.
pub(super) fn ceiling_height_tag(t: &str) -> Option<f64> {
    super::ceilheight::height_note(t).map(|(ft, _)| ft)
}

/// A shell strip narrower than this is a sliver (a wall's thickness), feet.
pub(super) const SHELL_SLIVER_FT: f64 = 2.0;

/// Rooms two storeys must share, agreeing on one shift, for one to be stacked on the other by
/// them (Q6735: at least three).
pub(super) const MIN_REGISTER_ROOMS: usize = 3;
/// How far two stacked storeys' rooms may lie off each other and the stack stand, feet. More
/// and the storey is restacked by its rooms (Q6735); a stack no check confirms is asked about.
pub(super) const MAX_REGISTER_FT: f64 = 3.0;

/// What [`register_storeys_by_rooms`] did: the storeys moved (and by how much), the levels it
/// placed, why the others weren't, and (measuring only) each storey's rooms' shift off the one
/// under it, feet.
#[derive(Default)]
pub(super) struct RoomStack {
    pub(super) moved: Vec<String>,
    pub(super) placed: Vec<String>,
    pub(super) not: Vec<String>,
    pub(super) off: Vec<(String, String, f64)>,
}

/// B4-016: each storey with a base, from the second up, stacked on the storey under it by the
/// room numbers both print (`312` over `212`: the same room the floor below has, same number
/// after the level's digit): the middle of the paired rooms' shifts, where at least
/// [`MIN_REGISTER_ROOMS`] pair up and most of them agree within a foot (the best rigid fit of
/// the rooms). Q6735: however far it is from where its shell's corner put it (a stray wall piece
/// outside the face pulled that corner 4-7 ft and the storey with it; the rooms are where the
/// plans put them). With `apply` false nothing moves: each paired storey's shift is measured
/// (`off`), the check that a stack stands.
pub(super) fn register_storeys_by_rooms(d: &cadaddy_doc::Drawing, sp: &mut cadaddy_walk3d::BuildingSpec, apply: bool) -> RoomStack {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let numbers = super::identity::number_texts(d);
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    // A level's rooms by their number after its digit (`12` for `312` on Level 3).
    let rooms = |region: &[f64; 4], code: &str| -> Vec<(String, [f64; 2])> {
        numbers
            .iter()
            .filter(|(k, at)| k.len() >= 3 && k.starts_with(code) && inside(region, *at))
            .map(|(k, at)| (k[code.len()..].to_string(), *at))
            .collect()
    };
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let mut floors: Vec<usize> = (0..sp.levels.len())
        .filter(|i| {
            let l = &sp.levels[*i];
            l.sheet.is_none()
                && l.region.is_some()
                && l.base.is_some()
                && digits(&l.name).len() == 1
                && !super::wallgen::roof_level(&sp.levels, &l.name)
        })
        .collect();
    floors.sort_by(|a, b| sp.levels[*a].elevation_ft.total_cmp(&sp.levels[*b].elevation_ft));
    let mut out = RoomStack::default();
    for w in floors.windows(2) {
        let (lo, hi) = (&sp.levels[w[0]], &sp.levels[w[1]]);
        let (Some(rlo), Some(rhi), Some(blo), Some(bhi)) = (lo.region, hi.region, lo.base, hi.base) else { continue };
        let (mine, theirs) = (rooms(&rhi, &digits(&hi.name)), rooms(&rlo, &digits(&lo.name)));
        let (name, below) = (hi.name.clone(), lo.name.clone());
        // The rooms both print, paired by the fit (its scale near 1; a pair is the places nearest
        // each other after it).
        let Some(fit) = cadaddy_mepfix::tagid::fit_by_tags(&mine, &theirs, 2.0 * upf, (0.98, 1.02)) else {
            out.not.push(format!("{name} onto {below}: no fit ({} and {} room numbers)", mine.len(), theirs.len()));
            continue;
        };
        let mut pairs: Vec<[f64; 2]> = Vec::new();
        for k in &fit.matched {
            let best =
                mine.iter().filter(|(m, _)| m == k).flat_map(|(_, a)| theirs.iter().filter(|(t, _)| t == k).map(move |(_, b)| (*a, *b))).min_by(
                    |x, y| {
                        let dist = |(a, b): &([f64; 2], [f64; 2])| {
                            let q = fit.sim.apply(*a);
                            (q[0] - b[0]).hypot(q[1] - b[1])
                        };
                        dist(x).total_cmp(&dist(y))
                    },
                );
            if let Some((a, b)) = best {
                pairs.push([b[0] - a[0], b[1] - a[1]]);
            }
        }
        // A plain shift: the middle of the pairs' shifts, most of them within a foot of it.
        let t = [median(pairs.iter().map(|p| p[0]).collect()), median(pairs.iter().map(|p| p[1]).collect())];
        let agree = pairs.iter().filter(|p| (p[0] - t[0]).hypot(p[1] - t[1]) <= upf).count();
        if agree < MIN_REGISTER_ROOMS || (agree as f64) < 0.7 * pairs.len() as f64 {
            out.not.push(format!("{name} onto {below}: {} rooms paired, {agree} agree on a shift", pairs.len()));
            continue;
        }
        // Same room, same place in the building: p_hi - base_hi = p_lo - base_lo.
        let base = [blo[0] - t[0], blo[1] - t[1]];
        let moved = (base[0] - bhi[0]).hypot(base[1] - bhi[1]) / upf;
        if !apply {
            out.off.push((name, below, moved));
            continue;
        }
        out.placed.push(name.clone());
        if moved <= 0.05 {
            continue;
        }
        let (dx, dy) = ((base[0] - bhi[0]) / upf, (base[1] - bhi[1]) / upf);
        sp.levels[w[1]].base = Some(base);
        let how = if moved > MAX_REGISTER_FT {
            format!(", restacked: the stack had its rooms {moved:.1}' off, more than {MAX_REGISTER_FT}'")
        } else {
            String::new()
        };
        out.moved.push(format!("{name} by ({dx:.2}', {dy:.2}') onto {below} ({agree} of {} rooms{how})", pairs.len()));
    }
    out
}

/// Each storey of the job's build stacked (B4-016, Q6404, Q6735; see the caller): its base at
/// the corner of its closed loop of exterior walls (`corners`; else its shell's `sh`), then onto
/// the storey under it by their rooms, then by their grids; the stack checked by the rooms and
/// the grids again, a storey no check confirms asked about, and each storey's place reported.
/// The shells go to the spec. A level given a base keeps it. Each storey's place (the report).
pub(super) fn stack_storeys(
    s: &mut Session,
    job: &mut GuidedJob,
    sh: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)],
    corners: &[(String, cadaddy_geom::Vec2)],
) -> Result<Vec<String>> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(Vec::new()) };
    let mut set = Vec::new();
    let mut by_corner: Vec<(String, [f64; 2])> = Vec::new();
    for (name, rects) in sh {
        let Some(l) = sp.levels.iter_mut().find(|l| l.name.eq_ignore_ascii_case(name) && l.base.is_none()) else { continue };
        let corner = corners
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, c)| [c.x, c.y])
            .unwrap_or_else(|| rects.iter().fold([f64::INFINITY; 2], |c, [a, b]| [c[0].min(a.x).min(b.x), c[1].min(a.y).min(b.y)]));
        if corner.iter().all(|v| v.is_finite()) {
            l.base = Some(corner);
            set.push(l.name.clone());
            by_corner.push((l.name.clone(), corner));
        }
    }
    if !set.is_empty() {
        progress_line(&format!("  storeys stacked by their shells' corners: {}", set.join(", ")));
    }
    // Then each storey onto the one under it by the rooms they share (a typical floor's
    // 3NN over 2NN): a shell drawn a foot off on one sheet no longer moves that storey, and a
    // stack whose rooms lie more than 3' off is restacked by them (Q6735).
    let rooms = register_storeys_by_rooms(s.doc()?, &mut sp, true);
    if !rooms.moved.is_empty() {
        progress_line(&format!("  storeys lined up on the rooms of the one under them: {}", rooms.moved.join("; ")));
    }
    if !rooms.not.is_empty() {
        progress_line(&format!("  storeys not lined up by their rooms: {}", rooms.not.join("; ")));
    }
    // Then by the grids of their architectural plans, where those agree: a shell's corner
    // differs by the wall build-up from floor to floor, the grid lines don't (Q6404).
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let before_grids: Vec<(String, Option<[f64; 2]>)> = sp.levels.iter().map(|l| (l.name.clone(), l.base)).collect();
    let (moved, not, grid_off) = super::grids::align_storeys(s.doc()?, &mut sp, MAX_REGISTER_FT * upf);
    if !moved.is_empty() {
        progress_line(&format!("  storeys lined up on their grids: {}", moved.join("; ")));
    }
    if !not.is_empty() {
        progress_line(&format!("  storeys not lined up by their grids: {}", not.join("; ")));
    }
    // Q6735: the stack stands only where the rooms (and the grids) confirm it: each storey's
    // rooms measured again on the one under it, and the grids' measure. A storey still off
    // by more than 3' is asked about; each storey's offset from its corner, and what placed
    // it, reported.
    let check = register_storeys_by_rooms(s.doc()?, &mut sp.clone(), false);
    let by_grids: Vec<String> =
        sp.levels.iter().filter(|l| before_grids.iter().any(|(n, b)| *n == l.name && *b != l.base)).map(|l| l.name.clone()).collect();
    let report = storey_stack_report(&sp, &by_corner, &rooms.placed, &by_grids);
    if !report.is_empty() {
        progress_line(&format!("  storeys stacked: {}", report.join("; ")));
    }
    let mut doubts: Vec<String> = check
        .off
        .iter()
        .filter(|(_, _, ft)| *ft > MAX_REGISTER_FT)
        .map(|(l, below, ft)| format!("{l}: its rooms lie {ft:.1}' off {below}'s"))
        .collect();
    // A storey the grids put further off than a sheet is drawn off (onto the lowest storey's
    // grids), whether the rooms placed it or nothing did: the two checks disagree.
    doubts.extend(grid_off.iter().map(|(l, inches)| format!("{l}: its grids put it {inches:.1}\" off")));
    if !doubts.is_empty() {
        progress_line(&format!("  storeys no check confirms the stack of: {}", doubts.join("; ")));
        let qid = job.next_qid(StageName::BimBuild);
        let q = Question {
            id: qid,
            stage: StageName::BimBuild,
            question: format!(
                "These storeys may not stack on the ones under them: {}. Keep the stack as built, or line them up (grids.align, or each level's base)?",
                doubts.join("; ")
            ),
            why: format!(
                "the storeys were stacked by their exterior walls' corners and restacked by their rooms where at least {MIN_REGISTER_ROOMS} agree; the rooms or the grids still measure these more than {MAX_REGISTER_FT}' off, and no check could restack them"
            ),
            choices: vec!["Keep the stack as built".into(), "Line them up by hand".into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: None,
                at: None,
                values: Some(json!({"storeys": doubts, "stacked": report})),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("Keep the stack as built".into()),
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
    // The shells go to the build: a wall line well past its storey's is none of its walls.
    // Without their slivers (a strip a wall thick: a stray wall line traced into the shell,
    // L4's ran 7' past the building), so the stray line is measured from the floor.
    let sliver = SHELL_SLIVER_FT * if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    sp.shells = sh
        .iter()
        .map(|(n, rects)| (n.clone(), rects.iter().filter(|[a, b]| (b.x - a.x).abs() >= sliver).map(|[a, b]| [a.x, a.y, b.x, b.y]).collect()))
        .collect();
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(report)
}

/// Each storey's final place in the stack (Q6735): its offset from the corner of its exterior
/// walls' loop (feet; its base given, else 0), and what placed it: the grids, the rooms of the
/// storey under it, or that corner.
pub(super) fn storey_stack_report(
    sp: &cadaddy_walk3d::BuildingSpec,
    by_corner: &[(String, [f64; 2])],
    by_rooms: &[String],
    by_grids: &[String],
) -> Vec<String> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut levels: Vec<&cadaddy_walk3d::Level> = sp.levels.iter().filter(|l| by_corner.iter().any(|(n, _)| *n == l.name)).collect();
    levels.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    levels
        .iter()
        .filter_map(|l| {
            let (_, c) = by_corner.iter().find(|(n, _)| *n == l.name)?;
            let b = l.base?;
            let how = if by_grids.contains(&l.name) {
                "its grids"
            } else if by_rooms.contains(&l.name) {
                "the rooms under it"
            } else {
                "its exterior walls' corner"
            };
            Some(format!("{} by {how}, ({:.2}', {:.2}') off that corner", l.name, (b[0] - c[0]) / upf, (b[1] - c[1]) / upf))
        })
        .collect()
}

/// How far under the next floor a ceiling is at most (the slab and a plenum's least), feet.
pub(super) const CEILING_UNDER_FLOOR_FT: f64 = 0.5;

/// The ceiling areas the reflected ceiling plans' views give (a view titled REFLECTED CEILING or
/// RCP, its levels from its title: `SECOND-FOURTH FLOOR` is levels 2 to 4): each view registered
/// onto its level's floor plan by the room numbers both print (a typical floor's view by its
/// numbers with that floor's digit), each height tag's area the floor around it on the level's
/// floor grid (or the corridor, stair or hoistway it is on), at that height. And what was read.
///
/// `sheets`: the job's ceiling plan sheets. One whose view no title reads (Q6898: its title
/// lettered no larger than the scale line under it) is read whole ([`rcp_sheet_views`]).
/// `traced`: the rooms the rooms stage traced (spec level, outline, number or name), a tag's
/// area where the level has no floor grid and no circulation space holds it.
pub(super) fn rcp_ceiling_areas(
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    sheets: &[&SheetRegion],
    traced: &[(String, Vec<[f64; 2]>, String)],
) -> (Vec<cadaddy_walk3d::CeilingArea>, Vec<String>) {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let texts = cadaddy_mepfix::sheet_facts::texts(d);
    let views = cadaddy_mepfix::sheet_facts::view_titles(d, &texts);
    let numbers = super::identity::number_texts(d);
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let mut out: Vec<cadaddy_walk3d::CeilingArea> = Vec::new();
    let mut report = Vec::new();
    let mut floors: BTreeMap<String, Option<super::wallgen::Floors>> = BTreeMap::new();
    // The spec levels a title's level codes name.
    let levels_of = |codes: &[String]| -> Vec<String> {
        codes.iter().filter_map(|code| sp.levels.iter().find(|l| digits(&l.name) == *code && l.sheet.is_none()).map(|l| l.name.clone())).collect()
    };
    let mut rcp_views: Vec<RcpView> = views
        .iter()
        .take(200)
        .filter(|v| is_rcp_title(&v.title))
        .filter_map(|v| {
            let mut levels = levels_of(&cadaddy_mepfix::sheet_reader::detect_levels(&v.title));
            let strict = levels.is_empty();
            if levels.is_empty() {
                // A title naming no floor (`REFLECTED CEILING PLAN`, Q6898): its sheet's level,
                // else the building's one storey.
                levels = sheets.iter().filter(|sh| inside(&sh.rect, v.at)).flat_map(|sh| levels_of(&sh.all_levels())).collect();
                if levels.is_empty() {
                    levels.extend(super::ceilheight::one_storey(sp));
                }
            }
            Some(RcpView { title: v.title.clone(), at: v.at, region: v.region?, levels, strict })
        })
        .collect();
    rcp_views.extend(rcp_sheet_views(sp, sheets, &rcp_views, &texts, &levels_of));
    // A point's view: of the views whose block holds it, the one whose title is nearest under it
    // (a sheet of two stacked RCPs gives both the whole sheet as their block).
    let owner = |p: [f64; 2]| -> Option<usize> {
        rcp_views
            .iter()
            .enumerate()
            .filter(|(_, v)| inside(&v.region, p) && v.at[1] < p[1])
            .min_by(|a, b| (p[1] - a.1.at[1]).total_cmp(&(p[1] - b.1.at[1])))
            .map(|(i, _)| i)
    };
    let least = super::ceilheight::Rule::load().least_tag_ft;
    for (vi, v) in rcp_views.iter().enumerate() {
        let region = v.region;
        // On the ceiling plan's own sheet (a view's block can take in the sheets laid beside it).
        let on_sheet = |p: [f64; 2]| sheets.is_empty() || sheets.iter().any(|r| inside(&r.rect, p));
        let mine_only = |p: [f64; 2]| inside(&region, p) && on_sheet(p) && owner(p).is_none_or(|o| o == vi);
        let tags: Vec<(String, [f64; 2])> = numbers.iter().filter(|(_, at)| mine_only(*at)).cloned().collect();
        // A view read whole, or one whose title names no level, holds its details' dimension
        // strings and the mounting heights of its notes too: a bare height there is a ceiling
        // tag only as one is printed ([`ceiling_tag_form`]), never under the least ceiling.
        let local: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().filter(|x| mine_only([x.at.x, x.at.y])).collect();
        let heights: Vec<([f64; 2], f64)> = local
            .iter()
            .filter_map(|x| Some((x, ceiling_height_tag(&x.value)?)))
            .filter(|(x, ft)| !v.strict || (*ft >= least - 1e-6 && ceiling_tag_form(x, &local)))
            .map(|(x, ft)| ([x.at.x, x.at.y], ft))
            .collect();
        if v.levels.is_empty() {
            report.push(format!("{}: no level (its title names none the building has)", v.title));
        }
        for level_name in &v.levels {
            let Some(level) = sp.levels.iter().find(|l| l.name == *level_name) else { continue };
            let code = digits(&level.name);
            let Some(plan) = level.region else { continue };
            // The view's room numbers as this floor prints them.
            let mine: Vec<(String, [f64; 2])> = tags
                .iter()
                .map(|(k, at)| {
                    let swapped = if k.len() >= 3 && k.chars().next().is_some_and(|c| c.is_ascii_digit()) && code.len() == 1 {
                        format!("{code}{}", &k[1..])
                    } else {
                        k.clone()
                    };
                    (swapped, *at)
                })
                .collect();
            let theirs: Vec<(String, [f64; 2])> = numbers.iter().filter(|(_, at)| inside(&plan, *at)).cloned().collect();
            let by_tags = cadaddy_mepfix::tagid::fit_by_tags(&mine, &theirs, 2.0 * upf, (0.9, 1.1)).filter(|f| f.matched.len() >= 4);
            // Sheets are imported at their printed scales: a ceiling plan lies on its floor plan
            // about one to one, unturned. A room number fit that scales or turns it is chance
            // (Q6898: an RCP printing its room tags feet from the plan's, the plan's door tags
            // sharing the numbers): the view is laid on the plan by its linework instead.
            let plausible = |f: &cadaddy_mepfix::tagid::TagFit| {
                let (sc, turn) = (f.sim.a.hypot(f.sim.b), f.sim.b.atan2(f.sim.a).to_degrees());
                (sc - 1.0).abs() <= RCP_ONE_TO_ONE && turn.abs() <= RCP_MOST_TURN_DEG
            };
            let (fit, how) = match by_tags {
                Some(f) if plausible(&f) => (Some(f), String::new()),
                other => {
                    let said = other.as_ref().map_or_else(
                        || "room numbers don't match the floor plan".to_string(),
                        |f| {
                            format!(
                                "the room numbers' fit scales it {:.3} and turns it {:.1} deg",
                                f.sim.a.hypot(f.sim.b),
                                f.sim.b.atan2(f.sim.a).to_degrees()
                            )
                        },
                    );
                    match rcp_linework_fit(d, &region, &sheets.iter().map(|r| r.rect).collect::<Vec<_>>(), &plan, upf) {
                        Some(sim) => (
                            Some(cadaddy_mepfix::tagid::TagFit { sim, matched: Vec::new(), residual: 0.0 }),
                            format!(", laid on the plan by its linework ({said})"),
                        ),
                        None => {
                            report
                                .push(format!("{} on {}: not registered ({said}; its linework doesn't lie on the floor plan)", v.title, level.name));
                            continue;
                        }
                    }
                }
            };
            let Some(fit) = fit else { continue };
            let grid = floors.entry(level.name.clone()).or_insert_with(|| super::wallgen::room_floors(d, sp, &level.name));
            let mut found = 0usize;
            let mut set: Vec<String> = Vec::new();
            // Where the other tags went: off the plan, in no room or corridor, in an area set.
            let (mut off, mut neither, mut again, mut above) = (0usize, 0usize, 0usize, 0usize);
            let mut landed = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            for (at, ft) in &heights {
                let q = fit.sim.apply(*at);
                landed = [landed[0].min(q[0]), landed[1].min(q[1]), landed[2].max(q[0]), landed[3].max(q[1])];
                if !inside(&plan, q) {
                    off += 1;
                    continue;
                }
                // A ceiling at or over the next floor (less its slab) is none this storey can
                // have: a misread tag, or another level's.
                if level.height_ft.is_finite() && level.height_ft > 0.0 && *ft > level.height_ft - CEILING_UNDER_FLOOR_FT {
                    above += 1;
                    continue;
                }
                let p = cadaddy_geom::Vec2::new(q[0], q[1]);
                // The floor area round the tag, and its room: the circulation space's name, else the
                // room number printed inside it.
                // Else the room the rooms stage traced round it (Q6898: a storey with no floor grid).
                let of_rects = |rects: Vec<[[f64; 2]; 2]>| cadaddy_walk3d::Circulation { rects, ..Default::default() }.outline();
                let (outline, mut room): (Option<Vec<[f64; 2]>>, Option<String>) = match grid.as_mut().map(|g| g.room_at(p)) {
                    Some(Ok((_, rects))) => (Some(of_rects(rects.iter().map(|[a, b]| [[a.x, a.y], [b.x, b.y]]).collect())), None),
                    _ => match sp.circulation.iter().find(|c| c.level.eq_ignore_ascii_case(&level.name) && c.holds(q)) {
                        Some(c) => (Some(of_rects(c.rects.clone())), Some(c.name.clone())),
                        None => traced
                            .iter()
                            .find(|(l, o, _)| {
                                l.eq_ignore_ascii_case(&level.name)
                                    && o.len() >= 3
                                    && cadaddy_geom::point_in_polygon(&o.iter().map(|v| cadaddy_geom::Vec2::new(v[0], v[1])).collect::<Vec<_>>(), p)
                            })
                            .map_or((None, None), |(_, o, label)| (Some(o.clone()), Some(label.clone()))),
                    },
                };
                let Some(outline) = outline else {
                    neither += 1;
                    continue;
                };
                if outline.len() < 3 {
                    neither += 1;
                    continue;
                }
                // A second tag in an area already set: the first stands.
                if out.iter().any(|c| {
                    c.level == level.name
                        && cadaddy_geom::point_in_polygon(&c.outline.iter().map(|p| cadaddy_geom::Vec2::new(p[0], p[1])).collect::<Vec<_>>(), p)
                }) {
                    again += 1;
                    continue;
                }
                if room.is_none() {
                    // The room number printed in the area: one of the building's rooms first (a
                    // detail callout's `A401` prints in rooms too, Q6898).
                    let poly: Vec<cadaddy_geom::Vec2> = outline.iter().map(|p| cadaddy_geom::Vec2::new(p[0], p[1])).collect();
                    let held: Vec<&String> = numbers
                        .iter()
                        .filter(|(_, at)| inside(&plan, *at) && cadaddy_geom::point_in_polygon(&poly, cadaddy_geom::Vec2::new(at[0], at[1])))
                        .map(|(n, _)| n)
                        .take(64)
                        .collect();
                    let a_room = |n: &str| sp.rooms.iter().any(|r| r.number.as_deref().is_some_and(|m| m.trim().eq_ignore_ascii_case(n)));
                    room = held.iter().find(|n| a_room(n)).or(held.first()).map(|n| (*n).clone());
                }
                out.push(cadaddy_walk3d::CeilingArea {
                    level: level.name.clone(),
                    room,
                    outline,
                    height_ft: *ft,
                    grid: None,
                    ceiling_type: None,
                    guess: None,
                    source: Some(format!("{} ceiling tag on {}", ft_in_label(*ft), v.title)),
                });
                found += 1;
                if set.len() < 24 {
                    set.push(format!("{} {}", out.last().and_then(|a| a.room.clone()).unwrap_or_else(|| "?".into()), ft_in_label(*ft)));
                }
            }
            // Tags off the plan: where the fit put them, against the plan, to see why.
            let why = if off > 0 || neither > 0 {
                let r = |v: f64| v.round();
                let traced_here = traced.iter().filter(|(l, _, _)| l.eq_ignore_ascii_case(&level.name)).count();
                format!(
                    " [fit scale {:.3}, shift ({}, {}); plan [{}, {}, {}, {}]; tags landed [{}, {}, {}, {}]; floor grid {}, {traced_here} traced rooms]",
                    fit.sim.a.hypot(fit.sim.b),
                    r(fit.sim.tx),
                    r(fit.sim.ty),
                    r(plan[0]),
                    r(plan[1]),
                    r(plan[2]),
                    r(plan[3]),
                    r(landed[0]),
                    r(landed[1]),
                    r(landed[2]),
                    r(landed[3]),
                    if grid.is_some() { "read" } else { "none" }
                )
            } else {
                String::new()
            };
            report.push(format!(
                "{} on {}: {found} ceiling areas from {} height tags ({} room numbers matched{how}; {again} more in an area already set, {neither} in no room or corridor, {off} off the plan, {above} at or over the next floor){why}: {}",
                v.title,
                level.name,
                heights.len(),
                fit.matched.len(),
                set.join(", ")
            ));
        }
    }
    (out, report)
}

/// How far (in letter heights) a ceiling word stands beside the height it marks.
const RCP_WORD_REACH: f64 = 12.0;
/// How far (in letter heights) the lines of one ceiling tag stand apart.
const RCP_STACK_REACH: f64 = 2.2;
/// How far from one to one a ceiling plan's fit onto its floor plan may scale it.
const RCP_ONE_TO_ONE: f64 = 0.03;
/// How far a ceiling plan's fit onto its floor plan may turn it, degrees.
const RCP_MOST_TURN_DEG: f64 = 1.0;
/// A line across this share of a ceiling plan's view is its sheet's border or frame.
const RCP_FRAME_SHARE: f64 = 0.9;

/// A ceiling plan's view (`region`, on one of `sheets`) laid on its level's floor plan (`plan`)
/// by its linework, one to one (Q6898; as a level's view is laid on its plan): the largest
/// block of its lines on the plan's lines. None where it doesn't lie on them.
fn rcp_linework_fit(
    d: &cadaddy_doc::Drawing,
    region: &[f64; 4],
    sheets: &[[f64; 4]],
    plan: &[f64; 4],
    upf: f64,
) -> Option<cadaddy_mepfix::tagid::Sim> {
    let inside =
        |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]);
    let k_in = upf / 12.0;
    let (mut view, mut floor) = (Vec::new(), Vec::new());
    let (w, h) = ((region[2] - region[0]).abs(), (region[3] - region[1]).abs());
    for e in super::bspec::plan_objects(d) {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let c = b.center();
        if inside(plan, c) {
            floor.push(e);
        } else if inside(region, c)
            && (sheets.is_empty() || sheets.iter().any(|r| inside(r, c)))
            // Not the sheet's border or the view's frame round it.
            && b.max.x - b.min.x < RCP_FRAME_SHARE * w
            && b.max.y - b.min.y < RCP_FRAME_SHARE * h
        {
            view.push(e);
        }
    }
    let pts = super::grids::largest_block(&super::grids::line_samples(&view, 12.0 * k_in), 48.0 * k_in);
    let tgt = super::grids::line_samples(&floor, 12.0 * k_in);
    let (s, t, score, margin) = super::grids::linework_fit_within(&pts, &tgt, k_in, 1.0 - RCP_ONE_TO_ONE, 1.0 + RCP_ONE_TO_ONE)?;
    if !(score >= LEVEL_VIEW_F1 && margin >= 0.03) {
        return None;
    }
    // A fit a few percent off one to one is its sampling's error: one to one about the view's
    // middle.
    let mid = pts.iter().fold(cadaddy_geom::Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / pts.len().max(1) as f64);
    let t = t + mid * (s - 1.0);
    Some(cadaddy_mepfix::tagid::Sim::scale_offset(1.0, [t.x, t.y]))
}

/// A reflected ceiling plan's view: its title, where the title is, its block, the spec levels it
/// is the ceiling plan of, and whether its heights are read strictly (a whole sheet no view title
/// reads, or a view whose title names no level: [`ceiling_tag_form`]).
struct RcpView {
    title: String,
    at: [f64; 2],
    region: [f64; 4],
    levels: Vec<String>,
    strict: bool,
}

/// Whether a text reads horizontally.
fn flat(t: &cadaddy_mepfix::sheet_facts::TextItem) -> bool {
    t.rotation.is_finite() && t.rotation.sin().abs() < 0.1 && t.rotation.cos() > 0.0
}

/// Whether a height on a ceiling plan is printed as a ceiling tag (Q6898), not a dimension: worded
/// (`9'-0" AFF`, `CLG HT 9'-0"`), or a bare height with its ceiling word printed beside or under
/// it (`10' - 0"` `A.F.F.`), or with its ceiling type's mark stacked over it (`ACT-2` over
/// `9' - 10"`, `2' x 4' ACT System` over `10' - 0"`: the tag the legend's CEILING TAG draws).
fn ceiling_tag_form(x: &cadaddy_mepfix::sheet_facts::TextItem, texts: &[&cadaddy_mepfix::sheet_facts::TextItem]) -> bool {
    if super::ceilheight::height_note(&x.value).is_some_and(|(_, worded)| worded) {
        return true;
    }
    let h = x.height;
    if !(h.is_finite() && h > 0.0 && flat(x)) {
        return false;
    }
    let near = |o: &cadaddy_mepfix::sheet_facts::TextItem| {
        flat(o) && o.height.is_finite() && o.height >= 0.7 * h && o.height <= 1.4 * h && (o.at.x != x.at.x || o.at.y != x.at.y)
    };
    texts.iter().any(|o| {
        if !near(o) {
            return false;
        }
        let (dx, dy) = (o.at.x - x.at.x, o.at.y - x.at.y);
        if is_ceiling_word(&o.value) {
            // Beside it on its line, or on the line under it.
            return (dy.abs() <= 0.6 * h && dx.abs() <= RCP_WORD_REACH * h) || (dy < 0.0 && -dy <= RCP_STACK_REACH * h && dx.abs() <= 3.0 * h);
        }
        // Its type's mark on the line over it: a short label with a letter, no height itself.
        let v = o.value.trim();
        dy > 0.0
            && dy <= RCP_STACK_REACH * h
            && dx.abs() <= 3.0 * h
            && v.chars().count() <= 32
            && v.chars().any(|c| c.is_ascii_alphabetic())
            && super::ceilheight::height_note(v).is_none()
            && !v.eq_ignore_ascii_case("EQ")
    })
}

/// A title naming a reflected ceiling plan (`REFLECTED CEILING PLAN`, `UNIT RCP`).
fn is_rcp_title(title: &str) -> bool {
    let t = title.to_ascii_uppercase();
    t.contains("REFLECTED CEILING") || t.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "RCP")
}

/// A ceiling word printed on its own beside a height (`A.F.F.`, `AFF`, `CLG`).
fn is_ceiling_word(t: &str) -> bool {
    let w = t.trim().to_ascii_uppercase();
    cadaddy_mepfix::wordrules::words("rooms.ceiling_height_words").contains(&w.as_str())
}

/// The ceiling plan sheets no titled RCP view is on, each read whole as its own view (Q6898: an
/// office letters its view titles no larger than the scale line under them, so no view title is
/// read and the RCP was skipped without a word): its drawing area, on the levels the RCP title
/// printed on it names, else the sheet's own, else the building's one storey.
fn rcp_sheet_views(
    sp: &cadaddy_walk3d::BuildingSpec,
    sheets: &[&SheetRegion],
    titled: &[RcpView],
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    levels_of: &dyn Fn(&[String]) -> Vec<String>,
) -> Vec<RcpView> {
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
    let mut out = Vec::new();
    for sh in sheets.iter().filter(|s| s.kind == "rcp").take(200) {
        if titled.iter().any(|v| inside(&sh.rect, v.at)) {
            continue;
        }
        let area = sh.area.unwrap_or(sh.rect);
        // The RCP title printed on the sheet, the one naming a level first.
        let named: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
            texts.iter().filter(|t| inside(&sh.rect, [t.at.x, t.at.y]) && t.value.len() <= 120 && is_rcp_title(&t.value)).take(50).collect();
        let with_levels = named.iter().map(|t| (t, levels_of(&cadaddy_mepfix::sheet_reader::detect_levels(&t.value)))).find(|(_, l)| !l.is_empty());
        let (title, levels) = match with_levels {
            Some((t, l)) => (t.value.trim().to_string(), l),
            None => {
                let mut l = levels_of(&sh.all_levels());
                if l.is_empty() {
                    l.extend(super::ceilheight::one_storey(sp));
                }
                (named.first().map_or_else(|| "REFLECTED CEILING PLAN".to_string(), |t| t.value.trim().to_string()), l)
            }
        };
        out.push(RcpView {
            title: format!("{} {title} (the sheet read whole: no view title read on it)", sh.number),
            at: [area[0].min(area[2]), area[1].min(area[3])],
            region: area,
            levels,
            strict: true,
        });
    }
    out
}

/// How far outside its storey's shell (feet) a run, terminal, piece of equipment or device may
/// land and still be in the building.
pub(super) const OUTSIDE_SHELL_FT: f64 = 5.0;

/// Whether `p` lands more than [`OUTSIDE_SHELL_FT`] outside its level's shell (by the level's
/// digits). A level with no shell: never.
pub(super) fn outside_shell(shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)], level: &str, p: [f64; 2], upf: f64) -> bool {
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let k = key(level);
    let m = OUTSIDE_SHELL_FT * upf;
    let mut mine = shells.iter().filter(|(l, r)| !k.is_empty() && key(l) == k && !r.is_empty()).peekable();
    mine.peek().is_some()
        && !mine.any(|(_, rects)| {
            rects.iter().any(|[a, b]| p[0] >= a.x.min(b.x) - m && p[0] <= a.x.max(b.x) + m && p[1] >= a.y.min(b.y) - m && p[1] <= a.y.max(b.y) + m)
        })
}

/// A sheet title naming a wall type (partition) legend: `WALL AND FLOOR TYPES`, `PARTITION TYPES`.
pub(super) fn wall_legend_title(title: &str) -> bool {
    let t = title.to_ascii_uppercase();
    t.contains("PARTITION") || (t.contains("WALL") && t.contains("TYPE"))
}

/// The partition legend sheets' wall types into the spec, and the type of every wall of each level
/// (Q6812), in order: the type tag on it or leadered to it, on its level's plan or on an enlarged
/// plan of its part of the floor (`place`: the job's sheet placer, registering that plan onto
/// the level's); a typical unit plan's tag, in every room of its type; else the type the tagged
/// walls of its thickness and use carry, the legend type its drawn thickness matches, the nearest
/// of its use ([`super::walltypes::fill_marks`]). Never a type made up from a measured thickness;
/// the walls no legend type fits are counted. How every wall is built, so a box on it gets its mud
/// ring. What was read.
pub(super) fn apply_wall_legend(
    s: &Session,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    job: &GuidedJob,
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
) -> Result<Vec<String>> {
    let d = s.doc()?;
    let mut report = Vec::new();
    let mut types: Vec<cadaddy_walk3d::WallType> = Vec::new();
    // The structural sheets' framing notes name the stud material a detail leaves out.
    let structural: Vec<([f64; 4], String)> =
        job.sheet_regions.iter().filter(|r| r.discipline.trim().eq_ignore_ascii_case("S")).map(|r| (r.rect, r.number.clone())).collect();
    let framing = super::walltypes::framing_note(d, &structural);
    if let Some(f) = &framing {
        report.push(format!("stud material where a wall type detail names none: {} studs ({})", if f.wood { "wood" } else { "metal" }, f.source));
    }
    for r in job.sheet_regions.iter().filter(|r| r.kind == "legend") {
        let lg = super::walltypes::read_legend(d, Some(r.rect), &r.number, framing.as_ref());
        report.push(format!(
            "{}: {} wall types{}",
            r.number,
            lg.types.len(),
            if lg.report.is_empty() { String::new() } else { format!(" ({})", lg.report.join("; ")) }
        ));
        for t in lg.types {
            if !types.iter().any(|x| x.name.eq_ignore_ascii_case(&t.name)) {
                types.push(t);
            }
        }
    }
    // A type the spec refuses (a layer it can't hold) is left out and said: one legend entry
    // never stops the build.
    let refused: Vec<String> = types
        .iter()
        .filter(|t| {
            let alone = cadaddy_walk3d::BuildingSpec { wall_types: vec![(*t).clone()], ..Default::default() };
            alone.check().iter().any(|i| i.error)
        })
        .map(|t| t.name.clone())
        .collect();
    if !refused.is_empty() {
        report.push(format!("not used (the spec can't hold them): {}", refused.join(", ")));
        types.retain(|t| !refused.contains(&t.name));
    }
    if types.is_empty() {
        return Ok(report);
    }
    sp.wall_types.retain(|w| !types.iter().any(|t| t.name.eq_ignore_ascii_case(&w.name)));
    sp.wall_types.extend(types.iter().cloned());
    let marks: BTreeSet<String> = types.iter().map(|t| t.name.to_ascii_uppercase()).collect();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(d);
    let inside =
        |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]);
    let levels: Vec<(String, [f64; 4])> = sp
        .levels
        .iter()
        .filter(|l| l.sheet.is_none() && !super::wallgen::roof_level(&sp.levels, &l.name))
        .filter_map(|l| Some((l.name.clone(), l.region?)))
        .collect();
    // A leader is drawn on any layer but the walls' (a face line is no leader).
    let wall_layers: BTreeSet<String> = sp
        .layers
        .iter()
        .filter(|r| matches!(r.role, cadaddy_walk3d::Role::Wall | cadaddy_walk3d::Role::CurtainWall))
        .map(|r| r.layer.to_ascii_uppercase())
        .collect();
    let not_wall = |l: &str| !wall_layers.contains(&l.to_ascii_uppercase());
    // The unit plans' tags, put into every room of their type.
    let stamped = typical_wall_tags(d, job, &marks, &not_wall);
    // The enlarged plans' tags, put onto their levels' plans by their registration.
    let level_names: Vec<(String, [f64; 4])> = levels.clone();
    let enlarged = match place {
        Some(place) => enlarged_wall_tags(d, job, &marks, &not_wall, &level_names, place),
        None => BTreeMap::new(),
    };
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let rules = super::wallcheck::rules();
    let mut typed = Vec::new();
    let mut untyped_total = 0usize;
    for (level, region) in levels {
        let sheet = job
            .sheet_regions
            .iter()
            .find(|r| r.kind == "plan" && r.rect.iter().zip(region).all(|(a, b)| (a - b).abs() < 1e-6 * upf.max(1.0)))
            .map_or_else(|| format!("{level} plan"), |r| r.number.clone());
        let own: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
            texts.iter().filter(|t| inside(&region, t.at) && marks.contains(&wall_mark_text(&t.value))).collect();
        let leaders = if own.is_empty() { None } else { Some(super::walltypes::Leaders::of(d, Some(region), &not_wall, leader_cell(&own))) };
        let mut tags: Vec<super::walltypes::WallTag> = own
            .iter()
            .map(|t| {
                let (at, tip) = leaders.as_ref().map_or((t.at, None), |l| wall_tag_points(t, l));
                super::walltypes::WallTag { mark: wall_mark_text(&t.value), at, tip, source: sheet.clone() }
            })
            .collect();
        let (n_own, n_leadered) = (tags.len(), tags.iter().filter(|t| t.tip.is_some()).count());
        tags.extend(enlarged.get(&level).into_iter().flatten().cloned());
        let n_enlarged = tags.len() - n_own;
        tags.extend(stamped.get(&digits(&level)).into_iter().flatten().map(|(m, p, view, tip)| super::walltypes::WallTag {
            mark: m.clone(),
            at: *p,
            tip: *tip,
            source: format!("{view} (a typical unit plan's tag)"),
        }));
        let n_unit = tags.len() - n_own - n_enlarged;
        let walls = super::wallgen::planned_walls(d, sp, &level);
        if walls.is_empty() {
            continue;
        }
        let (new, lost) = super::walltypes::plan_marks(&tags, &walls, &level, upf);
        // The walls no tag reached: the tagged walls' type of their thickness and use, else the
        // legend's by thickness (guesses that say why).
        let outside = super::walltypes::outline_walls(&walls);
        let filled = super::walltypes::fill_marks(&walls, &outside, &new, &types, &level, upf, &sheet, (rules.type_fit_in, rules.type_nearest_in));
        untyped_total += filled.untyped.len();
        typed.push(format!(
            "{level} {} of {} walls from tags ({n_own} plan tags, {n_leadered} on leaders; {n_enlarged} enlarged-plan tags; {n_unit} unit-plan tags{}), {} like the tagged walls of their thickness and use, {} by the legend thickness their lines match, {} by the nearest legend thickness, {} untyped",
            new.len(),
            walls.len(),
            if lost > 0 { format!("; {lost} near no wall") } else { String::new() },
            filled.by_tagged,
            filled.by_legend,
            filled.by_nearest,
            filled.untyped.len()
        ));
        sp.walls.retain(|m| !m.level.eq_ignore_ascii_case(&level));
        sp.walls.extend(new);
        sp.walls.extend(filled.marks);
    }
    report.push(format!("walls typed: {}", if typed.is_empty() { "none".to_string() } else { typed.join(", ") }));
    if untyped_total > 0 {
        report.push(format!(
            "{untyped_total} walls left untyped: no tag reaches them and no legend type of their use (outline or inside) is within {} of their drawn thickness; built at their drawn thickness, check them on the plans",
            super::walltypes::frac(rules.type_nearest_in)
        ));
    }
    Ok(report)
}

/// The build-up of each wall type no legend lists (Q6712), before the build lays the trades'
/// pieces: concrete masonry where the documents name block walls of the width the type is drawn
/// at, else the scheduled wall finishes' substrate and panel on studs where they name one and no
/// gypsum board ([`super::wallbuildup`]). Notes on a site or civil sheet are not the building's.
/// Each line says what was given to which type.
pub(super) fn wall_buildup_step(s: &mut Session, job: &GuidedJob) -> Result<Vec<String>> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(Vec::new()) };
    if !sp.wall_types.iter().any(|t| t.assembly.as_ref().is_none_or(|a| a.layers.is_empty())) {
        return Ok(Vec::new());
    }
    let d = s.doc()?;
    let rules = super::tradeatoms::Rules::default();
    let texts = cadaddy_mepfix::sheet_facts::texts(d);
    let sheets: Vec<([f64; 4], String)> = job.sheet_regions.iter().map(|r| (r.rect, r.number.clone())).collect();
    let site: BTreeSet<String> =
        job.sheet_regions.iter().filter(|r| r.not_built.to_ascii_lowercase().contains("site")).map(|r| r.number.clone()).collect();
    let notes: Vec<super::wallbuildup::MasonryNote> =
        super::wallbuildup::masonry_notes(&texts, &sheets, &rules).into_iter().filter(|n| !site.contains(&n.sheet)).collect();
    let structural: Vec<([f64; 4], String)> =
        job.sheet_regions.iter().filter(|r| r.discipline.trim().eq_ignore_ascii_case("S")).map(|r| (r.rect, r.number.clone())).collect();
    let framing = super::walltypes::framing_note(d, &structural);
    let (stud, why) = super::walltypes::default_studs(framing.as_ref());
    let derived = super::wallbuildup::derive(&mut sp, &notes, (&stud, &why), &rules);
    if !derived.masonry.is_empty() || !derived.finished.is_empty() {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(derived.lines())
}

/// The wall type tags of the architectural enlarged plans of a part of a floor (Q6812): each legend
/// mark one prints (and where its leader lands) put onto its level's plan by the sheet's
/// registration (`place`). A sheet naming its level goes onto that level; one naming none onto
/// every level it registers onto. Typical unit plans are left out (their tags go into every room of
/// their type: [`typical_wall_tags`]). By level name.
pub(super) fn enlarged_wall_tags(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    marks: &BTreeSet<String>,
    not_wall: &dyn Fn(&str) -> bool,
    levels: &[(String, [f64; 4])],
    place: &dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
) -> BTreeMap<String, Vec<super::walltypes::WallTag>> {
    let mut out: BTreeMap<String, Vec<super::walltypes::WallTag>> = BTreeMap::new();
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
    let refs = job_sheet_refs(job);
    let mut n = 0usize;
    for sh in refs.iter().filter(|r| r.discipline.eq_ignore_ascii_case("A") && r.kind == "enlarged_plan").take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(&sub);
        let mine: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().filter(|t| marks.contains(&wall_mark_text(&t.value))).collect();
        if mine.is_empty() {
            continue;
        }
        let rooms_views: Vec<[f64; 4]> = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .filter(|v| room_view(&v.title, &types, &vocabulary))
            .filter_map(|v| v.region)
            .collect();
        let leaders = super::walltypes::Leaders::of(&sub, None, not_wall, leader_cell(&mine));
        // Its level, when it names one of the building's.
        let named: Vec<&(String, [f64; 4])> = levels
            .iter()
            .filter(|(l, _)| !digits(&sh.level).is_empty() && digits(l) == digits(&sh.level) && super::printmep::building_level(&sh.level))
            .collect();
        let onto: Vec<&(String, [f64; 4])> = if named.is_empty() { levels.iter().collect() } else { named };
        for t in mine {
            let (centre, tip) = wall_tag_points(t, &leaders);
            if rooms_views.iter().any(|r| inside(r, [centre.x, centre.y])) {
                continue;
            }
            for (level, region) in &onto {
                let Some(m) = place([centre.x, centre.y], level) else { continue };
                let at = m.apply([centre.x, centre.y]);
                if !at.iter().all(|v| v.is_finite()) || !inside(region, at) || n >= MAX_STAMPED {
                    continue;
                }
                let tip = tip.map(|w| m.apply([w.x, w.y])).filter(|w| w.iter().all(|v| v.is_finite())).map(|w| cadaddy_geom::Vec2::new(w[0], w[1]));
                n += 1;
                out.entry(level.clone()).or_default().push(super::walltypes::WallTag {
                    mark: wall_mark_text(&t.value),
                    at: cadaddy_geom::Vec2::new(at[0], at[1]),
                    tip,
                    source: format!("{} (enlarged plan, registered onto the {level} plan)", sh.number),
                });
            }
        }
    }
    out
}

/// How far inside a hoistway's walls (feet) a run must pass to go through it: one along the
/// face of its wall runs beside it.
pub(super) const HOISTWAY_CLEAR_FT: f64 = 0.25;

/// The MEP runs (indices) that pass through an elevator hoistway on their level.
pub(super) fn runs_through_hoistways(runs: &[cadaddy_walk3d::MepRun], circulation: &[cadaddy_walk3d::Circulation], upf: f64) -> Vec<usize> {
    runs.iter().enumerate().filter(|(_, r)| hoistway_crossed(r, circulation, upf).is_some()).map(|(i, _)| i).collect()
}

/// The elevator hoistway of its level (by the level's digits) a run passes through, if any.
pub(crate) fn hoistway_crossed<'a>(
    run: &cadaddy_walk3d::MepRun,
    circulation: &'a [cadaddy_walk3d::Circulation],
    upf: f64,
) -> Option<&'a cadaddy_walk3d::Circulation> {
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let inset = HOISTWAY_CLEAR_FT * upf;
    let level = key(&run.level);
    circulation.iter().filter(|c| c.kind == cadaddy_walk3d::CirculationKind::Hoistway && !level.is_empty() && key(&c.level) == level).find(|c| {
        c.rects
            .iter()
            .map(|[a, b]| [a[0] + inset, a[1] + inset, b[0] - inset, b[1] - inset])
            .filter(|r| r[2] > r[0] && r[3] > r[1])
            .any(|rect| run.points.windows(2).any(|w| crosses_rect(w[0], w[1], &rect)))
    })
}

/// Whether the segment a–b runs through the rectangle `[x0, y0, x1, y1]` (Liang–Barsky): some
/// length of it inside.
pub(super) fn crosses_rect(a: [f64; 2], b: [f64; 2], r: &[f64; 4]) -> bool {
    let d = [b[0] - a[0], b[1] - a[1]];
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-d[0], a[0] - r[0]), (d[0], r[2] - a[0]), (-d[1], a[1] - r[1]), (d[1], r[3] - a[1])] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    t0 < t1
}

/// The share of its level's rooms a shell must hold to be the building's.
pub(super) const SHELL_ROOMS: f64 = 0.8;

/// Whether a shell (rectangles) holds [`SHELL_ROOMS`] of its level's rooms (their label points),
/// and how many it holds. A level with no rooms read takes its shell as it is.
pub(super) fn shell_holds_rooms(rects: &[[cadaddy_geom::Vec2; 2]], rooms: &[[f64; 2]]) -> (bool, usize) {
    let held = rooms.iter().filter(|at| rects.iter().any(|[a, b]| at[0] >= a.x && at[0] <= b.x && at[1] >= a.y && at[1] <= b.y)).count();
    (rooms.is_empty() || held as f64 >= SHELL_ROOMS * rooms.len() as f64, held)
}

pub(super) fn building_levels(job: &GuidedJob) -> Vec<Value> {
    // Site, civil and landscape plans, and plans that name no level, are no storey (MUST 3).
    let rank = |l: &str| (cadaddy_walk3d::levels::code_rank(l).unwrap_or(i32::MAX - 1), l.to_string());
    let plans: Vec<&SheetRegion> = match level_plan_discipline(job) {
        Some(d) => job.sheet_regions.iter().filter(|r| is_floor_plan(r) && r.discipline == d).collect(),
        None => Vec::new(),
    };
    let mut plans = floor_plans_first(job, plans);
    plans.sort_by_key(|r| rank(&r.level));
    // One plan per level, by canonical level name so aliases (R/RF/ROOF/T.O.) merge into one
    // level: the one its region will be (Q6676), so the draft reads the plan the level is built
    // from.
    let mut chosen: Vec<&SheetRegion> = Vec::new();
    for group in plans.chunk_by(|a, b| level_name(&a.level).eq_ignore_ascii_case(&level_name(&b.level))) {
        let ranks: Vec<_> = group.iter().map(|r| plan_rank(job, r)).collect();
        if let Some(r) = level_plan_index(&ranks).and_then(|i| group.get(i)) {
            chosen.push(*r);
        }
    }
    let plans = chosen;
    let index_levels: Vec<Value> = job.index.as_ref().and_then(|i| i.get("levels")).and_then(Value::as_array).cloned().unwrap_or_default();
    let read = |level: &str, key: &str| {
        index_levels
            .iter()
            .find(|l| l.get("name").and_then(Value::as_str).is_some_and(|n| n.eq_ignore_ascii_case(level)))
            .and_then(|l| l.get(key))
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
    };
    // Elevations rise with the level: the readings that break that (a site spot elevation
    // taken for a floor) are no readings; the most that agree win.
    let reads: Vec<Option<f64>> = plans.iter().map(|r| read(&r.level, "elevation_ft")).collect();
    let items: Vec<(Option<i32>, f64, u32)> = plans.iter().zip(&reads).map(|(r, e)| (Some(rank(&r.level).0), e.unwrap_or(f64::NAN), 1)).collect();
    let in_order = cadaddy_walk3d::levels::in_order(&items);
    // An elevation the user gave is the level's, in order or not.
    let given: Vec<Option<f64>> = plans.iter().map(|r| answered_level(job, &r.level).and_then(|a| a.elevation_ft)).collect();
    let read_good = |i: usize| reads.get(i).copied().flatten().filter(|_| in_order.get(i).copied().unwrap_or(false));
    let good = |i: usize| given.get(i).copied().flatten().or_else(|| read_good(i));
    // A mezzanine is a partial floor inside the storey under it (Q6322): it doesn't end that
    // storey, and storeys stack past it.
    let mezzanine: Vec<bool> = plans.iter().map(|r| cadaddy_walk3d::levels::is_mezzanine(&r.level)).collect();
    let is_mezz = |i: usize| mezzanine.get(i).copied().unwrap_or(false);
    // Storeys (mezzanines not counted) from the lowest level to level `j`.
    let storeys_to = |j: usize| (1..=j).filter(|k| !is_mezz(*k)).count();
    let mut out = Vec::new();
    let mut next_elevation = 0.0f64;
    // The storey a mezzanine is inside: its floor's elevation and floor to floor.
    let mut storey: Option<(f64, f64)> = None;
    // The clear height under (and over) a mezzanine, and its floor's structure (rule data).
    let mezz_rule = super::provenance::rule("A-MEZZANINE");
    let clear = Some(mezz_rule.clear_ft).filter(|v| v.is_finite() && *v > 0.0 && *v < 50.0).unwrap_or(7.0);
    let structure = Some(mezz_rule.default_size_in / 12.0).filter(|v| v.is_finite() && *v >= 0.0 && *v < 10.0).unwrap_or(1.0);
    let mezz_under = clear + structure;
    let mezz_storey = 2.0 * clear + structure;
    for (i, r) in plans.iter().enumerate() {
        let name = level_name(&r.level);
        let read_el = reads.get(i).copied().flatten();
        let out_of_order = read_el.is_some() && good(i).is_none();
        if i == 0 {
            // The lowest with no good reading: a storey under the first level read, if any (an
            // elevation the user gave a level above doesn't move it off 0).
            next_elevation = (1..plans.len())
                .filter(|j| !is_mezz(*j))
                .find_map(|j| read_good(j).map(|e| e - DEFAULT_STOREY_FT * storeys_to(j) as f64))
                .unwrap_or(0.0);
        }
        if is_mezz(i)
            && let Some((floor_el, floor_h)) = storey
        {
            let top = floor_el + floor_h;
            // Its own marks, else halfway up the storey, its clear height under it kept (trade
            // practice A-MEZZANINE); it reaches the storey's top.
            let (elevation, read) = match good(i).filter(|e| *e > floor_el && *e < top) {
                Some(e) => (e, true),
                None => {
                    // A storey too low to keep the clear height under it: halfway all the same.
                    let half = floor_el + floor_h / 2.0;
                    let kept = (floor_el + mezz_under).max(half);
                    (if kept < top - 1.0 { kept } else { half }, false)
                }
            };
            let height = top - elevation;
            let ceiling = (height - 1.0).clamp(7.0, 9.0).min(height);
            let mut level = json!({"name": name, "elevation_ft": elevation, "height_ft": height, "ceiling_ft": ceiling, "region": r.plan_rect()});
            if !read {
                level["guess"] = json!(format!(
                    "{} plan {}: a mezzanine; its elevation is not read from the sections{}, so it is set halfway up the storey under it, at {} ({})",
                    name,
                    r.number,
                    if read_el.is_some() { " (the one read is not inside the storey under it)" } else { "" },
                    cadaddy_walk3d::feet(elevation),
                    mezz_rule.basis_for("")
                ));
            }
            out.push(level);
            continue;
        }
        let (elevation, read_elevation) = match good(i) {
            Some(e) => (e, true),
            None => (next_elevation, false),
        };
        // A floor to floor given as an answer is the building's.
        // The user put the level above at an elevation: this one reaches it.
        let in_range = |h: &f64| *h > 0.0 && *h <= 100.0;
        // The next storey up (a mezzanine over this floor is inside its storey).
        let up = (i + 1..plans.len()).find(|j| !is_mezz(*j));
        let to_given = up.and_then(|j| given.get(j).copied().flatten()).map(|up| up - elevation).filter(in_range);
        let (height, read_height) = match to_given.or_else(|| job.storey_ft.or_else(|| read(&r.level, "height_ft")).filter(in_range)) {
            Some(h) => (h, true),
            // A storey with a mezzanine in it keeps the clear height under and over it.
            None if is_mezz(i + 1) => (DEFAULT_STOREY_FT.max(mezz_storey), false),
            None => (DEFAULT_STOREY_FT, false),
        };
        next_elevation = elevation + height;
        storey = Some((elevation, height));
        let mut level = json!({"name": name, "elevation_ft": elevation, "height_ft": height, "ceiling_ft": (height - 2.0).clamp(7.0, 9.0), "region": r.plan_rect()});
        if let (true, Some(e)) = (out_of_order, read_el) {
            level["guess"] = json!(format!(
                "{} plan {}: the elevation read for it, {}, breaks the levels' order, so it is not used; stacked at {}",
                name,
                r.number,
                cadaddy_walk3d::feet(e),
                cadaddy_walk3d::feet(elevation)
            ));
        } else if !(read_height && (read_elevation || job.storey_ft.is_some())) {
            // Stacked at a floor to floor the user gave is no guess either.
            level["guess"] = json!(format!("{} plan {}: floor to floor not read from the sections; {}' assumed", name, r.number, height));
        }
        out.push(level);
    }
    out
}

/// The job's rooms after the build (MUST 2: a room is a label inside a closed boundary of real
/// walls): the rooms stage's reading (each label traced inside its closed outline on its sheet,
/// the title block, border and other sheets' notes left out), and the rooms the model traced
/// inside a level's walls that the reading has not: neither its number (on any level: the
/// model's tag can be read off another floor's sheet) nor its name on its level. The rooms
/// stage's result takes them, its reading's count kept as `read_count`. The model's rooms per
/// level.
pub(super) fn rooms_from_model(s: &mut Session, job: &mut GuidedJob) -> Option<Value> {
    let model = super::rooms3d::model_rooms(s).ok().flatten().filter(|l| !l.is_empty())?;
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let mut by_level: BTreeMap<String, usize> = BTreeMap::new();
    for r in &model {
        *by_level.entry(r.get("level").and_then(Value::as_str).unwrap_or("").to_string()).or_default() += 1;
    }
    let mut read: Vec<Value> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // A re-run of the build: the reading is the one before the last build added to it.
    read.retain(|r| r.get("from_model").and_then(Value::as_bool) != Some(true));
    let read_count = read.len();
    let numbers: BTreeSet<String> = read.iter().map(|r| text(r, "number")).filter(|n| !n.is_empty()).collect();
    let mut names: BTreeSet<(String, String)> = read.iter().map(|r| (level_name(&text(r, "level")).to_ascii_uppercase(), text(r, "name"))).collect();
    let added: Vec<Value> = model
        .into_iter()
        .filter_map(|mut m| {
            let (number, name) = (text(&m, "number"), m.get("name").and_then(Value::as_str).unwrap_or("").to_string());
            // A room known only by a one- or two-character number ("Room 01", no name of its own) is
            // a finish or keynote tag traced in a room.
            let bare_short = name.trim().eq_ignore_ascii_case(&format!("Room {number}")) && number.trim().chars().count() <= 2;
            let room = legible_room_name(&name)
                && super::autospec::room_label(&name)
                && !name.trim().eq_ignore_ascii_case("ROOM")
                && !finish_tag(&m)
                && !bare_short;
            let new = (number.is_empty() || !numbers.contains(&number)) && names.insert((text(&m, "level"), name.trim().to_ascii_uppercase()));
            if let Some(o) = m.as_object_mut() {
                o.insert("from_model".into(), json!(true));
            }
            (room && new).then_some(m)
        })
        .collect();
    let from_model = added.len();
    let mut rooms = json!({"rooms": read.into_iter().chain(added).collect::<Vec<_>>()});
    let (removed, renamed) = apply_room_answers(job, &mut rooms);
    let list = rooms.get_mut("rooms").map(Value::take).unwrap_or_else(|| json!([]));
    let count = list.as_array().map_or(0, Vec::len);
    if let Some(o) = job.stage_mut(StageName::Rooms).and_then(|st| st.result.as_mut()).and_then(Value::as_object_mut) {
        o.insert("read_count".into(), json!(read_count));
        o.insert("from_model".into(), json!(from_model));
        o.insert("rooms".into(), list);
        o.insert("count".into(), json!(count));
        if removed > 0 {
            o.insert("removed_by_answers".into(), json!(removed));
        }
        if renamed > 0 {
            o.insert("renamed_by_answers".into(), json!(renamed));
        }
    }
    job.audit(
        "rooms_from_model",
        "pipeline",
        None,
        Some(StageName::Rooms),
        Some(json!({"read": read_count, "from_model": from_model, "rooms": count})),
    );
    Some(json!(by_level))
}
