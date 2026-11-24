use super::*;

/// Q6433: closing the drawing of a job that can't ask again (no checkpoint, never saved)
/// takes its pictures with it; a drawing saved with the unfinished job keeps them for when
/// it opens again; a question whose picture went offers none.
#[test]
fn a_closed_drawing_takes_its_jobs_pictures() {
    let (mut s, job, crop) = unlisted_tag_job("/nonexistent/q6433-closed");
    let folder = super::super::jobtemp::dir(&job.id);
    assert!(!job.is_done());
    save_job(&mut s, &job).unwrap_or_else(|e| panic!("{e}"));
    s.execute("close", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    assert!(!folder.exists(), "the closed drawing's job left {}", folder.display());
    let q = job.stages.iter().flat_map(|st| st.completeness.iter()).find(|q| q.question.contains("'ZZ'")).cloned();
    let q = q.unwrap_or_else(|| panic!("no ZZ question"));
    assert_eq!(q.evidence.as_ref().and_then(|e| e.crop_png_path.as_deref()), Some(crop.as_str()));
    assert_eq!(question_value(&job, &q)["crop"], json!(null), "a picture that went isn't offered");

    // Saved to a file with the job in it: the folder stays with the file.
    let (mut s, job, crop) = unlisted_tag_job("/nonexistent/q6433-saved");
    save_job(&mut s, &job).unwrap_or_else(|e| panic!("{e}"));
    if let Ok(st) = s.state_mut() {
        st.path = Some("/nonexistent/q6433-saved/Sample Floor Plan.cdy".into());
        st.saved = st.doc.clone();
    }
    let q = job.stages.iter().flat_map(|st| st.completeness.iter()).find(|q| q.question.contains("'ZZ'")).cloned();
    let q = q.unwrap_or_else(|| panic!("no ZZ question"));
    assert_eq!(question_value(&job, &q)["crop"], json!(crop.clone()));
    s.execute("close", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    assert!(std::path::Path::new(&crop).is_file(), "the saved job's picture went");
    assert!(super::super::jobtemp::remove(&job.id));
}

#[test]
fn check_rejected_samples_detects_rejection() {
    let mut stage = StageState::new(StageName::Rooms);
    stage.verify.push(Question {
        id: "Q-rooms-1".into(),
        stage: StageName::Rooms,
        question: "Room correct?".into(),
        why: "verify".into(),
        choices: vec!["Correct".into(), "Wrong name".into()],
        evidence: None,
        default: None,
        answer_schema: None,
        answer: Some(json!("Correct")),
        answered_by: Some("agent".into()),
        answered_at: None,
        kind: QuestionKind::Verify,
    });
    assert!(!check_rejected_samples(&stage));

    stage.verify.push(Question {
        id: "Q-rooms-2".into(),
        stage: StageName::Rooms,
        question: "Room correct?".into(),
        why: "verify".into(),
        choices: vec!["Correct".into(), "Wrong name".into()],
        evidence: None,
        default: None,
        answer_schema: None,
        answer: Some(json!("Wrong name")),
        answered_by: Some("agent".into()),
        answered_at: None,
        kind: QuestionKind::Verify,
    });
    assert!(check_rejected_samples(&stage));
}

#[test]
fn a_floor_plan_title_filed_otherwise_is_asked_and_the_answer_makes_it_the_plan() {
    // Q6514: classify listed a sheet titled as a floor plan but filed as notes, on a floor with
    // no floor plan sheet.
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let sheet = json!({"number": "A1.1", "title": "FLOOR PLAN NOTES", "type": "schedule", "level": ""});
    job.index = Some(json!({"sheets": [sheet.clone()]}));
    job.sheets = Some(json!({"sheets": [sheet]}));
    job.sheet_regions = vec![region("A1.1", "", "A", "schedule", 0.0)];
    let f = json!({"sheet": "A1.1", "title": "FLOOR PLAN NOTES", "type": "schedule", "level": "1"});
    let mut q = floor_plan_filed_question(&mut job, &f);
    assert!(q.question.starts_with(FLOOR_PLAN_FILED_QUESTION) && q.question.contains("A1.1") && q.question.contains("Level 1"), "{}", q.question);
    assert_eq!(q.choices, [FLOOR_PLAN_FILED_YES, "Keep it as schedule"]);
    // Auto mode keeps it as filed: the question stays in the report, nothing moves.
    assert_eq!(q.default.as_deref(), Some("Keep it as schedule"));
    q.answer = Some(json!("Keep it as schedule"));
    let (rerun, _) = answer_effect(&mut job, &q).unwrap();
    assert_eq!(rerun, None);
    assert_eq!(job.sheet_regions[0].kind, "schedule");
    // The answer that it is the floor plan files it so, on its floor, and runs the build again.
    q.answer = Some(json!(FLOOR_PLAN_FILED_YES));
    let (rerun, said) = answer_effect(&mut job, &q).unwrap();
    assert_eq!((rerun, said.as_str()), (Some(StageName::Rooms), "sheet A1.1 is the floor plan"));
    assert_eq!((job.sheet_regions[0].kind.as_str(), job.sheet_regions[0].level.as_str()), ("plan", "1"));
    assert_eq!(job.index.as_ref().and_then(|i| i.pointer("/sheets/0/type")).and_then(Value::as_str), Some("plan"));
    assert_eq!(rerun_stage_of(&q), Some(StageName::Rooms));
}

/// Q6037: auto-rejected questions are listed as open.
#[test]
fn auto_rejected_questions_count_as_open() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let qid = job.next_qid(StageName::Classify);
    let q = Question {
        id: qid.clone(),
        stage: StageName::Classify,
        question: "Is this plausible?".into(),
        why: String::new(),
        choices: Vec::new(),
        evidence: None,
        default: Some("Yes".into()),
        answer_schema: None,
        answer: Some(Value::String("Rejected".into())),
        answered_by: Some("auto_guard".into()),
        answered_at: None,
        kind: QuestionKind::Doubt,
    };
    if let Some(st) = job.stage_mut(StageName::Classify) {
        st.questions.push(q);
    }
    let (_automatic, _by_you, rejected, open) = answer_counts(&job);
    assert_eq!(rejected, 1, "one rejected question");
    assert_eq!(open, 0, "no truly unanswered questions");
    // open_questions in status includes rejected.
    let unanswered: usize = job.stages.iter().map(|s| s.unanswered().len()).sum();
    assert_eq!(unanswered + rejected, 1, "open_questions = unanswered + rejected");
}

/// Interactive: doubts and completeness checks wait for an answer, and the first few verify
/// samples (a spot check); the rest take their defaults. Auto: every default is taken.
#[test]
fn an_interactive_job_asks_and_auto_takes_the_defaults() {
    for auto in [false, true] {
        let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
        job.auto = auto;
        ask(&mut job, StageName::Rooms, QuestionKind::Doubt, "label looks like equipment", Some("Keep"));
        ask(&mut job, StageName::Rooms, QuestionKind::Completeness, "anything not counted?", Some("Count is complete"));
        for i in 0..5 {
            ask(&mut job, StageName::Rooms, QuestionKind::Verify, &format!("Room {i} right?"), Some("Correct"));
        }
        let taken = auto_answer(&mut job, StageName::Rooms);
        let open = job.stage(StageName::Rooms).map_or(0, |st| st.unanswered().len());
        if auto {
            assert_eq!((taken, open), (7, 0));
            assert_eq!(answers_value(&job)["note"], "7 answered automatically, 0 by you (auto mode: every question with a default took it)");
        } else {
            assert_eq!((taken, open), (5 - VERIFY_ASKED, 2 + VERIFY_ASKED));
            assert_eq!(answers_value(&job)["mode"], "interactive");
        }
        // Every question is on the worklist; the ones taken by default are resolved.
        let resolved = job.worklist.iter().filter(|w| w.kind == "question" && w.status == "resolved").count();
        assert_eq!((job.worklist.len(), resolved), (7, taken));
    }
}

/// MUST 3: no rooms on architectural plans, or no device symbols on electrical plans, is
/// always asked when someone is there to answer; with no such plans in the set it takes its
/// default as before. Q6668: unattended, its default ("none on these sheets") still builds
/// the model, so the job takes it as an assumption, listed in the report, and goes on.
#[test]
fn a_stage_that_found_nothing_on_its_plans_is_always_asked() {
    for (with_plans, auto) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut s = crate::Session::new();
        let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
        job.auto = auto;
        job.sheets = Some(json!({"sheets": []}));
        job.sheets_loaded = true;
        job.sheet_regions = if with_plans {
            vec![region("A-101", "1", "A", "plan", 0.0), region("E-101", "1", "E", "plan", 200.0), region("A-501", "", "A", "details", 400.0)]
        } else {
            vec![region("M-101", "1", "M", "plan", 0.0)]
        };
        run_rooms(&mut s, &mut job).expect("rooms");
        run_devices(&mut s, &mut job).expect("devices");
        for stage in [StageName::Rooms, StageName::Devices] {
            auto_answer(&mut job, stage);
            let open: Vec<String> = job.stage(stage).map(|st| st.unanswered().iter().map(|q| q.question.clone()).collect()).unwrap_or_default();
            let zero = job.stage(stage).and_then(|st| st.completeness.iter().find(|q| q.question.starts_with("No ")).cloned()).expect("asked");
            let sheet = if stage == StageName::Rooms { "A-101" } else { "E-101" };
            match (with_plans, auto) {
                (true, false) => {
                    assert_eq!(open.len(), 1, "{stage:?}: {open:?}");
                    assert!(open[0].contains(&format!("({sheet})")), "{open:?}");
                    let q = job.next_question().map(|q| question_value(&job, q)).unwrap_or_default();
                    assert_eq!(q["always_asked"], true, "{q}");
                    assert_eq!(q["sheet"], "A-101", "the sheet to look at: {q}");
                }
                (true, true) => {
                    assert!(open.is_empty(), "unattended, the safe default is assumed: {stage:?}: {open:?}");
                    assert_eq!(zero.answered_by.as_deref(), Some(ASSUMED), "{zero:?}");
                    assert_eq!(zero.answer.as_ref().and_then(Value::as_str), zero.default.as_deref());
                    assert!(zero.question.contains(&format!("({sheet})")), "{zero:?}");
                }
                (false, false) => {
                    assert_eq!(open.len(), 1, "attended, asked as any question: {stage:?}: {open:?}");
                    assert!(!job.always_ask.contains(&zero.id), "{zero:?}");
                }
                (false, true) => {
                    assert!(open.is_empty(), "{stage:?}: {open:?}");
                    assert_eq!(zero.answered_by.as_deref(), Some("default"), "no plans: a plain default");
                }
            }
        }
        let assumed = assumed_questions(&job);
        let warned = job_warnings(&job, None).into_iter().find(|w| w["warning"] == "assumed in auto mode");
        if with_plans && auto {
            assert_eq!(assumed.len(), 2, "{assumed:?}");
            assert!(assumed.iter().any(|q| q["stage"] == "rooms" && q["assumed"] == "No room tags on these sheets"), "{assumed:?}");
            let w = warned.expect("the report lists what was assumed");
            assert!(w["detail"].as_str().unwrap_or("").contains("A-101"), "{w}");
            assert_eq!(answers_value(&job)["assumed"], 2);
            // The finding names the plans read and where room names might be.
            let f =
                job.findings.iter().find(|f| f.stage == StageName::Rooms && f.description.starts_with("Rooms stage found 0 rooms")).expect("finding");
            assert!(f.description.contains("(A-101)"), "{f:?}");
            assert!(f.actions.iter().any(|a| a.contains("another architectural sheet")) && f.actions.iter().any(|a| a.contains("stroked")), "{f:?}");
            assert!(!f.blocking, "a finding, never a stop");
        } else {
            assert!(assumed.is_empty() && warned.is_none(), "{assumed:?}");
        }
    }
}

/// Q6668: an always-asked question with no safe default (a plan's scale) still stops an
/// unattended job; the safe-default one beside it is assumed.
#[test]
fn auto_mode_still_stops_on_an_always_asked_question_with_no_safe_default() {
    let mut job = GuidedJob::new("/nonexistent/prints", JobGoal::Bim);
    job.auto = true;
    let mut no_default = || {
        let id = job.next_qid(StageName::Rooms);
        job.always_ask.insert(id.clone());
        id
    };
    let scale = no_default();
    let left_out = no_default();
    let rooms = job.next_qid(StageName::Rooms);
    job.always_ask.insert(rooms.clone());
    job.assume_in_auto.insert(rooms.clone());
    let q = |id: &str, text: &str, default: Option<&str>| Question {
        id: id.into(),
        stage: StageName::Rooms,
        question: text.into(),
        why: String::new(),
        choices: Vec::new(),
        evidence: None,
        default: default.map(str::to_string),
        answer_schema: None,
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Completeness,
    };
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.completeness.push(q(&scale, "Sample plan at what scale?", None));
        st.completeness.push(q(&left_out, "Sample plan: more walls than the storey can hold?", Some("Build as read")));
        st.completeness.push(q(
            &rooms,
            "No rooms read on the architectural plans (P-1). Are there room tags on them?",
            Some("No room tags on these sheets"),
        ));
    }
    assert_eq!(auto_answer(&mut job, StageName::Rooms), 1);
    let open: Vec<String> = job.stage(StageName::Rooms).map(|st| st.unanswered().iter().map(|q| q.id.clone()).collect()).unwrap_or_default();
    assert_eq!(open, vec![scale, left_out], "no default, or a default not marked safe: still asked");
    assert_eq!(assumed_questions(&job).len(), 1);
    assert!(job.always_ask.contains(&rooms) && job.assume_in_auto.contains(&rooms), "the sets are kept");
}

/// A stage run again asks its questions again: the same ones keep their id and answer; an
/// answered one it no longer asks is kept; an open one it no longer asks leaves the worklist.
#[test]
fn answers_carry_over_when_a_stage_runs_again() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let same = ask(&mut job, StageName::Rooms, QuestionKind::Verify, "Room 101 right?", Some("Correct"));
    let gone = ask(&mut job, StageName::Rooms, QuestionKind::Verify, "Room 102 right?", Some("Correct"));
    let open = ask(&mut job, StageName::Rooms, QuestionKind::Doubt, "Room 103 looks like equipment", None);
    sync_worklist(&mut job);
    for st in job.stages.iter_mut().filter(|st| st.name == StageName::Rooms) {
        st.status = StageStatus::Paused;
        st.result = Some(json!({"count": 3}));
        for q in st.verify.iter_mut() {
            q.answer = Some(json!("Not a room"));
            q.answered_by = Some("agent".into());
        }
    }
    job.add_finding(StageName::Rooms, "a finding", "test", 2, Vec::new(), None, false);
    let reset = reset_from(&mut job, StageName::Rooms);
    assert_eq!(reset.len(), 1);
    assert_eq!(reset[0].1.get("count"), Some(&json!(3)));
    assert!(job.findings.is_empty(), "the re-run finds its findings again");
    // The re-run asks about room 101 again, and a new question.
    let new_same = ask(&mut job, StageName::Rooms, QuestionKind::Verify, "Room 101 right?", Some("Correct"));
    let fresh = ask(&mut job, StageName::Rooms, QuestionKind::Verify, "Room 104 right?", Some("Correct"));
    sync_worklist(&mut job);
    carry_answers(&mut job, StageName::Rooms);
    sync_worklist(&mut job);
    let st = job.stage(StageName::Rooms).expect("rooms");
    let q = st.verify.iter().find(|q| q.question == "Room 101 right?").expect("asked again");
    assert_eq!((q.id.as_str(), q.answer.clone()), (same.as_str(), Some(json!("Not a room"))));
    assert!(st.verify.iter().any(|q| q.id == gone && q.answer.is_some()), "kept, answered");
    assert!(st.verify.iter().any(|q| q.id == fresh && q.answer.is_none()));
    let ids: Vec<&str> = job.worklist.iter().map(|w| w.id.as_str()).collect();
    assert!(!ids.contains(&open.as_str()) && !ids.contains(&new_same.as_str()), "{ids:?}");
    assert!(ids.contains(&same.as_str()) && ids.contains(&fresh.as_str()), "{ids:?}");
    let changes = digest_changes(StageName::Rooms, &reset[0].1, &digest(&json!({"count": 2})));
    assert_eq!(changes, vec![json!({"stage": "rooms", "what": "count", "before": 3, "after": 2})]);
}

#[test]
fn level_answers_take_an_elevation_and_a_name() {
    assert_eq!(parse_elevation("12'-6\""), Some(12.5));
    assert_eq!(parse_elevation("0'-0\""), Some(0.0));
    assert_eq!(parse_elevation("0"), Some(0.0));
    assert_eq!(parse_elevation("-4'-0\""), Some(-4.0));
    assert_eq!(parse_elevation("EL. 112'-0\""), Some(112.0));
    assert_eq!(parse_elevation("112.5 ft"), Some(112.5));
    for bad in ["", "Level 2", "Correct", "high", "-", "99999999"] {
        assert_eq!(parse_elevation(bad), None, "{bad}");
    }
    let at = |e: f64| Some(LevelAnswer { elevation_ft: Some(e), ..LevelAnswer::default() });
    let yes = Some(LevelAnswer { confirmed: true, ..LevelAnswer::default() });
    assert_eq!(level_answer(&json!("Correct")), yes);
    assert_eq!(level_answer(&json!("Yes, \"2\"")), yes);
    assert_eq!(level_answer(&json!("14'-0\"")), at(14.0));
    assert_eq!(level_answer(&json!("Wrong elevation: 14'-0\"")), at(14.0));
    assert_eq!(level_answer(&json!({"elevation_ft": 14.5})), at(14.5));
    assert_eq!(level_answer(&json!({"elevation_ft": "14'-6\""})), at(14.5));
    let named = |n: &str, e: Option<f64>| Some(LevelAnswer { elevation_ft: e, name: Some(n.into()), confirmed: false });
    assert_eq!(level_answer(&json!("Wrong name: Mezzanine")), named("Mezzanine", None));
    assert_eq!(level_answer(&json!("Mezzanine at 14'-0\"")), named("Mezzanine", Some(14.0)));
    assert_eq!(level_answer(&json!({"name": "Mezzanine", "elevation_ft": 14})), named("Mezzanine", Some(14.0)));
    // A choice that says neither, or nonsense: no level answer.
    for none in [json!("Wrong elevation"), json!("Different name"), json!("Not a level"), json!({"x": 1}), json!(3), json!({"name": ""})] {
        assert_eq!(level_answer(&none), None, "{none}");
    }
}

#[test]
fn a_question_says_what_an_answer_runs_again() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    let id = ask(&mut job, StageName::Rooms, QuestionKind::Verify, "Room 101 'OFFICE' right?", Some("Correct"));
    let q = job.stage(StageName::Rooms).and_then(|st| st.verify.first()).cloned().expect("q");
    assert_eq!(q.id, id);
    // The rooms stage hasn't run: the answer is read when it does.
    assert_eq!(if_changed(&job, &q)["applies_to"], "rooms");
    for (name, ms) in [(StageName::Rooms, 98_400), (StageName::Devices, 3_100)] {
        if let Some(st) = job.stage_mut(name) {
            st.status = StageStatus::Done;
            st.elapsed_ms = Some(ms);
        }
    }
    let v = if_changed(&job, &q);
    assert_eq!((v["reruns"].clone(), v["about_s"].as_f64()), (json!(["rooms", "devices"]), Some(102.0)), "{v}");
    assert!(v["note"].as_str().is_some_and(|n| n.contains("about 102 s")), "{v}");
    // A question nothing re-reads.
    let other = ask(&mut job, StageName::Takeoff, QuestionKind::Doubt, "Totals look right?", Some("Yes"));
    let q = job.stage(StageName::Takeoff).and_then(|st| st.questions.iter().find(|q| q.id == other)).cloned().expect("q");
    assert!(if_changed(&job, &q).is_null());
}

#[test]
fn is_room_like_name_rejects_junk() {
    // Good room names.
    assert!(is_room_like_name("101"));
    assert!(is_room_like_name("LOBBY"));
    assert!(is_room_like_name("GUEST ROOM"));
    assert!(is_room_like_name("ELECTRICAL ROOM"));
    assert!(is_room_like_name("101A"));
    assert!(is_room_like_name("BATHROOM 3"));
    // Junk names from the real prints.
    assert!(!is_room_like_name("WALL"));
    assert!(!is_room_like_name("TPO ROOFING"));
    assert!(!is_room_like_name("HEIGHT"));
    assert!(!is_room_like_name("APPLICABLE."));
    assert!(!is_room_like_name("CEILING"));
    assert!(!is_room_like_name("FLOOR"));
    assert!(!is_room_like_name("SLAB"));
    assert!(!is_room_like_name("TYP"));
    assert!(!is_room_like_name(""));
    assert!(!is_room_like_name("CMU"));
}

/// Q6021 MUST 1: auto mode rejects rooms at 0 sf or with junk names.
#[test]
fn auto_guard_rejects_implausible_rooms() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.auto = true;
    // Good room: 350 sf, real name.
    room_verify(&mut job, "GUEST ROOM", "101", 350.0);
    // Bad room: 0 sf.
    room_verify(&mut job, "GUEST ROOM", "102", 0.0);
    // Bad room: junk name.
    room_verify(&mut job, "WALL", "103", 50.0);
    // Bad room: junk name AND 0 sf.
    room_verify(&mut job, "TPO ROOFING", "104", 0.0);

    let taken = auto_answer(&mut job, StageName::Rooms);
    assert_eq!(taken, 4, "all 4 should be answered (1 accepted + 3 rejected)");

    let st = job.stage(StageName::Rooms).expect("rooms stage");
    let accepted: Vec<_> = st.verify.iter().filter(|q| q.answered_by.as_deref() == Some("default")).collect();
    let rejected: Vec<_> = st.verify.iter().filter(|q| q.answered_by.as_deref() == Some("auto_guard")).collect();
    assert_eq!(accepted.len(), 1, "only the good room accepted");
    assert_eq!(rejected.len(), 3, "3 junk rooms rejected");
    assert!(accepted[0].question.contains("101"), "room 101 accepted");
    for q in &rejected {
        assert_eq!(q.answer.as_ref().and_then(Value::as_str), Some("Rejected"));
    }

    let (auto_count, _, rej_count, _) = answer_counts(&job);
    assert_eq!((auto_count, rej_count), (1, 3));
}

/// Q6021 MUST 1: auto mode rejects unknown device "skip" defaults.
#[test]
fn auto_guard_rejects_unknown_device_skip() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.auto = true;
    // A regular completeness question (not "skip") is accepted.
    ask(&mut job, StageName::Devices, QuestionKind::Completeness, "I counted 5 duplex receptacles. Any uncounted?", Some("Count is complete"));
    // Unknown symbol questions default "skip" are rejected.
    device_unknown(&mut job, "XY", 10);
    device_unknown(&mut job, "QQ", 4);

    let taken = auto_answer(&mut job, StageName::Devices);
    assert_eq!(taken, 3);

    let st = job.stage(StageName::Devices).expect("devices stage");
    let all_comp: Vec<_> = st.completeness.iter().collect();
    // First: "Count is complete" → accepted.
    assert_eq!(all_comp[0].answered_by.as_deref(), Some("default"));
    // XY and QQ: rejected.
    assert_eq!(all_comp[1].answered_by.as_deref(), Some("auto_guard"));
    assert_eq!(all_comp[2].answered_by.as_deref(), Some("auto_guard"));
}

/// Q6021 MUST 3: auto-guard rejections appear in the warnings.
#[test]
fn auto_guard_rejections_show_in_warnings() {
    let mut job = GuidedJob::new("/tmp/prints", JobGoal::Bim);
    job.auto = true;
    room_verify(&mut job, "WALL", "999", 0.0);
    auto_answer(&mut job, StageName::Rooms);
    // Mark everything done/skipped.
    for st in &mut job.stages {
        if st.status == StageStatus::Pending || st.status == StageStatus::Paused {
            st.status = StageStatus::Skipped;
        }
    }
    if let Some(st) = job.stage_mut(StageName::Rooms) {
        st.status = StageStatus::Done;
        st.result = Some(json!({"count": 1, "rooms": [{"name": "WALL"}]}));
    }

    let warnings = job_warnings(&job, None);
    assert!(warnings.iter().any(|w| w["warning"] == "auto-guard rejections"), "expected auto-guard warning: {warnings:?}");
}
