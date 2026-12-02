//! Rooms stage: the stage's driver (run_rooms), the rooms read on the plans, asked, checked against the stated counts, numbered from the other trades' plans.

use super::*;
use cadaddy_mepfix::key;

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
                "number": r.get("number"), "name": r.get("name"), "sheet": r.get("sheet"), "at": r.get("at"), key::LEVEL: r.get(key::LEVEL),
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
            Some(json!({"sheet": r.number, key::LEVEL: r.level, "discipline": r.discipline, "why": why}))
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
                    o.insert(key::LEVEL.into(), json!(sheet.level));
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
                    o.insert(key::LEVEL.into(), json!(region.level));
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
            let e = by.entry(r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("?").to_string()).or_default();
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
pub(super) fn rooms_against_stated(rooms_result: &mut Value, job: &mut GuidedJob, s: &mut Session) -> Result<()> {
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
pub(super) fn rooms_none_read(room_count: usize, job: &mut GuidedJob) -> Result<()> {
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
pub(super) fn rooms_questions(rooms: &Option<&Vec<Value>>, job: &mut GuidedJob) -> Result<()> {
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
                    values: Some(json!({key::ROOM: name, "number": number, "area_sqft": area})),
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
        .filter_map(|r| r.get(key::LEVEL).and_then(Value::as_str))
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
                o.insert(key::LEVEL.into(), json!(level));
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
        .filter(|r| !finish_tag(r) && !named.contains(&key(&text(r, key::LEVEL))) && !text(r, key::LEVEL).is_empty())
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
    let n = found.iter().filter(|r| seen.insert((key(&text(r, key::LEVEL)), text(r, "number"), text(r, "name")))).count();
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
    for g in gear.iter().filter(|g| g.kind.eq_ignore_ascii_case(key::PANEL)) {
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
        .map(|(room, level, name)| json!({key::ROOM: room, key::LEVEL: level, "name": name}))
        .collect();
    let stray: Vec<Value> = panelled
        .iter()
        .filter(|(room, _)| !unit_rooms.contains(room.as_str()))
        .map(|(room, tags)| json!({key::ROOM: room, "panels": tags}))
        .collect();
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
            .filter_map(|v| v.get(key::ROOM).and_then(Value::as_str))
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
            numbers.insert((r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string(), n.to_string()));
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
/// number or no level are kept as read. A shared number alone is no copy (Q6941): two tags of one
/// number on one sheet that name two rooms (each its own name, each in its own loop: `207
/// SERVING` and `207 ALCOVE`) are two rooms, both kept. How many copies were dropped.
pub(super) fn one_room_per_number(job: &GuidedJob, rooms_result: &mut Value) -> usize {
    let Some(list) = rooms_result.get_mut("rooms").and_then(Value::as_array_mut) else { return 0 };
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).map(|v| v.trim().to_ascii_uppercase()).unwrap_or_default();
    let architectural = |r: &Value| {
        let sheet = text(r, "sheet");
        job.sheet_regions.iter().any(|g| g.number.eq_ignore_ascii_case(&sheet) && g.discipline == "A")
    };
    // Each (level, number)'s rooms: the index of the reading kept for each. A reading is a copy
    // of a kept one unless the two are distinct rooms of the number.
    let mut best: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for (i, r) in list.iter().enumerate() {
        let (level, number) = (text(r, key::LEVEL), text(r, "number"));
        if level.is_empty() || number.is_empty() {
            continue;
        }
        let kept = best.entry((level, number)).or_default();
        let copy_of = kept.iter().position(|j| list.get(*j).is_some_and(|o| !distinct_rooms_of_a_number(o, r)));
        match copy_of {
            None => kept.push(i),
            Some(k) => {
                if architectural(r)
                    && kept.get(k).and_then(|j| list.get(*j)).is_some_and(|o| !architectural(o))
                    && let Some(slot) = kept.get_mut(k)
                {
                    *slot = i;
                }
            }
        }
    }
    let before = list.len();
    let mut i = 0;
    list.retain(|r| {
        let keep = {
            let (level, number) = (text(r, key::LEVEL), text(r, "number"));
            level.is_empty() || number.is_empty() || best.get(&(level, number)).is_some_and(|k| k.contains(&i))
        };
        i += 1;
        keep
    });
    before - list.len()
}

/// Two readings of one number on one level that are two rooms (Q6941): read on the same sheet,
/// each with its own name (neither blank, the two different), and each in its own loop (neither
/// label inside the other's traced outline, and not one label read twice at one point). The
/// same number on two sheets is one room tagged by two plans; a name and a blank one, or the
/// same name, is one room read twice.
pub(super) fn distinct_rooms_of_a_number(a: &Value, b: &Value) -> bool {
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).map(|v| v.trim().to_ascii_uppercase()).unwrap_or_default();
    let (na, nb) = (text(a, "name"), text(b, "name"));
    if text(a, "sheet") != text(b, "sheet") || na.is_empty() || nb.is_empty() || na == nb {
        return false;
    }
    let pt = |v: &Value| Some(cadaddy_geom::Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?)).filter(|p| p.is_finite());
    let outline =
        |r: &Value| -> Vec<cadaddy_geom::Vec2> { r.get("outline").and_then(Value::as_array).into_iter().flatten().filter_map(pt).collect() };
    let (Some(at_a), Some(at_b)) = (a.get("at").and_then(pt), b.get("at").and_then(pt)) else { return false };
    if at_a.dist(at_b) < 1e-6 {
        return false;
    }
    let holds = |o: &[cadaddy_geom::Vec2], p: cadaddy_geom::Vec2| o.len() >= 3 && cadaddy_geom::point_in_polygon(o, p);
    !holds(&outline(a), at_b) && !holds(&outline(b), at_a)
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
            Some((n, name, at, r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string()))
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
            Some((n, at, r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string()))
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
        let room = match (f(key::ROOM), v.get("number").and_then(Value::as_str)) {
            (r, _) if !r.is_empty() => format!("{} room {r}", f(key::LEVEL)),
            (_, Some(num)) => format!("room {num}"),
            _ => f(key::LEVEL),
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
            let level = r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string();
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
