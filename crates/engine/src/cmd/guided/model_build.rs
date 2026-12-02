//! The model build stage's other steps: fire protection, buildings, inventory and forms, scope,
//! products, misplaced and submittals, identity, the architect's objects, fill-in and fire alarm
//! (the driver and its steps are in bim_build*.rs).

use super::*;
use cadaddy_mepfix::key;

/// The requirements pass on the built model (Q6619): each object kind's requirements over its
/// objects, the objects the documents leave open completed by the build's proposals (marked
/// unsure) and raised as RFIs in the spec; the measure goes in the stage's result and the job.
pub(super) fn requirements_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) {
    let sp = super::bspec::current(s, "bim_build").ok().filter(|(_, stored)| *stored).map(|(sp, _)| sp);
    let Ok(d) = s.doc() else { return };
    let ev = super::requirements::evaluate(d, sp.as_ref());
    let mut measured = super::requirements::summary(&ev);
    match super::requirements::apply(s, &ev) {
        Ok(n) => measured["proposals_written"] = json!(n),
        Err(e) => measured["error"] = json!(e.to_string()),
    }
    progress_line(&format!(
        "  requirements: {} of {} ran over {} objects, {} open, {} RFIs",
        measured["ran"], measured["requirements"], measured["objects_checked"], measured["open_objects"], measured["findings"]
    ));
    result["requirements"] = measured.clone();
    job.requirements = Some(measured);
}

/// The documents checked against each other on the built model (Q6648): the job's sheets in the
/// drawing, its sections, details and notes read again from its PDFs and the fire protection
/// shop drawings among its submittals ([`super::doccheck`]); each conflict goes into the spec as
/// an RFI with the corrected value the field would build, the measure into the stage's result.
pub(super) fn documents_step(s: &mut Session, job: &GuidedJob, result: &mut Value) {
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return };
    let Ok(d) = s.doc() else { return };
    let mut pages = super::doccheck::drawing_pages(d, &sp);
    let held = pages.len();
    let ra = &super::doccheck::rules().read_again;
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let field = |number: &str, k: &str| -> String {
        classified
            .iter()
            .find(|c| c.get("number").and_then(Value::as_str).is_some_and(|x| x.trim().eq_ignore_ascii_case(number)))
            .and_then(|c| c.get(k).and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    // The set's sections, details and notes (no plan sheet holds them), read again.
    let have: BTreeSet<String> = pages.iter().map(|p| p.sheet.clone()).collect();
    let rank = |_: &str, _: &str, kind: &str, title: &str| {
        let up = title.to_ascii_uppercase();
        (ra.kinds.iter().any(|k| kind.contains(k.as_str())) || ra.title_words.iter().any(|w| up.contains(w.as_str()))).then_some(0u8)
    };
    for (number, pd) in sheet_pages_ranked(job, &rank, false, ra.max_pages, &have) {
        let disc =
            Some(field(&number, "discipline")).filter(|x| !x.is_empty()).unwrap_or_else(|| cadaddy_mepfix::sheet_facts::discipline_of(&number));
        pages.push(super::doccheck::file_page(&number, &disc, &field(&number, "title"), &pd, &sp));
    }
    let again = pages.len() - held;
    // The fire protection shop drawings among the submittals: the sprinkler design's own pages.
    let mut shop = 0usize;
    if let Some(read_pdf) = super::file::io().and_then(|h| h.read_pdf) {
        for f in super::printfp::shop_drawing_files(&fp_submittals(job), &job.pdfs_path) {
            if shop >= ra.max_shop_drawing_pages {
                break;
            }
            let Ok(bytes) = crate::readfile::read(&f) else { continue };
            let name: String =
                std::path::Path::new(&f).file_stem().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string()).chars().take(60).collect();
            let mut count = 1usize;
            let mut n = 1usize;
            while n <= count && shop < ra.max_shop_drawing_pages {
                let Ok((pd, rep)) = read_pdf(&bytes, &json!({"page": n, "text": true, "images": false, "layout": false, "markups": false})) else {
                    break;
                };
                if n == 1 {
                    count = rep.get("pages").and_then(Value::as_u64).map_or(1, |p| usize::try_from(p).unwrap_or(1));
                }
                pages.push(super::doccheck::file_page(&format!("{name} p.{n}"), "FP", "", &pd, &sp));
                shop += 1;
                n += 1;
            }
        }
    }
    let rooms = s.doc().map(|d| super::doccheck::model_rooms(d, &sp)).unwrap_or_default();
    let rep = super::doccheck::check(&pages, &rooms, &sp);
    let mut v = rep.json();
    v["pages_in_drawing"] = json!(held);
    v["pages_read_again"] = json!(again);
    v["shop_drawing_pages"] = json!(shop);
    match super::doccheck::apply(s, &rep) {
        Ok(n) => v["written"] = json!(n),
        Err(e) => v["error"] = json!(e.to_string()),
    }
    progress_line(&format!(
        "  documents against each other: {} pages ({held} in the drawing, {again} read again, {shop} shop drawing), {} of {} checks ran, {} conflicts",
        rep.pages, v["ran"], v["checks"], v["findings"]
    ));
    result["documents"] = v;
}

/// The files read for fire protection: the submittals and the sprinkler shop drawings an answer
/// took from the project's folder (Q6739).
pub(super) fn fp_submittals(job: &GuidedJob) -> Vec<String> {
    let mut v = job.submittals.clone();
    v.extend(job.sprinkler_files.iter().filter(|f| !job.submittals.contains(f)).cloned());
    v
}

/// What the documents say of the building's sprinklers (Q6739).
pub(super) enum SprinklersSaid {
    /// Sprinklers required: by what (the code sheet's text, else the specification's section),
    /// and the code sheet's note that they are a deferred submittal.
    Required {
        by: String,
        deferred: Option<String>,
    },
    /// The code sheet says the building is not sprinklered.
    NotSprinklered {
        by: String,
    },
    Unknown,
}

/// The question that offers the sprinkler shop drawings found in the project's folder.
pub(super) const SPRINKLER_OFFER_QUESTION: &str = "Sprinkler shop drawings found in the project folder";
pub(super) const READ_OFFERED: &str = "Read them for the sprinklers";
pub(super) const LEAVE_FP_OUT: &str = "Leave fire protection out";

impl SprinklersSaid {
    pub(super) fn to_json(&self) -> Value {
        match self {
            Self::Required { by, deferred } => json!({"required": true, "by": by, "deferred_submittal": deferred}),
            Self::NotSprinklered { by } => json!({"required": false, "by": by}),
            Self::Unknown => json!({"required": Value::Null, "by": "neither the code sheet nor the specification says"}),
        }
    }

    /// The input the job is missing when sprinklers are required and nothing draws them.
    pub(super) fn missing_input(&self, offered: &[String]) -> Option<Value> {
        let Self::Required { by, deferred } = self else { return None };
        Some(json!({
            "input": "sprinkler shop drawings",
            "trade": "fire protection",
            "required_by": by,
            "deferred_submittal": deferred,
            "offered": offered,
        }))
    }
}

/// Whether the documents require sprinklers (Q6739): the code-analysis sheet's word for it (the
/// general sheets', else the architectural ones': the first that gives a construction type, as
/// [`code_sheet`]), else a sprinkler section among the job's specifications; and a deferred-
/// submittal note naming the sprinklers on any of the sheets read for it.
pub(super) fn sprinklers_said(job: &GuidedJob) -> SprinklersSaid {
    let mut code: Option<(String, Option<(bool, String, Option<String>)>)> = None;
    let mut deferred: Option<String> = None;
    for disc in ["G", "A"] {
        for (number, sub) in non_plan_pages(job, disc) {
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            if deferred.is_none() {
                deferred = super::printfp::deferred_note(&texts).map(|d| format!("{number}: {d}"));
            }
            if code.is_none() {
                let words = super::valueeng::reading_order(texts);
                if super::valueeng::construction_type(&words).is_some() {
                    code = Some((number, super::valueeng::sprinklered(&words)));
                }
            }
        }
        if code.is_some() {
            break;
        }
    }
    match code {
        Some((number, Some((false, text, _)))) => SprinklersSaid::NotSprinklered { by: format!("{number}: {text}") },
        Some((number, Some((true, text, standard)))) => {
            let by = match standard.filter(|st| !text.to_ascii_uppercase().contains(st.as_str())) {
                Some(st) => format!("{number}: {text} ({st})"),
                None => format!("{number}: {text}"),
            };
            SprinklersSaid::Required { by, deferred }
        }
        _ => match super::printfp::spec_names_sprinklers(&job_specs(job)) {
            Some(section) => SprinklersSaid::Required { by: format!("specification section {section}"), deferred },
            None => SprinklersSaid::Unknown,
        },
    }
}

/// What the fire protection read leaves to say (Q6497): no source at all (the trade is missing,
/// not silently empty: for a sprinklered building the input it needs, Q6739), shop-drawing pages
/// no floor plan could take, and head tables the heads counted on their page don't agree with.
/// The sprinkler shop drawings found in the project's folder and not given are offered.
pub(super) fn fire_protection_findings(job: &mut GuidedJob, fp: &super::printfp::FpRead, said: &SprinklersSaid, offered: &[String]) {
    if fp.missing() {
        let looked = if fp.files.is_empty() {
            "no submittal file named for fire protection was given or found beside the prints".to_string()
        } else {
            format!("{} fire protection submittal file(s) were read and none holds a sprinkler plan page", fp.files.len())
        };
        let others = if fp.other_trade_pages.is_empty() {
            String::new()
        } else {
            format!(
                "; {} page(s) naming fire protection are another trade's sheets and were not read as sprinkler plans ({})",
                fp.other_trade_pages.len(),
                fp.other_trade_pages.iter().take(8).cloned().collect::<Vec<_>>().join(", ")
            )
        };
        let name = |f: &String| std::path::Path::new(f).file_name().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string());
        let mut actions = vec!["Give the sprinkler shop drawings (job.start {submittals: [file or folder]})".to_string()];
        if !offered.is_empty() {
            actions.push(format!(
                "Read the sprinkler shop drawings found in the project folder: {}",
                offered.iter().map(name).collect::<Vec<_>>().join("; ")
            ));
        }
        match said {
            SprinklersSaid::Required { by, deferred } => {
                let deferred = deferred.as_ref().map(|d| format!(" and a deferred submittal ({d})")).unwrap_or_default();
                job.add_finding(
                    StageName::MepRead,
                    "Sprinkler shop drawings needed: the building is sprinklered and no fire protection drawing was given, so no sprinkler heads or pipe are modelled",
                    &format!(
                        "the documents require sprinklers ({by}){deferred}; the set has no fire protection (FP) plan and {looked}{others}. No head or pipe is built from another trade's drawings"
                    ),
                    3,
                    actions,
                    None,
                    false,
                );
            }
            SprinklersSaid::NotSprinklered { by } => {
                job.add_finding(
                    StageName::MepRead,
                    "No fire protection modelled: the code sheet says the building is not sprinklered",
                    &format!("{by}; the set has no fire protection (FP) plan and {looked}{others}"),
                    1,
                    Vec::new(),
                    None,
                    false,
                );
            }
            SprinklersSaid::Unknown => {
                actions.push("Or confirm the building is not sprinklered".into());
                job.add_finding(
                    StageName::MepRead,
                    "No fire protection in the documents: no sprinkler heads or pipe are modelled",
                    &format!(
                        "the set has no fire protection (FP) plan and {looked}{others}; a sprinklered building's fire protection is often a deferred submittal drawn only on the sprinkler shop drawings"
                    ),
                    2,
                    actions,
                    None,
                    false,
                );
            }
        }
        // The files the project's folder holds, offered: read only when the answer says so.
        if !offered.is_empty() && !matches!(said, SprinklersSaid::NotSprinklered { .. }) {
            let qid = job.next_qid(StageName::MepRead);
            let q = Question {
                id: qid,
                stage: StageName::MepRead,
                question: format!(
                    "{SPRINKLER_OFFER_QUESTION} and not given to the job: {} — read them for the sprinkler heads and pipe?",
                    offered.iter().map(name).collect::<Vec<_>>().join("; ")
                ),
                why: "no fire protection plan or sprinkler shop drawing was given; these files name fire protection".into(),
                choices: vec![READ_OFFERED.into(), LEAVE_FP_OUT.into()],
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: None,
                    values: Some(json!({"offered": offered})),
                    handles: Vec::new(),
                    tiled_crops: None,
                    leftovers: Vec::new(),
                }),
                default: Some(LEAVE_FP_OUT.into()),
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
    }
    if !fp.unplaced.is_empty() {
        let pages: Vec<String> = fp.unplaced.iter().take(20).map(|(p, why)| format!("{p}: {why}")).collect();
        job.add_finding(
            StageName::MepRead,
            &format!("{} sprinkler shop-drawing page(s) could not be put onto a floor plan", fp.unplaced.len()),
            &format!("their heads and pipe are not modelled: {}", pages.join("; ")),
            2,
            vec!["Check that the shop drawings print the room numbers of the architectural plans".into()],
            None,
            false,
        );
    }
    let differs: Vec<String> = fp
        .sources
        .iter()
        .filter(|x| x.table_differs)
        .take(40)
        .map(|x| {
            let rows: Vec<String> = x.table.iter().filter(|(_, n, c)| n != c).map(|(l, n, c)| format!("{l}: table {n}, drawn {c}")).collect();
            format!("{} ({})", x.source, rows.join(", "))
        })
        .collect();
    if !differs.is_empty() {
        job.add_finding(
            StageName::MepRead,
            &format!("Sprinkler heads drawn differ from the head table on {} page(s)", differs.len()),
            &format!("the model has the heads as drawn; the table's counts are beside them: {}", differs.join("; ")),
            1,
            vec!["Check the shop drawing's head table against its plan".into()],
            None,
            false,
        );
    }
}

/// Run the BIM build stage (MUST 1).
/// Must draft/store the building spec itself (bspec.draft store) before building.
/// One `job N/M bim_build: <step> done in X s` line per sub-step of the build, so a slow step
/// shows where it is (Q6033: on Windows the stage ran for an hour without a line).
/// Several buildings from one set of plans (Q6292): the buildings the plans' titles name, each
/// placed (the first where the plans draw it, the others by the site plan's labels or side by
/// side), and the model built once per building ([`super::buildings`]). Nothing when the titles
/// name fewer than two.
pub(super) fn buildings_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) -> Result<()> {
    use super::buildings as bl;
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let title_of = |n: &str| {
        let base = |x: &str| x.split('/').next().unwrap_or(x).trim().to_string();
        classified
            .iter()
            .find(|c| base(c.get("number").and_then(Value::as_str).unwrap_or("")).eq_ignore_ascii_case(n))
            .and_then(|c| c.get("title").and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    // One entry per sheet (a several-view sheet's regions share it).
    let mut regions: Vec<&SheetRegion> = Vec::new();
    for r in job.sheet_regions.iter().take(MAX_SHEET_LINKS) {
        if !regions.iter().any(|x| x.number.eq_ignore_ascii_case(&r.number)) && r.rect.iter().all(|v| v.is_finite()) {
            regions.push(r);
        }
    }
    let site = |r: &SheetRegion| r.not_built.to_ascii_lowercase().contains("site") || r.kind.to_ascii_lowercase().contains("site");
    let plan = |r: &SheetRegion| {
        let k = r.kind.to_ascii_lowercase();
        k.ends_with("plan") || k == "rcp"
    };
    let rects: Vec<[f64; 4]> = regions.iter().map(|r| r.area.unwrap_or(r.rect)).collect();
    let lines = bl::text_lines(s.doc()?, &rects);
    let empty = Vec::new();
    let sheets: Vec<bl::SheetTitles> = regions
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mut titles = vec![title_of(&r.number)];
            titles.extend(lines.get(i).unwrap_or(&empty).iter().map(|l| l.0.clone()).filter(|t| bl::title_like(t)));
            bl::SheetTitles { number: r.number.clone(), plan: plan(r), site: site(r), titles }
        })
        .collect();
    let set = bl::read_set(&sheets);
    if !set.several() {
        return Ok(());
    }
    // A floor plan per building (different footprints) is not one plan standing for several:
    // the levels take one architectural plan each, so those are left as they are, and said.
    let arch_named: BTreeMap<&str, &Vec<String>> = regions
        .iter()
        .filter(|r| r.discipline.eq_ignore_ascii_case("A") && plan(r) && r.not_built.is_empty())
        .filter_map(|r| set.sheets.get(&r.number).map(|v| (r.number.as_str(), v)))
        .filter(|(_, v)| v.len() == 1)
        .collect();
    let own_plans: BTreeSet<&String> = arch_named.values().filter_map(|v| v.first()).collect();
    if own_plans.len() > 1 {
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "The set has a floor plan for each of {} buildings ({}): they are built on one level, not as separate buildings",
                own_plans.len(),
                own_plans.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
            ),
            &format!(
                "architectural plans naming one building each: {}",
                arch_named.iter().map(|(k, v)| format!("{k} = {}", v.join(", "))).collect::<Vec<_>>().join("; ")
            ),
            3,
            vec!["Build each building's plans as a job of its own until separate footprints are supported".into()],
            None,
            false,
        );
        return Ok(());
    }
    let (mut sp, true) = super::bspec::current(s, "bim_build")? else { return Ok(()) };
    let site_lines: Vec<(String, Vec<(String, cadaddy_geom::Vec2)>)> =
        regions.iter().enumerate().filter(|(_, r)| site(r)).map(|(i, r)| (r.number.clone(), lines.get(i).cloned().unwrap_or_default())).collect();
    let labels = bl::site_labels(&site_lines, &set.names);
    let list = bl::place(&set, bl::footprint_ft(s.doc()?, &sp), &labels);
    sp.buildings = bl::to_spec(&set, list);
    // The site's sheets (Q6643): what is built from one is placed once, never copied with a building.
    sp.buildings.site_sheets = regions.iter().filter(|r| site(r)).map(|r| r.number.clone()).collect();
    let done = bl::apply(s.doc_mut()?, &mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    let report = done.to_json(&sp);
    progress_line(&format!(
        "  buildings: {} from one set of plans ({}): {} elements copied, {} moved to their own building, {} stand for every building, {} the site's (placed once); sheets naming buildings {}; site sheets {}",
        sp.buildings.list.len(),
        sp.buildings
            .list
            .iter()
            .map(|b| format!("{} {} {:?} ft", b.name, b.place, b.offset_ft.map(super::printmep::r1)))
            .collect::<Vec<_>>()
            .join("; "),
        done.copied,
        done.moved,
        done.shared,
        done.site,
        json!(sp.buildings.sheets),
        json!(sp.buildings.site_sheets)
    ));
    let unnamed: Vec<String> = regions
        .iter()
        .filter(|r| plan(r) && !site(r) && r.not_built.is_empty() && !set.sheets.contains_key(&r.number))
        .map(|r| r.number.clone())
        .collect();
    job.add_finding(
        StageName::BimBuild,
        &format!(
            "One set of plans for {} buildings ({}): the model is built once per building",
            sp.buildings.list.len(),
            bl::names_of(&sp.buildings.list).join(", ")
        ),
        &format!(
            "titles naming buildings: {}; plans naming none stand for every building: {}; places: {}",
            sp.buildings.sheets.iter().map(|(k, v)| format!("{k} = {}", v.join(" & "))).collect::<Vec<_>>().join("; "),
            if unnamed.is_empty() { "none".to_string() } else { unnamed.join(", ") },
            sp.buildings.list.iter().map(|b| format!("{}: {} ({})", b.name, b.place, b.basis)).collect::<Vec<_>>().join("; ")
        ),
        2,
        vec!["Check each building's place against the site plan; model.buildings places them again after an edit to the spec's `buildings`".into()],
        None,
        false,
    );
    result["buildings"] = report;
    Ok(())
}

/// The plan-tag rows the devices stage read ([`GuidedJob::plan_tag_fixtures`], Q6916) for the
/// BIM build, the fates of their marks noted (the build's fates start afresh): each fixture
/// built, each tag left out. A mark the building spec schedules by now (the equipment schedules
/// the build reads after the devices stage) is that equipment's: its inferred fixtures are left
/// out of the devices, said so, and its row dropped.
pub(super) fn plan_tag_rows_for_build(s: &Session, job: &mut GuidedJob) -> TagPrefixRows {
    let mut rows = TagPrefixRows::from_job(&job.plan_tag_fixtures);
    if rows.rows.is_empty() {
        return rows;
    }
    let scheduled = super::bspec::current(s, "bim_build").map(|(sp, _)| spec_scheduled_marks(&sp)).unwrap_or_default();
    let gone: BTreeSet<String> = rows.rows.iter().map(|r| r.tag.clone()).filter(|t| scheduled.contains(&t.trim().to_ascii_uppercase())).collect();
    if !gone.is_empty() {
        let is_gone = |dv: &super::readers::ReadDevice| super::plumbing_kind(dv) && dv.made == "inferred" && gone.contains(&dv.tag);
        let handles: Vec<(String, String)> = job.devices.iter().filter(|dv| is_gone(dv)).map(|dv| (dv.handle.clone(), dv.tag.clone())).collect();
        job.devices.retain(|dv| !is_gone(dv));
        for (h, tag) in &handles {
            fate(
                job,
                h,
                MarkFate::not_object(&format!("{tag} is a mark the equipment schedules list: that equipment, not a fixture its letters name")),
            );
        }
        rows.rows.retain(|r| !gone.contains(&r.tag));
        rows.basis.retain(|t, _| !gone.contains(t));
        rows.sheets.retain(|t, _| !gone.contains(t));
        progress_line(&format!(
            "  plumbing fixture tags the equipment schedules list, left to that equipment: {} tags, {} fixtures out of the devices",
            gone.len(),
            handles.len()
        ));
    }
    let built: Vec<(String, String)> = job
        .devices
        .iter()
        .filter(|dv| super::plumbing_kind(dv))
        .filter_map(|dv| rows.basis.get(&dv.tag).map(|why| (dv.handle.clone(), format!("a plumbing fixture tag ({}): {why}", dv.tag))))
        .collect();
    for (h, why) in &built {
        fate(job, h, MarkFate::object("plumbing fixture", why));
    }
    let left = job.plan_tag_left.clone();
    for [handle, kept, why] in &left {
        let f = if kept.is_empty() { MarkFate::not_object(why) } else { MarkFate::duplicate("plumbing fixture", kept, why) };
        fate(job, handle, f);
    }
    rows
}

/// Most marks the build notes a fate for.
pub(super) const MAX_FATES: usize = 500_000;

/// Note what the build did with a mark it read (by its handle, hex; none: nothing to note).
pub(super) fn fate(job: &mut GuidedJob, handle: &str, f: MarkFate) {
    let h = handle.trim();
    if !h.is_empty() && job.mark_fates.len() < MAX_FATES {
        job.mark_fates.insert(h.to_ascii_uppercase(), f);
    }
}

/// The fire alarm shop drawings among the job's submittals onto its devices ([`super::fashop`]):
/// each plan laid onto its level by its room numbers, its appliances in the place of the design
/// plans' notification devices there; the design devices it shows nothing near left out as
/// review items; the legend's quantities checked. Said in the job's log and findings.
pub(super) fn fa_shop_step(s: &Session, job: &mut GuidedJob, devices: &mut Vec<super::readers::ReadDevice>) -> SprinklerFa {
    let clock = web_time::Instant::now();
    let (shops, unread) = super::fashop::read_files(&job.submittals);
    for (f, e) in &unread {
        progress_line(&format!("  fire alarm shop drawings: {f} not read: {e}"));
    }
    if shops.is_empty() {
        return SprinklerFa::default();
    }
    // The inputs its points lists give the sprinkler switches, and the switches its plans draw
    // (each an input too, by its address), for the supervision step (Q6811).
    let mut sprinkler = SprinklerFa { inputs: shops.iter().flat_map(|x| x.sprinkler_inputs.iter().cloned()).collect(), drawn: Vec::new() };
    for shop in &shops {
        for plan in &shop.plans {
            for dv in &plan.devices {
                let Some((kind, _)) = dv.row.and_then(|r| shop.legend.get(r)).and_then(super::fashop::LegendRow::kind) else { continue };
                if !matches!(kind, "tamper_switch" | "flow_switch") {
                    continue;
                }
                let level = if plan.level.is_empty() { String::new() } else { super::printmep::level_name(&plan.level) };
                let address = if dv.address.is_empty() { format!("{} p{} {kind}", shop.doc, plan.page) } else { dv.address.to_ascii_uppercase() };
                sprinkler.drawn.push((kind.to_string(), level.clone(), address.clone()));
                if !sprinkler.inputs.iter().any(|i| i.address == address) {
                    sprinkler.inputs.push(super::fpsupervise::FaInput {
                        address,
                        text: kind.replace('_', " "),
                        tamper: kind == "tamper_switch",
                        flow: kind == "flow_switch",
                        level,
                        source: format!("{} p{}", shop.doc, plan.page),
                    });
                }
            }
        }
    }
    let upf = super::bspec::current(s, "bim_build").ok().map(|(sp, _)| sp.units_per_foot).filter(|u| u.is_finite() && *u > 0.0).unwrap_or(12.0);
    let rooms: Vec<super::fashop::ModelRoom> = job_rooms(job)
        .into_iter()
        .filter(|(_, _, o, n)| !n.trim().is_empty() && !o.is_empty())
        .map(|(_, level, outline, number)| {
            let n = outline.len() as f64;
            let sum = outline.iter().fold(cadaddy_geom::Vec2::new(0.0, 0.0), |a, q| a + *q);
            super::fashop::ModelRoom { number, level, at: cadaddy_geom::Vec2::new(sum.x / n, sum.y / n) }
        })
        .collect();
    let done = super::fashop::apply(&shops, &rooms, devices, upf);
    for (h, why) in &done.left_out {
        fate(job, h, MarkFate::left_out("fire alarm device", super::inventory::NOT_BUILT, why));
    }
    progress_line(&format!(
        "  fire alarm shop drawings {:?}: {} appliances and {} other devices read; plans laid on {:?}; not laid {:?}; appliances: {} design devices superseded, {} added, {} design devices left out for review; other devices: {} took a design device's place ({} of them given their loop address, {} retyped {:?}), {} added from the shop drawings, {} design fire alarm devices with no shop device near kept; by kind {:?}; legend, riser and plans differ {:?} ({:.1} s)",
        done.docs,
        shops.iter().map(super::fashop::FaShop::appliances).sum::<usize>(),
        shops.iter().map(super::fashop::FaShop::devices).sum::<usize>(),
        done.plans,
        done.not_fit,
        done.superseded,
        done.added,
        done.left_out.len(),
        done.devices_superseded,
        done.addressed,
        done.retyped.len(),
        done.retyped.iter().take(12).collect::<Vec<_>>(),
        done.devices_added,
        done.design_kept.len(),
        done.by_kind,
        done.quantities,
        clock.elapsed().as_secs_f64()
    ));
    if !done.design_kept.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Design fire alarm devices the shop drawings don't show",
            &format!(
                "{} fire alarm devices on the design plans have no device near them on the approved fire alarm shop drawings laid onto their levels: kept as the design draws them, to be reviewed ({})",
                done.design_kept.len(),
                done.design_kept.iter().take(12).cloned().collect::<Vec<_>>().join("; ")
            ),
            1,
            vec!["Confirm with the fire alarm contractor whether these devices are in the system".into()],
            None,
            false,
        );
    }
    if !done.left_out.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Design notification devices the shop drawings don't show",
            &format!(
                "{} notification devices on the design plans have no appliance near them on the approved fire alarm shop drawings, which supersede the design symbols on their levels: left out of the model, to be reviewed ({})",
                done.left_out.len(),
                done.left_out.iter().take(12).map(|(_, w)| w.as_str()).collect::<Vec<_>>().join("; ")
            ),
            2,
            vec!["Confirm with the fire alarm contractor that the shop drawings cover these places".into()],
            None,
            false,
        );
    }
    if !done.not_fit.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Fire alarm shop drawing plans not laid onto the model",
            &format!(
                "these shop drawing plans couldn't be laid onto their levels by their room numbers, so their levels keep the design's devices: {}",
                done.not_fit.join("; ")
            ),
            2,
            vec!["Check the plans' titles name their floors and their room numbers match the architecture's".into()],
            None,
            false,
        );
    }
    if !done.quantities.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Fire alarm legend quantities differ",
            &format!("the shop drawings' device legend and riser against what the plans show: {}", done.quantities.join("; ")),
            1,
            vec!["Ask the fire alarm contractor which count is right".into()],
            None,
            false,
        );
    }
    sprinkler
}

/// What the fire alarm shop drawings give the sprinkler switches (Q6811): their addressed inputs,
/// and the switches their plans draw (kind, level, address).
#[derive(Clone, Debug, Default)]
pub(super) struct SprinklerFa {
    pub(super) inputs: Vec<super::fpsupervise::FaInput>,
    pub(super) drawn: Vec<(String, String, String)>,
}

/// What a read device is: its sheet's or legend's kind, else its mark's.
/// The placed devices less the photometric plans' copies of the lighting plans' luminaires
/// (Q6888, [`crate::cmd::sitework::photometric_copies`]): `photometric` says, device by device,
/// which were read off a photometric plan; each copy's fate says why it is not built, and the log
/// counts them by sheet and mark.
pub(super) fn drop_photometric_copies(
    job: &mut GuidedJob,
    out: Vec<super::readers::ReadDevice>,
    photometric: &[bool],
    shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)],
    upf: f64,
    left_out: &mut Vec<Value>,
) -> Vec<super::readers::ReadDevice> {
    if !photometric.iter().any(|p| *p) {
        return out;
    }
    let keys: Vec<String> = out.iter().map(|dv| plan_level_key(&dv.level)).collect();
    let lights: Vec<crate::cmd::sitework::PlacedLight<'_>> = out
        .iter()
        .zip(&keys)
        .enumerate()
        .filter(|(i, (dv, _))| super::devices_marks::read_luminaire(dv) || photometric.get(*i).copied().unwrap_or(false))
        .map(|(i, (dv, k))| crate::cmd::sitework::PlacedLight {
            mark: dv.tag.as_str(),
            level: k.as_str(),
            at: dv.at,
            photometric: photometric.get(i).copied().unwrap_or(false),
        })
        .collect();
    // Which of `out` each light is.
    let index: Vec<usize> = (0..out.len())
        .filter(|i| out.get(*i).is_some_and(super::devices_marks::read_luminaire) || photometric.get(*i).copied().unwrap_or(false))
        .collect();
    let inside = |key: &str, p: [f64; 2]| {
        shells
            .iter()
            .filter(|(l, _)| plan_level_key(l) == key)
            .any(|(_, rects)| rects.iter().any(|[a, b]| p[0] >= a.x.min(b.x) && p[0] <= a.x.max(b.x) && p[1] >= a.y.min(b.y) && p[1] <= a.y.max(b.y)))
    };
    let copies: BTreeMap<usize, String> =
        crate::cmd::sitework::photometric_copies(&lights, &inside, upf).into_iter().filter_map(|(i, why)| index.get(i).map(|j| (*j, why))).collect();
    if copies.is_empty() {
        return out;
    }
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    let mut kept = Vec::with_capacity(out.len());
    for (i, dv) in out.into_iter().enumerate() {
        match copies.get(&i) {
            Some(why) => {
                *by.entry(format!("{} {}", dv.sheet, dv.tag)).or_default() += 1;
                fate(job, &dv.handle, MarkFate::not_object(why));
            }
            None => kept.push(dv),
        }
    }
    let n: usize = by.values().sum();
    progress_line(&format!(
        "  photometric plans' copies of the lighting plans' luminaires, not built again: {n} {by:?} ({})",
        crate::cmd::sitework::rules().photometric_copy_source
    ));
    left_out.push(json!({
        "what": "photometric plan luminaires",
        "count": n,
        "why": "a photometric plan's copy of a luminaire its level's lighting plan draws: the same fixture, built once from the lighting plan",
    }));
    kept
}

pub(crate) fn device_kind_of(dv: &super::readers::ReadDevice) -> &str {
    if dv.kind.is_empty() { super::readers::device_kind(&dv.tag) } else { dv.kind.as_str() }
}

/// What the readers decided about each mark (by handle): the device census again (each symbol's
/// verdict, the enlarged plans' and other sheets' copies), then what the BIM build did with them.
/// Also the sheet map's page reads, by sheet.
pub(super) fn mark_fates(
    s: &Session,
    job: &GuidedJob,
) -> (std::collections::HashMap<u64, MarkFate>, BTreeMap<String, cadaddy_mepfix::printlinks::PageRead>) {
    let mut fates: std::collections::HashMap<u64, MarkFate> = std::collections::HashMap::new();
    let pages = job_link_pages(s, job);
    let links = pages.as_ref().map(|(sheets, pages, _)| cadaddy_mepfix::printlinks::link_set(sheets, pages));
    let bubbles: Vec<([f64; 2], f64, String, String)> =
        links.iter().flat_map(|l| l.callouts.iter()).map(|c| (c.at, c.radius, c.detail.clone(), c.target_sheet.clone())).collect();
    let unloaded = schedule_legends_from(job.stage(StageName::Devices).and_then(|st| st.result.as_ref()).and_then(|r| r.get("schedules_not_loaded")));
    let mut census = device_census(s, job, &bubbles, &unloaded);
    if let Some(links) = &links {
        enlarged_authority(job, links, &mut census);
    }
    device_identity(s, job, &mut census);
    fates.extend(census.fates);
    for (h, f) in &job.mark_fates {
        if let Ok(h) = u64::from_str_radix(h, 16) {
            fates.insert(h, f.clone());
        }
    }
    let by_sheet = pages.map(|(_, pages, names)| names.into_iter().zip(pages).map(|(n, p)| (n, p.read)).collect()).unwrap_or_default();
    (fates, by_sheet)
}

/// The print inventory of the job's sheets as the drawing is now.
/// The set's sheets the job didn't load are read again off their files, one page at a time.
pub(crate) fn job_inventory(s: &Session, job: &GuidedJob) -> super::inventory::Inventory {
    let (fates, pages) = mark_fates(s, job);
    let Ok(d) = s.doc() else { return super::inventory::Inventory::default() };
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    match super::file::io().and_then(|h| h.read_pdf) {
        Some(read_pdf) => {
            let mut reader = |sheet: &Value| sheet_page(job, sheet, &mut files, read_pdf);
            super::inventory::take(d, job, &pages, &fates, Some(&mut reader))
        }
        None => super::inventory::take(d, job, &pages, &fates, None),
    }
}

/// Take the print inventory, keep it in the drawing, and give its coverage in the stage result.
pub(super) fn inventory_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) {
    let inv = job_inventory(s, job);
    let summary = inv.summary(false);
    let c = &summary["coverage"];
    progress_line(&format!(
        "  print inventory: {} marks, {} classified ({}%); {} object marks, {} built ({}%); {} unexplained; {} sheets not loaded, {} read at the end ({} marks, {} unexplained)",
        c["marks"],
        c["classified"],
        c["classified_pct"],
        c["object_marks"],
        c["objects_built"],
        c["built_pct"],
        c["unexplained"],
        summary["sheets_not_read"],
        summary["sheets_end_read"],
        summary["coverage_by_read"]["end_read"]["marks"],
        summary["coverage_by_read"]["end_read"]["unexplained"]
    ));
    if let Ok(d) = s.doc_mut()
        && let Err(e) = super::inventory::store(d, &inv)
    {
        progress_line(&format!("  print inventory not kept: {e}"));
    }
    result["inventory"] = json!({
        "coverage": summary["coverage"],
        "coverage_by_read": summary["coverage_by_read"],
        "by_trade": summary["by_trade"],
        "sheets_not_read": summary["sheets_not_read"],
        "sheets_end_read": summary["sheets_end_read"],
        "sheets_unreadable": summary["sheets_unreadable"],
    });
}

/// Make the project's object forms (from the templates, a generic form where none fits), add
/// the fields the documents give that a form lacks, and give the completeness in the stage
/// result.
pub(super) fn forms_step(s: &mut Session, result: &mut Value) {
    match super::forms::job_pass(s, "job: BIM build") {
        Ok(f) => {
            progress_line(&format!(
                "  object forms: {} kinds ({} new: {} from templates, {} generic), {} fields added from the documents; required fields filled {}% (documented {}%)",
                f["forms"], f["created"], f["from_template"], f["generic"], f["fields_added"], f["overall"]["pct"], f["overall"]["documented_pct"]
            ));
            if let Some(w) = f["next_work"].as_array().filter(|w| !w.is_empty()) {
                progress_line(&format!(
                    "  lowest-filled required fields: {}",
                    w.iter().take(5).filter_map(Value::as_str).collect::<Vec<_>>().join("; ")
                ));
            }
            result["forms"] = f;
        }
        Err(e) => progress_line(&format!("  object forms not made: {e}")),
    }
}

/// The job's imported sheets into the spec's sheet list, each with where it sits in model space
/// and its level (a sheet listed already keeps its entry and gains its place).
/// The build's identity pass (`bim.identity` then `rooms.graph`): merged copies leave the counts,
/// findings go on the build stage, and the answer's summary goes in the result as `identity`.
/// The documents read for whose work each element is: the sheets of the trades another trade's
/// work is on (and the general sheets), those the drawing holds and the others' pages, the
/// specifications and the submittals of those trades.
pub(super) fn scope_docs(s: &Session, job: &GuidedJob) -> Vec<super::scope::Doc> {
    let r = super::scope::rules();
    let wanted = |disc: &str| disc.eq_ignore_ascii_case("G") || r.disciplines.contains_key(&disc.trim().to_ascii_uppercase());
    let mut docs = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    if let Ok(d) = s.doc() {
        for sh in job_sheet_refs(job).iter().filter(|r| wanted(&r.discipline)).take(MAX_LEGEND_SHEETS * 4) {
            let number = sh.number.split('/').next().unwrap_or("").to_string();
            if !seen.insert(number.clone()) {
                continue;
            }
            let sub = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            docs.push(super::scope::sheet_doc(&number, &cadaddy_mepfix::sheet_facts::texts(&sub)));
        }
    }
    let mut discs: Vec<String> = r.disciplines.keys().cloned().collect();
    discs.push("G".into());
    for disc in discs {
        for (number, page) in non_plan_pages(job, &disc) {
            if seen.insert(number.clone()) {
                docs.push(super::scope::sheet_doc(&number, &cadaddy_mepfix::sheet_facts::texts(&page)));
            }
        }
    }
    let mut unread = Vec::new();
    docs.extend(super::scope::file_docs(&job_specs(job), &job.submittals, &mut unread));
    if !unread.is_empty() {
        progress_line(&format!("  whose work: {} files not read", unread.len()));
    }
    docs
}

/// Whose work each class of element is (Q6167), read and kept; the fire alarm devices' kinds.
/// A class no document speaks for keeps its default and is a finding (`review.list` asks).
pub(super) fn scope_step(s: &mut Session, job: &mut GuidedJob) -> (Value, Vec<super::scope::Doc>) {
    let docs = scope_docs(s, job);
    let (stmts, read) = super::scope::read_docs(&docs);
    if let Ok(d) = s.doc_mut() {
        super::scope::record(d, &read, "guided job");
    }
    let mut fa = Value::Null;
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
        && let Ok(d) = s.doc()
    {
        let (n, open) = super::scope::fa_kinds(d, &mut sp);
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for t in &sp.tags {
            if let Some(k) = t.fields.get("fa_kind") {
                *by.entry(k.value.clone()).or_default() += 1;
            }
        }
        progress_line(&format!("  fire alarm devices by their legends: {n} given their kind {by:?}; marks left open {open:?}"));
        fa = json!({"resolved": n, "by_kind": by, "unresolved": open});
        if let Ok(d) = s.doc_mut() {
            d.building_spec = Some(sp.to_json()).into();
        }
    }
    let kept = s.doc().map(super::scope::decisions).unwrap_or_default();
    let sp = super::bspec::current(s, "bim_build").ok().map(|(sp, _)| sp).unwrap_or_default();
    let summary = super::scope::summary(&kept, &sp);
    let line: Vec<String> = summary
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["elements"].as_u64().unwrap_or(0) > 0)
        .map(|x| {
            format!(
                "{} {}: {} ({}), ours [{}] ({})",
                x["elements"],
                x["class"].as_str().unwrap_or(""),
                x["party"].as_str().unwrap_or(""),
                x["party_from"].as_str().unwrap_or(""),
                x["ours"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                x["ours_from"].as_str().unwrap_or("")
            )
        })
        .collect();
    progress_line(&format!("  whose work: {} documents, {} statements; {}", docs.len(), stmts.len(), line.join("; ")));
    for (class, aspect, n, default) in s.doc().ok().map(|d| super::scope::questions(d, &sp)).unwrap_or_default() {
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "{n} {class} elements: no document says {} ({default})",
                if aspect == "party" { "who furnishes and installs them" } else { "what of their rough-in is ours" }
            ),
            "the notes, the specification's sections and the submittals were read for it; the BOM lists them by the default until answered",
            2,
            vec!["Answer the review question (review.list kind question), citing the document that settles it".into()],
            None,
            false,
        );
    }
    (json!({"decisions": summary, "statements": stmts.len(), "documents": docs.len(), "fire_alarm": fa}), docs)
}

/// The fire alarm panels the documents locate (`… LOCATED IN ELECTRICAL ROOM 610`), along a wall
/// of their rooms and built; one not placed is a finding.
pub(super) fn fa_panels_step(s: &mut Session, job: &mut GuidedJob, docs: &[super::scope::Doc], result: &mut Value) {
    let places = super::scope::panel_places(docs);
    if places.is_empty() {
        return;
    }
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return };
    let rooms = s.doc().map(super::scope::room_boxes).unwrap_or_default();
    let (placed, not) = super::scope::place_panels(&mut sp, &places, &rooms);
    // A panel an approved fire alarm shop drawing draws stands where it draws it (Q6691).
    let drawn = super::fashop::panels_to_shop_spots(&mut sp, &placed);
    if !drawn.is_empty() {
        progress_line(&format!("  fire alarm panels where the shop drawings draw them: {}", drawn.join("; ")));
    }
    let Ok(d) = s.doc_mut() else { return };
    d.building_spec = Some(sp.to_json()).into();
    // A panel the fire alarm wiring placed by rule at the build goes for the documents' (Q6503).
    super::conduitroute::fa::remove_placed(d, &placed);
    let built = super::scope::build_panels(d, &sp, &placed, &rooms);
    s.touch();
    progress_line(&format!("  fire alarm panels: {} placed ({}), {built} built; not placed {:?}", placed.len(), placed.join(", "), not));
    for (tag, why) in &not {
        job.add_finding(
            StageName::BimBuild,
            &format!("Fire alarm panel {tag} not placed: {why}"),
            "the documents name its room",
            2,
            Vec::new(),
            None,
            false,
        );
    }
    result["fire_alarm_panels"] =
        json!({"placed": placed, "built": built, "not_placed": not.iter().map(|(t, w)| json!({"tag": t, "why": w})).collect::<Vec<_>>()});
}

/// The specifications' and submittals' product data onto the built elements (`bim.products`,
/// after the submittals): each device, fixture and equipment element's `product` record. Never
/// stops the job: kinds no section or submittal speaks for are a finding.
pub(super) fn products_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) {
    let specs = job_specs(job);
    if specs.is_empty() && job.submittals.is_empty() {
        return;
    }
    let v = match s.execute("bim.products", &json!({"specs": specs, "sheets": spec_sheet_pages(job)})) {
        Ok(v) => v,
        Err(e) => {
            job.add_finding(
                StageName::BimBuild,
                &format!("The product data could not be applied: {e}"),
                "bim.products failed after the build",
                2,
                Vec::new(),
                None,
                false,
            );
            return;
        }
    };
    job.spec_sections_read =
        v.get("sections_read").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).take(2_000).collect();
    let product_sections = v.get("product_sections").and_then(Value::as_u64).unwrap_or(0);
    if !specs.is_empty() && product_sections == 0 {
        let unread: Vec<String> = v
            .get("unread")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .take(10)
            .map(|u| format!("{}: {}", u.get("file").and_then(Value::as_str).unwrap_or("?"), u.get("error").and_then(Value::as_str).unwrap_or("")))
            .collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("The specification ({}) gave no section of Divisions 22, 23, 26, 27 or 28", specs.join("; ")),
            &if unread.is_empty() {
                "No file there is a section of the product divisions (named by its section number, or a manual whose pages carry their section headers)".to_string()
            } else {
                format!("Files that could not be read: {}", unread.join("; "))
            },
            4,
            vec!["Give the job specs: the project manual or the folder of its section PDFs".into()],
            None,
            false,
        );
    }
    let line = format!(
        "  product data: {} spec sections read ({} of the product divisions; {} from drawing sheets), {} with products ({} requirements, kinds {}); records on {} elements; by kind {}",
        job.spec_sections_read.len(),
        product_sections,
        v.get("division_sheets")
            .and_then(Value::as_array)
            .map_or(0, |a| a.iter().filter(|d| d.get("read").and_then(Value::as_bool) == Some(true)).count()),
        v.get("sections").and_then(Value::as_array).map_or(0, Vec::len),
        v.get("requirements").and_then(Value::as_u64).unwrap_or(0),
        v.get("kinds_specified").map(Value::to_string).unwrap_or_default(),
        v.get("elements").and_then(Value::as_u64).unwrap_or(0),
        v.get("by_kind").map(Value::to_string).unwrap_or_default()
    );
    report_progress(s, json!({"step": "products", "elements": v.get("elements")}), &line);
    s.echo(line);
    // Which specification files were read, the sections each gave, and those left out (Q6681).
    let each =
        |k: &str, f: &dyn Fn(&Value) -> String| -> Vec<String> { v.get(k).and_then(Value::as_array).into_iter().flatten().take(40).map(f).collect() };
    let read_files = each("files_read", &|f| format!("{} ({} sections)", f["file"].as_str().unwrap_or("?"), f["sections"].as_u64().unwrap_or(0)));
    let left_out = each("files_skipped", &|f| format!("{} ({})", f["file"].as_str().unwrap_or("?"), f["why"].as_str().unwrap_or("")));
    if !read_files.is_empty() || !left_out.is_empty() {
        let line = format!(
            "  specification files read: {}; left out: {}",
            if read_files.is_empty() { "none".to_string() } else { read_files.join("; ") },
            if left_out.is_empty() { "none".to_string() } else { left_out.join("; ") }
        );
        report_progress(s, json!({"step": "products", "files_read": v.get("files_read"), "files_skipped": v.get("files_skipped")}), &line);
        s.echo(line);
    }
    // The plumbing fixtures' products (Q6205).
    if let Some(pl) = v.get("plumbing").filter(|pl| pl.get("fixtures").is_some()) {
        let n = |k: &str| pl.get(k).and_then(Value::as_u64).unwrap_or(0);
        let line = format!(
            "  plumbing products: {} fixtures, {} with a product (maker from {}, catalog from {}), {} with no document data {}; rough-in sizes from {}; submittals {}; powered {} ({} connection boxes {}); water derived on {}; conflicts {} {}",
            n("fixtures"),
            n("with_product"),
            pl.get("maker_from").map(Value::to_string).unwrap_or_default(),
            pl.get("catalog_from").map(Value::to_string).unwrap_or_default(),
            n("no_product_data"),
            pl.get("no_product_data_by_tag").map(Value::to_string).unwrap_or_default(),
            pl.get("rough_in_from").map(Value::to_string).unwrap_or_default(),
            pl.get("submittals")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|sb| format!(
                    "{} rev {} ({} items, {} approved, {} sent back, {} catalog numbers)",
                    sb["file"].as_str().unwrap_or_default(),
                    sb["revision"].as_str().unwrap_or_default(),
                    sb["items"],
                    sb["approved"],
                    sb["sent_back"],
                    sb["catalogs"]
                ))
                .collect::<Vec<_>>()
                .join("; "),
            n("powered"),
            n("connection_boxes"),
            pl.get("connections_by").map(Value::to_string).unwrap_or_default(),
            n("water_derived"),
            n("conflicts"),
            pl.get("conflicts_by_topic").map(Value::to_string).unwrap_or_default()
        );
        report_progress(s, json!({"step": "plumbing products", "fixtures": n("fixtures"), "with_product": n("with_product")}), &line);
        s.echo(line);
        result["plumbing_products"] = pl.clone();
    }
    let none: Vec<String> = v
        .get("no_product_data")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(k, why)| format!("{k}: {}", why.as_str().unwrap_or("")))
        .collect();
    if !none.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} kinds of element carry no product data: {}", none.len(), none.join("; ")),
            "No specification section read and no submittal speaks for them",
            1,
            vec!["Give the job their specification sections or submittals".into()],
            None,
            false,
        );
    }
    result["products"] = v;
}

/// Groups of elements kept out of the model listed in the job's summary, at most.
pub(super) const MAX_LEFT_OUT: usize = 200;
/// Elements outside their level's footprint listed one by one in the job's summary, at most.
pub(super) const MAX_MISPLACED_LISTED: usize = 200;

/// One finding for the views that did not register onto their level's plan (`views`: `{sheet,
/// level, devices|elements, nearest_ft, farthest_ft}`): what of each was left out, naming the view.
pub(super) fn unregistered_views_finding(job: &mut GuidedJob, what: &str, views: &[Value]) {
    let n: u64 = views.iter().filter_map(|v| v[what].as_u64()).sum();
    let named: Vec<String> = views
        .iter()
        .take(20)
        .map(|v| {
            let sheet = v["sheet"].as_str().filter(|x| !x.is_empty()).unwrap_or("a sheet with no number");
            format!("{sheet} for {}: {} {what}, {}-{} ft out", v[key::LEVEL].as_str().unwrap_or("?"), v[what], v["nearest_ft"], v["farthest_ft"])
        })
        .collect();
    progress_line(&format!("  views that did not register onto their level's plan, their {what} not built: {n} ({})", named.join("; ")));
    job.add_finding(
        StageName::BimBuild,
        &format!("{} view(s) did not register onto their level's plan: their {what} are not built", views.len()),
        &format!(
            "{n} {what} were read on views laid outside their level's footprint as a whole (most of the view's outside it, or farther off than the building is wide): the view kept its own page position, so nothing of it is built there: {}",
            named.join("; ")
        ),
        3,
        vec!["Register each view onto its level's plan (its sheet frame, grids or outline), then build again".into()],
        None,
        false,
    );
}

/// What a built element was read from: its `sheet` property, else the sheet its build's
/// properties name (`TAG_SHEET`, `SHEET`, its source's `sheet`); empty when nothing says.
pub(super) fn element_sheet(e: &cadaddy_doc::Entity) -> String {
    use super::bimlook::made_prop;
    cadaddy_doc::props::read(&e.common.xdata)
        .get("sheet")
        .map(|p| p.text())
        .or_else(|| ["TAG_SHEET", "SHEET", "SOURCE sheet"].iter().find_map(|k| made_prop(e, k)).map(str::to_string))
        .map(|v| v.trim().to_string())
        .unwrap_or_default()
}

/// Every built element outside its level's footprint (its floor and exterior walls) gets a `misplaced` property saying how far and
/// why, and the job's result lists them (by part, the farthest first). One farther off than the
/// building is wide is from a view that did not register onto its level's plan: it is taken out of
/// the model (and its equipment out of the building spec), the view named in a finding
/// (fix-objects-far-outside-building). Never stops the job.
pub(super) fn misplaced_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return };
    // Equipment no plan places, set at a stand-in place outside the building (or at none): not
    // built, listed as unplaced with its schedule row and asked about
    // (fix-unplaced-equipment-parked-outside).
    let unplaced = match s.doc_mut() {
        Ok(d) => super::unplacedequip::take_out(d, &mut sp),
        Err(_) => Vec::new(),
    };
    if !unplaced.is_empty() {
        let ids = super::unplacedequip::raise_rfis(&mut sp, &unplaced);
        if let Ok(d) = s.doc_mut() {
            d.building_spec = Some(sp.to_json()).into();
        }
        s.touch();
        let first: Vec<String> = unplaced.iter().take(8).map(|u| format!("{} ({}, {})", u.tag, u.kind.replace('_', " "), u.level)).collect();
        progress_line(&format!("  equipment no plan places, not built (listed as unplaced): {} {}", unplaced.len(), first.join(", ")));
        job.add_finding(
            StageName::BimBuild,
            &format!("{} pieces of equipment have no drawn position and are not built: {}", unplaced.len(), first.join("; ")),
            "the documents call for them but no plan draws where they go; a build step had set them at a stand-in place outside the building (or at none). Each is listed with its schedule row and asked about, never left standing where the documents put nothing",
            2,
            vec!["Show where each goes on the plans (or confirm it is not in this work), then build again".into()],
            None,
            false,
        );
        result["unplaced_equipment"] = super::unplacedequip::report(&unplaced, &ids);
    }
    let Ok(d) = s.doc() else { return };
    let (far, found): (Vec<_>, Vec<_>) = super::propfill::outside_floors(d, &sp).into_iter().partition(|o| o.far);
    // The far ones by the view (sheet) and level they were read on.
    let mut views: BTreeMap<(String, String), (usize, f64, f64, BTreeSet<String>)> = BTreeMap::new();
    let mut gone_tags: BTreeSet<(String, String)> = BTreeSet::new();
    for o in &far {
        let Some(e) = d.model.get(o.handle) else { continue };
        let v = views.entry((element_sheet(e), o.level.clone())).or_insert((0, f64::INFINITY, 0.0, BTreeSet::new()));
        v.0 += 1;
        v.1 = v.1.min(o.outside_ft);
        v.2 = v.2.max(o.outside_ft);
        v.3.insert(o.part.clone());
        if let Some(t) = super::bimlook::made_tag(e, "tag").map(|t| t.trim().to_ascii_uppercase()).filter(|t| !t.is_empty()) {
            gone_tags.insert((t, o.level.to_ascii_lowercase()));
        }
    }
    if !far.is_empty()
        && let Ok(d) = s.doc_mut()
    {
        for o in &far {
            d.model.remove(o.handle);
        }
        // Their equipment out of the spec too, so a rebuild doesn't put it back there.
        let before = sp.mep.equipment.len();
        sp.mep.equipment.retain(|e| !gone_tags.contains(&(e.tag.trim().to_ascii_uppercase(), e.level.to_ascii_lowercase())));
        if sp.mep.equipment.len() != before {
            d.building_spec = Some(sp.to_json()).into();
        }
        s.touch();
    }
    let dropped: Vec<Value> = views
        .into_iter()
        .map(|((sheet, level), (n, near, far_ft, parts))| {
            json!({"sheet": sheet, key::LEVEL: level, "elements": n, "parts": parts, "nearest_ft": (near * 10.0).round() / 10.0, "farthest_ft": (far_ft * 10.0).round() / 10.0})
        })
        .collect();
    if !dropped.is_empty() {
        unregistered_views_finding(job, "elements", &dropped);
    }
    let mut by_part: BTreeMap<String, usize> = BTreeMap::new();
    for o in &found {
        *by_part.entry(o.part.clone()).or_default() += 1;
    }
    if let Ok(d) = s.doc_mut() {
        for o in &found {
            let why = format!(
                "{:.1} ft outside {}'s footprint (its floor and exterior walls): placed where its sheet put it (check that sheet's registration onto the plan), or outside the building (a site item)",
                o.outside_ft, o.level
            );
            let _ = d.modify_entity(o.handle, |e| {
                let mut store = cadaddy_doc::props::read(&e.common.xdata);
                store.set(key::MISPLACED, cadaddy_doc::props::Prop::new(why.clone(), cadaddy_doc::props::Source::computed()));
                e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &store).into();
            });
        }
    }
    if !found.is_empty() {
        progress_line(&format!("  elements outside their level's footprint (flagged misplaced): {} {by_part:?}", found.len()));
        job.add_finding(
            StageName::BimBuild,
            "Elements outside the building's footprint",
            &format!(
                "{} elements lie more than 2 ft outside their level's footprint, its floor and exterior walls ({}); each is flagged `misplaced` with how far",
                found.len(),
                by_part.iter().map(|(k, n)| format!("{k}: {n}")).collect::<Vec<_>>().join(", ")
            ),
            2,
            vec!["Check the registration of the sheets they were read from; a site item stays as it is".into()],
            None,
            false,
        );
    }
    result[key::MISPLACED] = json!({
        "count": found.len(),
        "unregistered_views": dropped,
        "unregistered_dropped": far.len(),
        "by_part": by_part,
        "first": found.iter().take(MAX_MISPLACED_LISTED).map(super::propfill::Outlier::to_json).collect::<Vec<_>>(),
    });
}

/// The submittals' products onto the built elements (BUILD ORDER: after the architecture and the
/// MEP objects; `bim.submittals`). Never stops the job: what they leave open is a finding.
pub(super) fn submittals_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) {
    let v = match s.execute("bim.submittals", &json!({"paths": job.submittals})) {
        Ok(v) => v,
        Err(e) => {
            job.add_finding(
                StageName::BimBuild,
                &format!("The submittals could not be read: {e}"),
                "bim.submittals failed after the build",
                3,
                vec!["Check the submittal paths given to job.start".into()],
                None,
                false,
            );
            return;
        }
    };
    let applied = v.get("applied").and_then(Value::as_object).cloned().unwrap_or_default();
    let elements: u64 = applied.values().filter_map(Value::as_u64).sum();
    // Every product read, for the lighting step's checks.
    result["submittal_products"] = v.get("products").cloned().unwrap_or(Value::Null);
    let line = format!(
        "  submittals: {} files read, products onto {elements} elements of {} types ({}); dimming {}",
        v.get("files").and_then(Value::as_array).map_or(0, Vec::len),
        applied.len(),
        applied.keys().cloned().collect::<Vec<_>>().join(", "),
        v.get(key::DIMMING).map(Value::to_string).unwrap_or_default()
    );
    report_progress(s, json!({"step": "submittals", "elements": elements, "types": applied.len()}), &line);
    s.echo(line);
    // The model's device types no submittal covers (switches, boxes and the like are by spec).
    let missing: Vec<String> = v
        .get("no_submittal")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(m, _)| super::propfill::kind_of(m) == "device")
        .map(|(m, n)| format!("{m} ({n})"))
        .collect();
    if !missing.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} device types have no submittal product: {}", missing.len(), missing.join(", ")),
            "No submittal given to the job has a data sheet for them, so their elements carry no maker or catalog number",
            1,
            vec!["Add their submittals, or confirm they are by others".into()],
            None,
            false,
        );
    }
    // A type the model holds whose submittal leaves a question (its dimming, say).
    for q in v.get("questions").and_then(Value::as_array).into_iter().flatten() {
        let mark = q.get("mark").and_then(Value::as_str).unwrap_or("").to_ascii_uppercase();
        let text = q.get("text").and_then(Value::as_str).unwrap_or("");
        if applied.contains_key(&mark) && !text.is_empty() {
            job.add_finding(
                StageName::BimBuild,
                text,
                "The submittal does not settle it for the product ordered",
                2,
                vec!["Ask the supplier which option was ordered".into()],
                None,
                false,
            );
        }
    }
    for u in v.get("unread").and_then(Value::as_array).into_iter().flatten() {
        let file = u.get("file").and_then(Value::as_str).unwrap_or("");
        let error = u.get("error").and_then(Value::as_str).unwrap_or("");
        job.add_finding(
            StageName::BimBuild,
            &format!("Submittal {file} could not be read: {error}"),
            "bim.spec_import failed on it",
            2,
            Vec::new(),
            None,
            false,
        );
    }
    result["submittals"] = v;
    if applied.is_empty() {
        return;
    }
    // CHECKS on the submitted products: what each switch leg dims.
    match s.execute("bim.dimming", &json!({})) {
        Ok(dv) => {
            let line = format!(
                "  dimming: {} switch legs, {} with phase and 0-10V fixtures together; 0-10V pairs on {} legs to {} fixtures, {} ft; dimmers {}",
                dv.get("legs").and_then(Value::as_array).map_or(0, Vec::len),
                dv.get("mixed").and_then(Value::as_u64).unwrap_or(0),
                dv.pointer("/pairs/legs").and_then(Value::as_u64).unwrap_or(0),
                dv.pointer("/pairs/fixtures").and_then(Value::as_u64).unwrap_or(0),
                dv.pointer("/pairs/feet").and_then(Value::as_f64).unwrap_or(0.0),
                dv.get("dimmers").map(Value::to_string).unwrap_or_default()
            );
            report_progress(s, json!({"step": key::DIMMING, "mixed": dv.get("mixed")}), &line);
            s.echo(line);
            for f in dv.get("findings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                // What the check found: a leg mixing phase and 0-10V fixtures; a dimmer on a
                // 0-10V leg whose kind the plans don't say; 0-10V fixtures only switched; the pair.
                let (why, severity, todo) = if f.contains("on one control") {
                    (
                        "The fixtures' submittals give them different dimming on one switch leg",
                        4,
                        "Split the leg, or change one product so both dim the same way",
                    )
                } else if f.contains("has to be a 0-10V dimmer") {
                    (
                        "The plans name the dimmer by a designation only; the fixtures on its leg are 0-10V",
                        3,
                        "Ask which dimmer it is (the lighting controls schedule): a 0-10V dimmer with its pair",
                    )
                } else if f.contains("no dimmer") {
                    ("A 0-10V fixture on a plain switch never dims", 1, "Confirm the fixtures are meant not to dim")
                } else if f.contains("which dimmer") || f.contains("is it a dimmer") {
                    (
                        "A dimmer dims the way the fixtures on its leg do; their submittals don't settle one way",
                        2,
                        "Ask which dimmer it is (the lighting controls schedule), or settle the fixtures' dimming",
                    )
                } else {
                    (
                        "A 0-10V fixture dims over its own 2-wire control pair from the dimmer or sensor",
                        1,
                        "Check each leg's dimmer or sensor: the pair's run to it is an allowance where the plans don't place it",
                    )
                };
                job.add_finding(StageName::BimBuild, f, why, severity, vec![todo.into()], None, false);
            }
            result[key::DIMMING] = dv;
        }
        Err(e) => result["dimming_error"] = json!(e.to_string()),
    }
}

pub(super) fn identity_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) {
    let numbers: Vec<String> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|r| r.get("number").and_then(Value::as_str)).map(str::to_string).collect())
        .unwrap_or_default();
    let run = match super::identity::identity(s, true, (!numbers.is_empty()).then_some(numbers.as_slice())) {
        Ok(r) => r,
        Err(e) => {
            job.add_finding(
                StageName::BimBuild,
                &format!("Element identities were not checked: {e}"),
                "the same door or device may be counted once per sheet that shows it",
                3,
                vec!["Run bim.identity once the model is built".into()],
                None,
                false,
            );
            return;
        }
    };
    // The build's counts are the model's after the merge.
    for (kind, key) in [("door", "doors"), ("window", "windows"), ("wall", "walls")] {
        let gone = run.removed.get(kind).copied().unwrap_or(0) as u64;
        if gone > 0
            && let Some(n) = result.get(key).and_then(Value::as_u64)
        {
            result[key] = json!(n.saturating_sub(gone));
        }
    }
    let graph = super::identity::graph_with(s, true, true).ok();
    // Doors whose two rooms can't be right (Q6765): one room both sides that is no corridor, or
    // a side with no room.
    let odd = graph.as_ref().and_then(|g| g.pointer("/reported/count")).and_then(Value::as_u64).unwrap_or(0);
    if odd > 0 {
        let first: Vec<String> = graph
            .as_ref()
            .and_then(|g| g.pointer("/reported/first"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .take(5)
                    .map(|d| {
                        let name = d.get("number").and_then(Value::as_str).or_else(|| d.get("handle").and_then(Value::as_str)).unwrap_or("?");
                        format!("door {name}: {}", d.get("why").and_then(Value::as_str).unwrap_or(""))
                    })
                    .collect()
            })
            .unwrap_or_default();
        job.add_finding(
            StageName::BimBuild,
            &format!("{odd} doors have one room on both sides that is no corridor, or no room on a side ({})", first.join("; ")),
            "a door's rooms are the rooms past its wall's two faces: one room both sides, or none, is a room not traced (a bath, a closet), a wall, or the outside",
            1,
            vec!["Check the doors listed by rooms.graph {set:false} (reported), and the rooms traced around them".into()],
            None,
            false,
        );
    }
    let findings: Vec<Value> = run.answer.get("findings").and_then(Value::as_array).cloned().unwrap_or_default();
    for f in findings.iter().take(MAX_QUESTIONS_PER_STAGE) {
        let msg = f.get("message").and_then(Value::as_str).unwrap_or("element identity finding");
        let kind = f.get(key::KIND).and_then(Value::as_str).unwrap_or("");
        job.add_finding(
            StageName::BimBuild,
            msg,
            match kind {
                "same_tag_apart" => "one number names one thing: two places on a level is a misread or a print error",
                "schedule_not_placed" | "not_in_schedule" | "doors_vs_schedule" => "the door schedule and the plans disagree",
                _ => "the finish schedule names a room the plans do not show",
            },
            2,
            vec!["Check the sheets named in the finding".into()],
            None,
            false,
        );
    }
    let sheets = run.answer.get("sheets").and_then(Value::as_array);
    let registered = sheets.map_or(0, |a| a.iter().filter(|t| t.get("registered").and_then(Value::as_bool) == Some(true)).count());
    if let Some(o) = result.as_object_mut() {
        o.insert(
            "identity".into(),
            json!({
                "merged": run.answer.get("merged"),
                "by_kind": run.answer.get("by_kind"),
                "numbered_doors": run.answer.get("numbered_doors"),
                "sheets": sheets.map_or(0, Vec::len),
                "sheets_registered": registered,
                "findings": findings.len(),
                "door_connections": graph.as_ref().and_then(|g| g.get("connected")),
                "room_edges": graph.as_ref().and_then(|g| g.get("edges")).and_then(Value::as_array).map(Vec::len),
                "doors_rooms_reported": odd,
            }),
        );
    }
    job.audit("identity", "pipeline", None, Some(StageName::BimBuild), Some(json!({"merged": run.answer.get("merged"), "findings": findings.len()})));
}

/// Why [`tidy_runs`] resizes a run it does.
pub(super) const TIDY_SIZE_RULE: &str = "a run whose size no tag gives that measures larger than every tagged run of its system on its level is two unrelated lines measured as one; it takes the system's usual tagged size (drainage excepted: its mains outgrow its branches)";

/// [`run_bim_build`]'s tidy of the runs read: a run whose size wasn't read (`size_source`
/// not a tag) and is larger than any tagged run of its system on its level takes the median
/// tagged size; a run over the same two points as one before it (either way, within a foot) is
/// dropped.
/// Never a drain's (Q6716): a drainage system grows downstream, so its building drain or main is
/// rightly larger than every branch its labels size (a main whose own label the reader didn't
/// attach is no measuring error to cut down to the branches' tags). A size set so is kept on the
/// run as a correction beside the size it was read at, with the reason, never silently.
/// (Sizes set, runs dropped.)
pub(super) fn tidy_runs(runs: &mut Vec<cadaddy_walk3d::MepRun>, upf: f64, ducts: &BTreeSet<String>) -> (usize, usize) {
    let sized_here = |r: &cadaddy_walk3d::MepRun| !super::ugplan::is_drainage(&r.system);
    // A round pipe's size is its one dimension: its area goes as its square.
    let area = |s: &[f64; 2]| if s[1] > 0.0 { s[0] * s[1] } else { s[0] * s[0] };
    let text = |s: &[f64; 2]| if s[1] > 0.0 { format!("{}x{}", s[0], s[1]) } else { format!("{}\"", s[0]) };
    let mut tagged: BTreeMap<(String, String), Vec<[f64; 2]>> = BTreeMap::new();
    for r in runs.iter().filter(|r| r.size_source == "tag" && sized_here(r)) {
        tagged.entry((r.system.clone(), r.level.clone())).or_default().push(r.size_in);
    }
    let mut sized = 0;
    for r in runs.iter_mut().filter(|r| r.size_source != "tag" && sized_here(r)) {
        let Some(sizes) = tagged.get(&(r.system.clone(), r.level.clone())) else { continue };
        let biggest = sizes.iter().map(|s| s[0].max(s[1])).fold(0.0, f64::max);
        if r.size_in[0].max(r.size_in[1]) > biggest {
            let mut by_area: Vec<[f64; 2]> = sizes.clone();
            by_area.sort_by(|a, b| area(a).total_cmp(&area(b)));
            if let Some(median) = by_area.get(by_area.len() / 2) {
                r.corrections.push(cadaddy_walk3d::RunCorrection {
                    key: "size".into(),
                    design: format!("{} ({})", text(&r.size_in), r.size_source),
                    corrected: text(median),
                    reason: format!("read larger than every size its system's tags give on {} (the median tagged size taken)", r.level),
                    rule: TIDY_SIZE_RULE.into(),
                });
                r.size_in = *median;
                sized += 1;
            }
        }
    }
    let before = runs.len();
    super::runtidy::drop_repeats(runs, upf, &|r| ducts.contains(&r.system));
    (sized, before - runs.len())
}

/// The objects the architect draws, built and completed by the electrical sheets (Q6612,
/// [`super::crossdisc`]), a standing part of every job's build: each object of a kind the rule data
/// lists, read off the architect's own legends and placed on its level's plan, is completed by the
/// electrical sheets' object of its kind by it in its room (`devices`, on the plans already). What
/// no electrical sheet completes is the finding: an RFI per group (both sheets, the room, both
/// counts, where) and a line of the job's report; its objects are added to `devices` to be built,
/// inferred and unsure, completed by the proposal (the nearest light's type, circuit and control).
/// Never stops the job: a step that can't run says why in its report.
pub(super) fn architect_objects_step(
    s: &mut Session,
    job: &mut GuidedJob,
    devices: &mut Vec<super::readers::ReadDevice>,
    shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)],
    reference: &str,
    typical_views: &BTreeMap<String, Vec<[f64; 4]>>,
    sheet_views: &SheetViews,
) -> Result<Value> {
    use super::crossdisc as cd;
    let clock = web_time::Instant::now();
    let rules = cd::rules();
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else {
        return Ok(json!({"skipped": "no building model yet"}));
    };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // The architect's sheets, each once and whole.
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let arch: Vec<super::printmep::SheetRef> = job_sheet_refs(job)
        .into_iter()
        .map(|r| super::printmep::SheetRef { view: None, ..r })
        .filter(|r| rules.architects(&r.discipline) && (rules.read_kind(&r.kind) || r.kind == "legend") && seen.insert(sheet_key(&r.number)))
        .collect();
    let lettering = |texts: &[cadaddy_mepfix::sheet_facts::TextItem]| {
        let mut h: Vec<f64> =
            texts.iter().filter(|t| t.value.trim().chars().count() <= 6).map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
        h.sort_by(f64::total_cmp);
        h.get(h.len() / 2).copied()
    };
    let titled = |texts: &[cadaddy_mepfix::sheet_facts::TextItem]| {
        texts.iter().any(|t| {
            let u = t.value.trim().to_ascii_uppercase();
            u.split_whitespace().count() <= rules.legend_title_max_words.max(1)
                && rules.legend_title_words.iter().any(|w| u.split(|c: char| !c.is_ascii_alphanumeric()).any(|x| x == w.to_ascii_uppercase()))
        })
    };
    // The legends' rows of the compared kinds (each with its sheet and that sheet's lettering), and
    // each sheet's legend boxes.
    let mut rows: Vec<(cd::LegendRow, String, Option<f64>)> = Vec::new();
    let mut boxes: BTreeMap<String, Vec<[f64; 4]>> = BTreeMap::new();
    let mut unread: Vec<(usize, String)> = Vec::new();
    {
        let d = s.doc()?;
        for sh in &arch {
            let sub = super::printmep::sheet_drawing(d, sh);
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            if !titled(&texts) {
                continue;
            }
            let pieces = cd::sheet_pieces(&sub);
            let l = cd::legends(&texts, &pieces, rules);
            boxes.entry(sheet_key(&sh.number)).or_default().extend(l.boxes.iter().copied());
            let h = lettering(&texts);
            rows.extend(l.rows.into_iter().map(|r| (r, sh.number.clone(), h)));
            unread.extend(l.unread.into_iter().map(|(k, w)| (k, format!("{}: {w}", sh.number))));
        }
    }
    let mut report = json!({
        "architect_sheets": arch.len(),
        "legend_rows": rows.iter().map(|(r, sh, _)| format!("{sh}: {} ({})", r.words, rules.kinds.get(r.kind).map_or("", |k| k.kind.as_str()))).collect::<Vec<_>>(),
    });
    // The architect's objects: each legend row's drawing on each of the architect's sheets read.
    let row_list: Vec<cd::LegendRow> = rows.iter().map(|(r, _, _)| r.clone()).collect();
    let mut hits: Vec<(String, [f64; 2], usize)> = Vec::new();
    let mut plain: BTreeSet<usize> = BTreeSet::new();
    if !row_list.is_empty() {
        let d = s.doc()?;
        for sh in arch.iter().filter(|sh| rules.read_kind(&sh.kind)) {
            let key = sheet_key(&sh.number);
            let sub = super::printmep::sheet_drawing(d, sh);
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            let here = lettering(&texts);
            let units: Vec<f64> = rows
                .iter()
                .map(|(_, from, h)| if sheet_key(from) == key { 1.0 } else { here.zip(*h).map_or(1.0, |(a, b)| if b > 0.0 { a / b } else { 1.0 }) })
                .collect();
            let region = job.sheet_regions.iter().find(|r| sheet_key(&r.number) == key);
            let area = region.map_or(sh.rect, |r| r.area.unwrap_or(r.rect));
            let mut exclude: Vec<[f64; 4]> = boxes.get(&key).cloned().unwrap_or_default();
            exclude.extend(symbol_table_rects(&texts));
            exclude.extend(region.and_then(|r| r.title_block));
            exclude.extend(typical_views.get(&key).into_iter().flatten().copied());
            let pieces = cd::sheet_pieces(&sub);
            // (Never smaller than half the sheet's lettering: smaller is lettering's strokes.)
            let (found, p) = cd::find(&row_list, &units, &pieces, area, &exclude, 0.5 * here.unwrap_or(0.0));
            plain.extend(p);
            hits.extend(found.into_iter().map(|f| (sh.number.clone(), [f.at.x, f.at.y], f.row)));
        }
    }
    // The legend rows whose drawing the job can't read (a plain outline, a row with no drawing
    // read): their objects are not built from the architect's sheets, said so.
    let mut not_read: Vec<String> = unread.iter().map(|(_, w)| w.clone()).collect();
    not_read.extend(plain.iter().filter_map(|&i| row_list.get(i)).map(|r| r.words.clone()));
    not_read.sort();
    not_read.dedup();
    report["legend_rows_not_read"] = json!(not_read);
    report["architect_found"] = json!(hits.len());
    // Onto their levels' plans: the architect's ceiling plans registered beside the floor plans
    // (as the devices' sheets are), on a copy of the spec's sheet links.
    let mut objs: Vec<cd::Obj> = Vec::new();
    // Each architect object found: its sheet point and its sheet's import span (for its crop).
    let mut origin: Vec<Option<([f64; 2], Option<(u64, u64)>)>> = Vec::new();
    let mut not_placed = 0usize;
    // Each sheet's objects found and placed (a typical room's view is placed by its rooms).
    let mut by_sheet: BTreeMap<String, [usize; 2]> = BTreeMap::new();
    if !hits.is_empty() {
        let mut sp_all = sp.clone();
        let hit_sheets: BTreeSet<String> = hits.iter().map(|(sh, ..)| sheet_key(sh)).collect();
        let extra: Vec<SheetRegion> = job
            .sheet_regions
            .iter()
            .filter(|r| hit_sheets.contains(&sheet_key(&r.number)) && r.kind == "rcp")
            .map(|r| SheetRegion { kind: "plan".into(), ..r.clone() })
            .collect();
        add_sheet_links(&mut sp_all, &extra);
        let d = s.doc()?;
        let (place, _) =
            arch_placer(d, &sp_all, shells, enlarged_fits(job), &sheet_import_scales(job), reference, sheet_views, room_types(&job_rooms(job)));
        let spans: BTreeMap<String, (u64, u64)> = arch.iter().filter_map(|sh| Some((sheet_key(&sh.number), sh.span?))).collect();
        for (sheet, at, row) in &hits {
            let Some(r) = rows.get(*row) else { continue };
            by_sheet.entry(sheet.clone()).or_default()[0] += 1;
            let Some(region) = job.level_at(*at).filter(|g| g.not_built.is_empty()) else {
                not_placed += 1;
                continue;
            };
            let mut placed_any = false;
            for level in region.all_levels() {
                let Some(m) = place(*at, &level) else { continue };
                placed_any = true;
                objs.push(cd::Obj {
                    kind: r.0.kind,
                    level,
                    at: m.apply(*at),
                    sheet: sheet.clone(),
                    architect: true,
                    what: r.0.words.clone(),
                    ..cd::Obj::default()
                });
                origin.push(Some((*at, spans.get(&sheet_key(sheet)).copied())));
            }
            if placed_any {
                by_sheet.entry(sheet.clone()).or_default()[1] += 1;
            } else {
                not_placed += 1;
            }
        }
    }
    report["by_sheet"] =
        json!(by_sheet.iter().map(|(k, v)| (k.clone(), json!({"found": v[0], "placed": v[1]}))).collect::<serde_json::Map<String, Value>>());
    report["architect_placed"] = json!(objs.len());
    report["architect_not_placed"] = json!(not_placed);
    // The engineer's: the read devices of each kind on its disciplines' sheets (on the plans now);
    // a device read off the architect's own sheet is the architect's, built already.
    let discipline_of = |sheet: &str| {
        let key = sheet_key(sheet);
        job.sheet_regions
            .iter()
            .find(|r| sheet_key(&r.number) == key)
            .map_or_else(|| cadaddy_mepfix::sheet_facts::discipline_of(&key), |r| r.discipline.clone())
    };
    for dv in devices.iter() {
        let kind = super::unitmarks::kind_of(dv);
        let disc = discipline_of(&dv.sheet);
        let Some(k) = rules.kinds.iter().position(|k| k.is_engineers(&kind, &dv.ifc_class)) else { continue };
        let Some(rule) = rules.kinds.get(k) else { continue };
        let architect = rules.architects(&disc);
        if !architect && !rule.engineers_sheet(&disc) {
            continue;
        }
        objs.push(cd::Obj {
            kind: k,
            level: dv.level.clone(),
            at: dv.at,
            sheet: dv.sheet.clone(),
            architect,
            what: dv.tag.clone(),
            circuit: dv.circuit.clone(),
            leg: dv.leg.clone(),
            wall: kind.contains("wall"),
        });
        origin.push(None);
    }
    let rooms: Vec<cd::Room> = job_rooms(job).into_iter().map(|(name, level, outline, number)| cd::Room { level, name, number, outline }).collect();
    let done = cd::complete(&objs, &rooms, rules, upf);
    let (rfis, lines, sketches, added) = architect_objects_built(s, job, rules, &done, &objs, &origin, &rooms, upf, devices)?;
    // What was required of the architect's objects, per kind: completed by an electrical sheet, or open.
    report["requirements"] = json!(rules
        .kinds
        .iter()
        .filter_map(|k| {
            let (a, e) = done.objects.get(&k.name).copied().unwrap_or_default();
            let completed = done.completed.get(&k.name).copied().unwrap_or_default();
            (a > 0).then(|| (k.name.clone(), json!({"requires": k.requires, "architect": a, "completed_by_electrical": completed, "open": a.saturating_sub(completed), "electrical": e})))
        })
        .collect::<serde_json::Map<String, Value>>());
    report["objects"] =
        json!(done.objects.iter().map(|(k, (a, e))| (k.clone(), json!({"architect": a, "engineer": e}))).collect::<serde_json::Map<String, Value>>());
    report["roomless"] = json!({"architect": done.roomless.0, "engineer": done.roomless.1});
    report["open_groups"] = json!(done.open.len());
    report["lines"] = json!(lines.iter().take(MAX_COORDINATION_LISTED).collect::<Vec<_>>());
    report["built"] = json!(added);
    report["rfis"] = json!(rfis.len());
    report["sketches"] = json!(sketches);
    report["seconds"] = json!((clock.elapsed().as_secs_f64() * 10.0).round() / 10.0);
    Ok(report)
}

/// Each open group of the architect's and engineers' objects built (sketched, asked or listed),
/// the requirements' RFIs into the spec (a step of [`architect_objects_step`]).
fn architect_objects_built(
    s: &mut Session,
    job: &mut GuidedJob,
    rules: &super::crossdisc::Rules,
    done: &super::crossdisc::Completion,
    objs: &[super::crossdisc::Obj],
    origin: &[Option<([f64; 2], Option<(u64, u64)>)>],
    rooms: &[super::crossdisc::Room],
    upf: f64,
    devices: &mut Vec<super::readers::ReadDevice>,
) -> Result<(Vec<cadaddy_walk3d::Rfi>, Vec<String>, usize, usize)> {
    use super::crossdisc as cd;
    // The engineer's sheets of a level, for the group's other side.
    let engineer_sheets = |kind: usize, level: &str| -> Vec<String> {
        let key = cd::level_key(level);
        let Some(rule) = rules.kinds.get(kind) else { return Vec::new() };
        let mut v: Vec<String> = job
            .sheet_regions
            .iter()
            .filter(|r| {
                rule.engineers_sheet(&r.discipline)
                    && matches!(r.kind.as_str(), "plan" | "enlarged_plan")
                    && r.all_levels().iter().any(|l| cd::level_key(l) == key)
            })
            .map(|r| r.number.clone())
            .collect();
        v.sort();
        v.dedup();
        v
    };
    // Each open group: its RFI (with a crop of the architect's sheet where it draws them, the
    // first few), its line, and its objects built, completed by the proposal.
    let crop_dir = super::jobtemp::dir(&job.id).join("architect-objects");
    let mut rfis: Vec<cadaddy_walk3d::Rfi> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut sketches = 0usize;
    let mut added = 0usize;
    for o in &done.open {
        let es = engineer_sheets(o.kind, &o.level);
        lines.push(cd::line(o, objs, rooms, rules, &es));
        let Some(mut rfi) = cd::to_rfi(o, objs, rooms, rules, &es, upf) else { continue };
        if sketches < rules.max_sketches {
            let first = o.architect.iter().find_map(|&i| origin.get(i).copied().flatten());
            if let Some((at, Some(span))) = first
                && let Some(path) =
                    tag_crop(s, at, span, None, &crop_dir, &format!("open-{sketches}"), &rfi.sheets.first().cloned().unwrap_or_default())
            {
                rfi.sketch = Some(path);
                sketches += 1;
            }
        }
        if let Some(rule) = rules.kinds.get(o.kind)
            && let Some(build) = &rule.build
        {
            let p = cd::proposal(o, objs, rule, upf).unwrap_or_default();
            let needs = rule.requires.join(", ");
            for &i in &o.architect {
                // (A device read off the architect's sheet is built already.)
                let (Some(x), Some(Some(_))) = (objs.get(i), origin.get(i)) else { continue };
                let mut notes = vec![
                    (key::CONFIDENCE.to_string(), "unsure".to_string()),
                    ("not_on_electrical".to_string(), format!("from architectural sheet {}; no {needs} on any electrical sheet", x.sheet)),
                    ("rfi".to_string(), rfi.id.clone()),
                ];
                if let Some((t, ft)) = &p.type_mark {
                    notes.push(("proposed_type".into(), format!("{t} (the nearest light's type, {ft:.0} ft off)")));
                }
                notes.push((
                    "proposed_circuit".into(),
                    p.circuit.as_ref().map_or_else(
                        || "a circuit of its room's panel (no circuit of its kind on its level's electrical plans)".to_string(),
                        |(c, ft)| format!("{c} ({}, {ft:.0} ft off)", build.proposed_circuit),
                    ),
                ));
                if !p.control.is_empty() {
                    notes.push(("proposed_control".into(), p.control.clone()));
                }
                devices.push(super::readers::ReadDevice {
                    // Its type proposed from its neighbours (trade practice), so the takeoff and
                    // the estimate price it as one; else the rule's mark.
                    tag: p.type_mark.as_ref().map_or_else(|| build.mark.clone(), |(t, _)| t.clone()),
                    at: x.at,
                    sheet: x.sheet.clone(),
                    level: x.level.clone(),
                    kind: build.kind.clone().into(),
                    kind_source: format!("{} legend: {}", x.sheet, x.what),
                    ifc_class: build.ifc.clone(),
                    derived: format!(
                        "inferred: drawn on the architectural sheet {} ({}); no {needs} on any electrical sheet: completed by proposal ({})",
                        x.sheet, x.what, rfi.id
                    ),
                    made: super::waterfill::INFERRED.into(),
                    notes,
                    ..super::readers::ReadDevice::default()
                });
                added += 1;
            }
        }
        rfis.push(rfi);
    }
    // Into the spec's RFI list, in place of the last build's.
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        sp.rfis.retain(|r| !r.topic.starts_with(cd::COMPLETE_TOPIC));
        let room = cadaddy_walk3d::rfi::MAX_RFIS.saturating_sub(sp.rfis.len());
        let mut ids: BTreeSet<String> = sp.rfis.iter().map(|r| r.id.clone()).collect();
        sp.rfis.extend(rfis.iter().filter(|r| ids.insert(r.id.clone())).take(room).cloned());
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        s.touch();
    }
    // The job's report: one finding at the build step, its groups listed.
    if !lines.is_empty() {
        let listed: Vec<String> = lines.iter().take(MAX_COORDINATION_LISTED).cloned().collect();
        let more = if lines.len() > listed.len() {
            format!("; and {} more (job.explain bim_build architect_objects, rfi.list)", lines.len() - listed.len())
        } else {
            String::new()
        };
        job.add_finding(
            StageName::BimBuild,
            "Objects the architect draws that no electrical sheet completes (type, circuit, control)",
            &format!("{} groups (each an RFI with both sheets and both counts; built inferred and unsure, completed by proposal): {}{more}", lines.len(), listed.join("; ")),
            1,
            vec!["Answer each RFI (rfi.list, topic complete:): the model carries the architect's objects, marked inferred and unsure, completed by the proposal until it is answered".into()],
            None,
            false,
        );
    }
    Ok((rfis, lines, sketches, added))
}

/// Open groups the job's report lists, at most.
pub(super) const MAX_COORDINATION_LISTED: usize = 40;

/// The fill-in pass's waste, vent and duct (Q6216, [`super::fillin`]): on each floor with
/// plumbing fixtures, each fixture's waste and vent line no drain or vent of its floor reaches
/// (a vent: nor its waste stack), and each air terminal no duct of its system reaches, laid in
/// by the trade practice rules (`P-BRANCH-WASTE`, `P-BRANCH-VENT`, `M-BRANCH-DUCT`) off the
/// nearest run of the system, marked inferred with the rule's basis; a fitted fixture's (`fits`)
/// waste and vent at its drain connection ([`super::fixturefit::drain_at`]: a tub's drain end).
/// A finding per trade: what was laid, on what basis, and what no run of its system reaches
/// (still unconnected).
pub(super) fn fill_in_rest(
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    fp: &BuildingFootprint,
    devices: &[super::readers::ReadDevice],
    fits: &[super::fixturefit::Fit],
    schedule: Option<&cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    rough_in: &[cadaddy_mepfix::fixture_schedule::ConnectionRow],
) -> Value {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let drains = super::plumbing::drainage_systems();
    let (fill, products) = (super::waterfill::rules(), super::plumbproducts::rules());
    let lowest = super::plumbing::lowest_storey(sp).map(|l| storey_key(&l));
    let rules = [super::provenance::rule("P-BRANCH-WASTE"), super::provenance::rule("P-BRANCH-VENT")];
    // Each floor with fixtures, by its storey, named as its runs name it (else its level's name).
    // The fixtures are the ones the model builds: the spec's fixture tags (the read ones and the
    // copies set into the rooms of their type), and a read one no tag stands for.
    let mut floors: BTreeMap<String, (String, Vec<super::fillin::FixtureAt>)> = BTreeMap::new();
    let columns = schedule.map(cadaddy_mepfix::fixture_schedule::FixtureSchedule::connection_columns).unwrap_or_default();
    for (level, tag, at) in super::fillin::built_fixtures(sp, devices).into_iter().take(100_000) {
        // Outside the building: misplaced, nothing inferred to it (Q6883).
        if fp.outside_ft(&level, at).is_some() {
            continue;
        }
        let key = storey_key(&level);
        let (row, words, services) = super::plumbing_runs::fixture_row_services(schedule, &columns, &tag);
        let lines = services.lines;
        let name = || {
            sp.mep
                .runs
                .iter()
                .map(|r| &r.level)
                .chain(sp.levels.iter().map(|l| &l.name))
                .find(|n| storey_key(n) == key)
                .map_or_else(|| level.clone(), Clone::clone)
        };
        let sizes = fixture_doc_sizes(&fill, &products, row, rough_in, lowest.as_deref() == Some(key.as_str()));
        // Its waste and vent are joined at its drain connection where it has one apart from its
        // point (a tub's drain end, Q6757), never its middle.
        let drain = super::fixturefit::drain_at(fits, &level, at, 0.01 * upf, &|a, b| storey_key(a) == storey_key(b));
        let at = super::fillin::FixtureAt { at: drain.map_or(at, |d| d.at), what: tag.clone(), words, lines, sizes, at_drain: drain.is_some() };
        match floors.get_mut(&key) {
            Some(f) => f.1.push(at),
            None => {
                let n = name();
                floors.insert(key, (n, vec![at]));
            }
        }
    }
    let mut laid: Vec<cadaddy_walk3d::MepRun> = Vec::new();
    let mut by_system: BTreeMap<String, (usize, usize, f64)> = BTreeMap::new();
    let mut unserved: Vec<String> = Vec::new();
    let mut per_floor = serde_json::Map::new();
    for (key, (level, fixtures)) in &floors {
        let on: Vec<&cadaddy_walk3d::MepRun> = sp.mep.runs.iter().filter(|r| storey_key(&r.level) == *key).collect();
        // A line a plan of the floor draws: only each fixture's leg and arm to it (Q6883).
        let drawn = super::waterfill::drawn_systems(on.iter().copied());
        let fixtures: Vec<super::fillin::FixtureAt> = fixtures
            .iter()
            .map(|f| super::fillin::FixtureAt { lines: f.lines.iter().filter(|l| !drawn.contains(*l)).cloned().collect(), ..f.clone() })
            .collect();
        let fixtures = &fixtures;
        let mut here = serde_json::Map::new();
        for rule in &rules {
            let vents = if rule.systems.iter().any(|s| drains.contains(s)) { Vec::new() } else { drains.clone() };
            for (sys, f) in super::fillin::fixture_lines(level, &on, fixtures, rule, &vents, upf) {
                let ft = f.feet(upf);
                let e = by_system.entry(sys.clone()).or_default();
                e.0 += f.needs;
                e.1 += f.served;
                e.2 += ft;
                unserved.extend(f.unserved.iter().take(20).map(|u| format!("{level}: {u}")));
                here.insert(
                    sys,
                    json!({"needs": f.needs, "served": f.served, "runs": f.runs.len(), "ft": (ft * 10.0).round() / 10.0, "unserved": f.unserved}),
                );
                laid.extend(f.runs);
            }
        }
        if !here.is_empty() {
            per_floor.insert(level.clone(), Value::Object(here));
        }
    }
    let n_plumbing = laid.len();
    if !by_system.is_empty() {
        let lines: Vec<String> = by_system.iter().map(|(k, (n, s, ft))| format!("{k} {s} of {n} ({ft:.0} ft)")).collect();
        let bases: Vec<String> = rules.iter().map(|r| r.basis_for("")).collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("Waste and vent inferred where no plan joins a fixture: {}", lines.join(", ")),
            &format!(
                "Each fixture's line no drain or vent of its floor reaches is run from the nearest one, marked inferred and never reported as drawn. Basis: {}.{}",
                bases.join("; "),
                if unserved.is_empty() {
                    String::new()
                } else {
                    format!(" No run of the system within the rule's reach, still unconnected: {}", unserved.iter().take(20).cloned().collect::<Vec<_>>().join("; "))
                }
            ),
            if unserved.is_empty() { 1 } else { 2 },
            vec!["Check the inferred arms against the enlarged plans' typical connection".into()],
            None,
            false,
        );
    }
    // The air terminals.
    let duct_rule = super::provenance::rule("M-BRANCH-DUCT");
    let ducts = super::fillin::terminal_ducts(sp, &duct_rule, &|a, b| storey_key(a) == storey_key(b));
    let (mut t_needs, mut t_served, mut t_ft, mut t_plenum) = (0usize, 0usize, 0.0, 0usize);
    let mut t_left: Vec<String> = Vec::new();
    for ((level, sys), f) in ducts {
        t_needs += f.needs;
        t_served += f.served;
        t_ft += f.feet(upf);
        t_left.extend(f.unserved.iter().take(20).map(|u| format!("{level} {sys}: {u}")));
        t_plenum += f.plenum.len();
        laid.extend(f.runs);
    }
    if t_needs > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "Branch ducts inferred to {t_served} of {t_needs} air terminals no duct reaches ({t_ft:.0} ft); {t_plenum} return grilles return through the ceiling plenum"
            ),
            &format!(
                "Each is taken off the nearest duct of its system, marked inferred. Basis: {}; a return grille no return duct of its floor reaches: {}.{}",
                duct_rule.basis_for(""),
                super::provenance::rule("M-RETURN-PLENUM").basis_for(""),
                if t_left.is_empty() { String::new() } else { format!(" No duct of the system within reach: {}", t_left.join("; ")) }
            ),
            if t_left.is_empty() { 1 } else { 2 },
            vec!["Check the inferred branches against the mechanical plans".into()],
            None,
            false,
        );
    }
    let n = laid.len();
    sp.mep.runs.extend(laid);
    // No inferred duct lies on a drawn one (Q6882): what does is that duct, dropped and reported.
    let on_drawn = super::fillin::drop_inferred_on_drawn(sp, &|a, b| storey_key(a) == storey_key(b));
    if on_drawn.get("runs_cut").and_then(Value::as_u64).unwrap_or(0) > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "Inferred duct lying on drawn duct dropped: {} ft from {} run(s)",
                on_drawn.get("dropped_ft").and_then(Value::as_f64).unwrap_or(0.0),
                on_drawn.get("runs_cut").and_then(Value::as_u64).unwrap_or(0)
            ),
            &format!(
                "An inferred duct never runs along a drawn one (within both ducts' half widths of its line): there the drawn duct is the duct, and only the part no plan draws stays inferred. Where: {}",
                on_drawn.get("where").map(Value::to_string).unwrap_or_default()
            ),
            1,
            vec!["Check the drawn ducts these inferred connections join against the mechanical plans".into()],
            None,
            false,
        );
    }
    json!({
        "runs": n, "plumbing_runs": n_plumbing, "plumbing": by_system.iter().map(|(k, (n, s, ft))| (k.clone(), json!({"needs": n, "served": s, "ft": (ft * 10.0).round() / 10.0}))).collect::<serde_json::Map<_, _>>(),
        "by_floor": per_floor, "terminals": {"needs": t_needs, "served": t_served, "ft": (t_ft * 10.0).round() / 10.0, "plenum_return": t_plenum, "left": t_left.len()},
        "inferred_duct_on_drawn": on_drawn,
    })
}

/// Dampers (Q6182, [`super::dampers`]): the damper tags of the mechanical plans and enlarged
/// plans as dampers in their ducts at the walls they cross (sized to the duct, at its height),
/// their power (a box at each powered damper on the circuit the electrical notes name, its
/// branch conduit) and fire alarm modules (per the sequence of operations), and the code check of
/// the ducts through rated walls with no damper. Review findings and RFIs for what the documents
/// leave open. After the build: `place` puts a sheet point onto its level's plan.
/// The sprinkler valves the fire protection documents call out (read with the FP, as elements:
/// [`super::fpsupervise`]) each given its tamper and waterflow switches as fire alarm initiating
/// devices at the valve, each on the input the fire alarm documents give it (the addressed points
/// of its sheets and shop drawings, the switches their plans draw), the floor systems' first. A
/// switch they give none is a conflict between the documents: built as the field would install it
/// (a monitor module beside it, inferred, the design kept beside) and raised as an RFI by the
/// requirements (`FA-SUPERVISORY-INPUT`); said in the job's findings.
pub(super) fn fa_supervisory_step(s: &mut Session, job: &mut GuidedJob, shop: &SprinklerFa, result: &mut Value) -> crate::Result<()> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    if !sp.mep.equipment.iter().any(|e| e.kind == super::fpsupervise::VALVE_KIND) {
        return Ok(());
    }
    // The fire alarm sheets of the set: their points lists and risers.
    let mut pages: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> = Vec::new();
    {
        let d = s.doc()?;
        for r in job_sheet_refs(job).into_iter().filter(|r| r.discipline.eq_ignore_ascii_case("FA")).take(MAX_PAGES_READ_AGAIN) {
            pages.push((r.number.clone(), cadaddy_mepfix::sheet_facts::texts(&super::printmep::sheet_drawing(d, &r))));
        }
    }
    let mut inputs = super::fpsupervise::fa_inputs(&pages);
    drop(pages);
    for i in &shop.inputs {
        if !inputs.iter().any(|x| x.address == i.address) {
            inputs.push(i.clone());
        }
    }
    // The switches the design's fire alarm plans draw (when no shop drawing plan draws any).
    let mut drawn = shop.drawn.clone();
    if drawn.is_empty() {
        for dv in &job.devices {
            let kind = device_kind_of(dv);
            if matches!(kind, "tamper_switch" | "flow_switch") {
                let level = if dv.level.is_empty() { String::new() } else { super::printmep::level_name(&dv.level) };
                let address = format!("{} {}", if dv.tag.is_empty() { kind } else { dv.tag.as_str() }, dv.sheet);
                drawn.push((kind.to_string(), level.clone(), address.clone()));
                inputs.push(super::fpsupervise::FaInput {
                    address,
                    text: kind.replace('_', " "),
                    tamper: kind == "tamper_switch",
                    flow: kind == "flow_switch",
                    level,
                    source: dv.sheet.clone(),
                });
            }
        }
    }
    let done = super::fpsupervise::supervise(&mut sp, &inputs, &drawn);
    let new: BTreeSet<String> = done.new.iter().map(|t| t.to_ascii_uppercase()).collect();
    let made = build_new_mep(s, sp, Vec::new(), &new)?;
    progress_line(&format!(
        "  sprinkler supervision: {} valves and flow points; {} tamper and {} waterflow switches ({} drawn by the fire alarm plans); {} switches on {} fire alarm inputs (a dual input takes two); {} switches with no fire alarm input (RFIs), {} monitor modules set (inferred)",
        done.valves,
        done.tamper_switches,
        done.flow_switches,
        done.drawn_by_fa,
        done.addressed,
        done.inputs,
        done.no_input.len(),
        done.modules.len()
    ));
    if !done.no_input.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Sprinkler switches with no fire alarm input",
            &format!(
                "{} tamper or waterflow switches the fire protection documents call for have no input on the fire alarm drawings (a conflict between the documents): each is built with a monitor module beside it (inferred) and raised as an RFI ({})",
                done.no_input.len(),
                done.no_input.iter().take(12).map(|(s, v)| format!("{s} on {v}")).collect::<Vec<_>>().join("; ")
            ),
            2,
            vec!["Ask the fire alarm designer to add inputs for these switches".into()],
            None,
            false,
        );
    }
    let mut v = done.to_json();
    v["elements"] = json!(made.len());
    result["fa_supervisory"] = v;
    Ok(())
}

/// The fire alarm's outputs (read by [`dampers_step`] off the sequence pages) and the schedule
/// notes tying equipment to the fire alarm, against the model as built (Q6647): a fire alarm
/// control (relay) module set beside each object with none on the drawings, inferred with its
/// basis, so the takeoff carries it; the requirements raise what stays open as RFIs.
pub(super) fn fa_outputs_step(s: &mut Session, result: &mut Value) -> crate::Result<()> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let read = sp.mep.fa_outputs.len();
    let done = super::famatrix::complete(&mut sp);
    let findings = super::famatrix::check(&sp);
    let open = findings.iter().filter(|f| f.is_open()).count();
    let new: BTreeSet<String> = done.modules.iter().map(|t| t.to_ascii_uppercase()).collect();
    let made = build_new_mep(s, sp, Vec::new(), &new)?;
    progress_line(&format!(
        "  fire alarm outputs: {read} read off the sequence, {} with schedule ties measured, {open} with no device on the drawings; {} relay modules set (inferred), {} acting on nothing in the model",
        findings.len(),
        done.modules.len(),
        done.unplaced.len()
    ));
    result["fa_outputs"] = json!({
        "read": read, "measured": findings.len(), "open": open, "modules_inferred": done.modules, "elements": made.len(),
        "acting_on_nothing": done.unplaced,
        "outputs": findings.iter().take(100).map(|f| json!({"class": f.class.id, "text": f.text, "sheets": f.sheets,
            "objects": f.targets.len(), "devices": f.devices, "open": f.open.iter().map(|o| &o.0).collect::<Vec<_>>(), "no_power": f.no_power})).collect::<Vec<_>>(),
    });
    Ok(())
}

/// Whether two level names are one level (`Level 2`, `2`, `LEVEL 02`): their digits, else the names.
pub(super) fn same_level_name(a: &str, b: &str) -> bool {
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>().trim_start_matches('0').to_string();
    let (ka, kb) = (key(a), key(b));
    if ka.is_empty() || kb.is_empty() { a.trim().eq_ignore_ascii_case(b.trim()) } else { ka == kb }
}

/// The building's code-analysis sheet: the general sheets', else the architectural ones', the
/// first that gives a construction type; its number and its texts in reading order.
pub(super) fn code_sheet(job: &GuidedJob) -> Option<(String, Vec<String>)> {
    for disc in ["G", "A"] {
        for (number, sub) in non_plan_pages(job, disc) {
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            let words = super::valueeng::reading_order(texts);
            if super::valueeng::construction_type(&words).is_some() {
                return Some((number, words));
            }
        }
    }
    None
}

/// The building spec drafted and stored from the open print set, as the job's build stage drafts
/// it: the set classified (when it isn't yet), its current plan sheets imported side by side and
/// one level per architectural floor plan. For `bim.build` when there is no spec yet (Q5276: an
/// import followed by a build must work without a guided job).
pub(crate) fn draft_from_prints(s: &mut Session) -> Result<Value> {
    let project = super::printset::get_project_handle(s)?;
    if project.sheets.iter().all(|e| e.recognised.is_none()) {
        s.execute("printset.classify", &json!({}))?;
    }
    let project = super::printset::get_project_handle(s)?;
    let index = cadaddy_mepfix::printset::sheet_index(&project);
    if index.sheets.is_empty() {
        return Err(bad(
            "bim.build",
            format!("no sheets were found in {} — check the folder holds the prints (PDF, DXF or DWG)", project.source_dir),
        ));
    }
    let mut job = GuidedJob::new(&project.source_dir, JobGoal::Bim);
    job.sheets = Some(s.execute("printset.sheets", &json!({"current": true}))?);
    job.index = Some(json!({"sheets": index.sheets, "levels": index.levels}));
    ensure_sheets_loaded(s, &mut job)?;
    let levels = building_levels(&job);
    let params = if levels.is_empty() { json!({"store": true}) } else { json!({"store": true, "levels": levels, "stack": true}) };
    s.execute("bspec.draft", &params)
}
