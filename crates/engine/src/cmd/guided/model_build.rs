//! The model build stage (`bim.build` with the job's steps) and its checks.

use super::*;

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

/// One working set of the build, named among those held ([`build_held`]) until it is dropped.
pub(super) struct Held(pub(super) &'static str);

impl Held {
    pub(super) fn new(what: &'static str) -> Self {
        BUILD_HELD.with(|h| *h.borrow_mut().entry(what).or_default() += 1);
        Held(what)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        BUILD_HELD.with(|h| {
            let mut h = h.borrow_mut();
            if let Some(n) = h.get_mut(self.0) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    h.remove(self.0);
                }
            }
        });
    }
}

/// The working sets the build holds now for its later steps.
pub(super) fn build_held() -> Vec<&'static str> {
    BUILD_HELD.with(|h| h.borrow().keys().copied().collect())
}

/// A working set the build reads in several steps (sheet pages read off the drawing or the
/// prints), named while it is held. Each is dropped once the last step that reads it has run:
/// held to the end of the stage, they kept about 0.8 GB of a four-storey print set's pages and
/// placer through the steps after their last reader, where the job's memory peaks (Q6578).
pub(super) struct Kept<T> {
    pub(super) value: T,
    pub(super) _held: Held,
}

impl<T> Kept<T> {
    pub(super) fn new(what: &'static str, value: T) -> Self {
        Kept { value, _held: Held::new(what) }
    }
}

impl<T> std::ops::Deref for Kept<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

/// Where a sheet point goes on its level's plan, as the build keeps it (its sheets' linework,
/// grids and fits): named among the working sets held while it is ([`Held`]).
pub(super) type SheetPlacer = Box<dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>;

/// `place` as the build keeps it: named "sheet placer" among the held working sets while it is.
pub(super) fn held_placer(place: impl Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> + 'static) -> SheetPlacer {
    let held = Held::new("sheet placer");
    Box::new(move |at: [f64; 2], level: &str| {
        let _held = &held;
        place(at, level)
    })
}

pub(super) fn bim_step(s: &mut Session, job: &GuidedJob, step: &str, started: web_time::Instant) {
    let secs = started.elapsed().as_secs_f64();
    // The firestops at the crossings of the runs and walls the step added, moved or removed
    // (Q6781): the steps after the build lay more runs and route the circuits again.
    super::tradeatoms::firestops_after_step(s);
    // What the step changed in the built model goes into its record (Q6403).
    super::buildrec::step(s, step);
    // The caches the step made for the drawing as it was go: the next step makes what it uses
    // again from the model as it is now (the build's footprint climbed step by step, Q6389).
    release_stage_caches();
    // The memory the step left and the working sets still held for later steps (Q6578: the
    // step whose memory stays up, and what it holds).
    let held = build_held();
    let mut data = json!({"stage": "bim_build", "step": step, "elapsed_s": secs, "held": held});
    let mut line = format!("{}: {step} done in {secs:.1} s", progress_tag(job, StageName::BimBuild));
    if let Some((now, _)) = super::memstat::process_mb() {
        data["memory_mb"] = json!(now);
        line.push_str(&format!(" (memory {now} MB)"));
    }
    if !held.is_empty() {
        line.push_str(&format!(" (held for later steps: {})", held.join(", ")));
    }
    report_progress(s, data, &line);
}

/// What the BIM build's steps hand one another (Q6212): each step of [`run_bim_build`] takes the
/// context and reads or sets the fields it names; a working set held for a few steps only
/// ([`Kept`]) is passed from step to step instead, so it goes when its last reader has run.
#[derive(Default)]
pub(super) struct BuildCtx {
    /// The fire alarm shop drawings' inputs for the sprinkler switches (Q6811).
    pub(super) fa_shop_inputs: SprinklerFa,
    /// A general note's panelboard height to top (`PANELBOARDS 6'-6" AFF TO TOP`), for the
    /// panels once their properties are filled.
    pub(super) panel_top: Option<(f64, String)>,
    /// Where a sheet point goes on its level's plan: made once (its view fits are the slow part)
    /// for the MEP and the devices both.
    pub(super) placer: Option<SheetPlacer>,
    /// How the placer put each sheet onto its level's plan (or why it couldn't), for the result.
    pub(super) placer_log: Option<PlacerLog>,
    /// Each sheet's views, read once for every placer the build makes (Q6442).
    pub(super) sheet_views: SheetViews,
    /// The building's shell first: each storey's outline from its exterior walls, before
    /// anything is placed in it (rooms, MEP and devices go inside it).
    pub(super) shells: Option<Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>>,
    /// Each storey's corner of its closed loop of exterior walls, stray pieces outside it left
    /// out: what the storeys are stacked by (Q6735).
    pub(super) loop_corners: Vec<(String, cadaddy_geom::Vec2)>,
    /// Then the corridors, stairs and elevator hoistways inside it, before the rooms.
    pub(super) circulation: Vec<cadaddy_walk3d::Circulation>,
    /// What no registration could put onto the plans, kept out of the model: listed with why in
    /// the job's summary (Q6158).
    pub(super) left_out: Vec<Value>,
    /// Where a floor plan shows a typical room's fixtures or switches otherwise than the enlarged
    /// plan of its type (read when the rooms are stamped; the lighting step's conflicts).
    pub(super) plan_diffs: Vec<super::lighting::PlanDiff>,
    /// The building's levels from its floor plans, for the spec draft.
    pub(super) levels: Vec<Value>,
    /// The circuits whose estimated routes were all in typical-room views (their tags not stored).
    pub(super) room_view_circuits: BTreeSet<String>,
    /// The levels whose plans draw their drainage but no water (found before other floors' room
    /// pipes are laid into their rooms): the fixtures' water is inferred there.
    pub(super) no_water_levels: Vec<String>,
    /// Of them, those a note says another floor's service feeds (Q6738), by storey: that floor
    /// and why.
    pub(super) fed_water: BTreeMap<String, (String, String)>,
    /// The trades' documents read before (a resumed job): the draft starts the spec again.
    pub(super) prev_trades: Option<Value>,
    /// The devices' placement onto the plans, for the result.
    pub(super) placed: Option<Value>,
    /// The fixtures the equipment schedules list, found with the plumbing fixture schedule.
    pub(super) listed: Vec<cadaddy_mepfix::equip_reader::ListedFixture>,
    /// The plumbing fixture schedule's basis when it was read off a picture (Q6895).
    pub(super) schedule_picture: Option<String>,
    /// The plumbing fixture schedule's sheet.
    pub(super) schedule_sheet: String,
    /// The plumbing fixture schedule read.
    pub(super) schedule: Option<cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    /// What was read of the plumbing fixtures (schedule, plan tags), for the fixtureless finding.
    pub(super) fixtures_read: String,
    /// Every plan searched for the set's symbol table (Q6484), for the result.
    pub(super) symbol_report: Value,
    /// The objects the architect draws, completed by the electrical sheets (Q6612).
    pub(super) architect_report: Value,
    /// What the documents exclude, for the result.
    pub(super) exclusions_report: Value,
    /// Each guest unit's own panel against the units the rooms stage read (Q6351).
    pub(super) unit_panels: Value,
    /// The job's circuits but those whose estimated routes were all in typical-room views.
    pub(super) circuits: Vec<cadaddy_walk3d::tags::ElementTag>,
    /// Whose work each document says it is (scope), for the steps after the build.
    pub(super) scope_docs: Vec<super::scope::Doc>,
    /// The slab level's drains its plans give no height (Q6148), for the result.
    pub(super) drain_slope: Value,
    /// The stage's result: what `model.build` returned, with each step's report added.
    pub(super) result: Value,
    /// The typical rooms' ceiling lights moved where their reflected ceiling plans draw them.
    pub(super) ceiling_moved: usize,
    /// The devices whose wall the identity merge removed, set in the wall there now.
    pub(super) reseated: usize,
    /// The controls brought down within reach in accessible rooms (Q6555).
    pub(super) in_reach: usize,
    /// The door hardware devices moved to their door's latch side (Q6605).
    pub(super) late_moved: usize,
    /// How many kinds of element the build counts.
    pub(super) built_count: usize,
    /// The building spec as the provenance step reads it, for the door schedule tally.
    pub(super) sp_now: Option<cadaddy_walk3d::BuildingSpec>,
}

pub(super) fn run_bim_build(s: &mut Session, job: &mut GuidedJob) -> Result<Value> {
    job.mark_fates.clear();
    let mut cx = BuildCtx::default();
    // Ensure sheet content is in the drawing so bspec.draft can read geometry.
    let t = web_time::Instant::now();
    ensure_sheets_loaded(s, job)?;
    bim_step(s, job, "sheets loaded", t);
    step_spec_drafted(s, job, &mut cx)?;
    let legend_pages = step_devices_placed(s, job, &mut cx)?;
    let schedule_no_subs = step_model_built(s, job, &mut cx, legend_pages)?;
    step_circuits_and_model_rooms(s, job, &mut cx, schedule_no_subs)?;
    step_room_volumes(s, job, &mut cx)?;
    let (pages, sched_pages) = step_panel_schedules(s, job, &mut cx)?;
    step_electrical_gear(s, job, &mut cx, &pages, sched_pages)?;
    step_rcp_lights(s, job, &mut cx)?;
    step_fire_alarm_panels(s, job, &mut cx)?;
    step_keynotes(s, job, &mut cx, &pages)?;
    step_dampers(s, job, &mut cx, &pages)?;
    step_fire_alarm_outputs(s, job, &mut cx, &pages)?;
    step_sprinkler_switches(s, job, &mut cx)?;
    step_feeder_routes(s, job, &mut cx)?;
    step_conduit_routes(s, job, &mut cx)?;
    step_underground(s, job, &mut cx, &pages)?;
    step_finished_grade(s, job, &mut cx)?;
    step_properties_filled(s, job, &mut cx)?;
    step_tag_identity(s, job, &mut cx)?;
    step_submittals_applied(s, job, &mut cx)?;
    step_room_wide_keynotes(s, job, &mut cx, &pages)?;
    step_code_rules(s, job, &mut cx)?;
    step_product_data(s, job, &mut cx)?;
    step_lighting(s, job, &mut cx, &pages)?;
    step_devices_on_wall_faces(s, job, &mut cx, pages)?;
    step_outside_floors(s, job, &mut cx)?;
    step_conduit_routes_final(s, job, &mut cx)?;
    step_breakers(s, job, &mut cx)?;
    step_value_engineering(s, job, &mut cx)?;
    step_load_calculation(s, job, &mut cx)?;
    step_print_inventory(s, job, &mut cx)?;
    step_object_forms(s, job, &mut cx)?;
    step_buildings(s, job, &mut cx)?;
    step_provenance(s, job, &mut cx)?;
    step_requirements(s, job, &mut cx)?;
    step_cross_documents(s, job, &mut cx)?;
    step_wall_plausibility(s, job, &mut cx)?;
    Ok(cx.result)
}

fn step_spec_drafted(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx {
        placer,
        placer_log,
        sheet_views,
        shells,
        loop_corners,
        circulation,
        left_out,
        levels,
        room_view_circuits,
        no_water_levels,
        fed_water,
        prev_trades,
        ..
    } = cx;
    let t = web_time::Instant::now();
    // MUST 1: Draft the spec first — bim.build needs it. Without the spec, it errors.
    // With architectural floor plans, the building is theirs: one level per plan (its sheet's
    // rectangle), stacked; the other disciplines' plans add no walls.
    *levels = building_levels(job);
    let draft_params = if levels.is_empty() { json!({"store": true}) } else { json!({"store": true, "levels": levels, "stack": true}) };
    // The circuits whose estimated routes were all in typical-room views (their tags not stored).
    *room_view_circuits = BTreeSet::new();
    // The levels whose plans draw their drainage but no water (found before other floors' room
    // pipes are laid into their rooms): the fixtures' water is inferred there.
    *no_water_levels = Vec::new();
    // Of them, those a note says another floor's service feeds (Q6738), by storey: that floor and why.
    *fed_water = BTreeMap::new();
    // The trades' documents read before (a resumed job): the draft starts the spec again.
    *prev_trades = super::bspec::current(s, "bim_build").ok().map(|(sp, _)| sp).filter(super::tradeatoms::has_facts).map(|sp| sp.trades);
    let draft_result = s.execute("bspec.draft", &draft_params);
    match &draft_result {
        Ok(spec) => {
            // Check for guesses that should be flagged.
            if let Some(guesses) = spec.get("guesses").and_then(Value::as_array) {
                for g in guesses.iter().take(MAX_QUESTIONS_PER_STAGE) {
                    let key = g.get("key").and_then(Value::as_str).unwrap_or("?");
                    let why = g.get("why").and_then(Value::as_str).unwrap_or("unknown reason");
                    let qid = job.next_qid(StageName::BimBuild);
                    let q = Question {
                        id: qid,
                        stage: StageName::BimBuild,
                        question: format!("Building spec guessed {key} ({why}) — accept?"),
                        why: "The building spec was drafted from plan features; some parts are guesses".into(),
                        choices: vec!["Accept guess".into(), "Provide correct value".into()],
                        evidence: Some(QuestionEvidence {
                            crop_png_path: None,
                            sheet: None,
                            at: None,
                            values: Some(g.clone()),
                            handles: Vec::new(),
                            tiled_crops: None,
                            leftovers: Vec::new(),
                        }),
                        default: Some("Accept guess".into()),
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
            }
            job.audit("bspec_draft", "pipeline", None, Some(StageName::BimBuild), Some(json!({"stored": true})));
            // The roof as the documents frame it: its framing from its plans' notes, its
            // parapets from the sections' tops of parapet (Q6314).
            match roof_documents(s, job) {
                Ok(v) if !v.is_null() => job.audit("roof_documents", "pipeline", None, Some(StageName::BimBuild), Some(v)),
                Ok(_) => {}
                Err(e) => progress_line(&format!("  roof framing and parapets not read: {e}")),
            }
            // Each framed floor as its framing plans' notes give it: the joists' depth and
            // spacing by level (Q6400).
            match floor_documents(s, job) {
                Ok(v) if !v.is_null() => job.audit("floor_documents", "pipeline", None, Some(StageName::BimBuild), Some(v)),
                Ok(_) => {}
                Err(e) => progress_line(&format!("  floor framing not read: {e}")),
            }
            // The stud packs the structural typical details and notes give at wall
            // intersections, corners and engineered headers' jambs, by storey (Q6792).
            match wall_pack_documents(s, job) {
                Ok(v) if !v.is_null() => job.audit("wall_pack_documents", "pipeline", None, Some(StageName::BimBuild), Some(v)),
                Ok(_) => {}
                Err(e) => progress_line(&format!("  wall stud packs not read: {e}")),
            }
            // A revision one discipline's sheet carries for an object must reach the other
            // sheets of its level that draw it (Q6650).
            match revision_currency(s, job) {
                Ok(v) if !v.is_null() => job.audit("revision_currency", "pipeline", None, Some(StageName::BimBuild), Some(v)),
                Ok(_) => {}
                Err(e) => progress_line(&format!("  revision currency between sheets not checked: {e}")),
            }
            // The drafted spec is the plans' alone: the M and P plans' runs go back in, each on
            // its level, so the build makes them.
            if let Some(mep) = job.mep.clone().filter(|m| !m.runs.is_empty() || !m.terminals.is_empty() || !m.equipment.is_empty())
                && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
            {
                let runs = mep.runs.len();
                super::printmep::merge_mep(&mut sp, mep, &[]);
                // The circuits' estimated routes just above each level's ceiling; the runs the
                // drawings give no height in their level's plenum, under the floor above.
                super::printcond::seat_heights(&mut sp);
                let seated = super::mep::seat_in_plenum(&mut sp);
                if seated > 0 {
                    progress_line(&format!("  MEP runs with no height of their own seated in their level's plenum: {seated}"));
                }
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                job.audit("mep_merged", "pipeline", None, Some(StageName::BimBuild), Some(json!({"runs": runs})));
            }
            // The door and window schedules the devices stage read go in too: the build sizes each
            // tagged opening from its row, and each door takes its row's number, type, rating and
            // hardware set.
            if let Some(read) =
                job.stage(StageName::Devices).and_then(|st| st.result.as_ref()).and_then(|r| r.get("schedules")).and_then(super::schedules::read_back)
                && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
                && sp.schedule.rows.is_empty()
            {
                let rows = read.rows.len();
                sp.schedule = read;
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                job.audit("opening_schedules", "pipeline", None, Some(StageName::BimBuild), Some(json!({"rows": rows})));
            }
            // The door and window rows the sheet answers gave (Q6836), over the rows read.
            let answered_openings = super::sheetanswers::answered_openings(job);
            if !answered_openings.is_empty()
                && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
            {
                let n = super::sheetanswers::merge_openings(&mut sp.schedule, answered_openings);
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                progress_line(&format!("  door and window schedules: {n} row(s) given by answers"));
                job.audit("answered_opening_schedules", "pipeline", None, Some(StageName::BimBuild), Some(json!({"rows": n})));
            }
            // The rooms stage's rooms go in too: the drafted spec had none, so the build made no
            // room elements (and every later room read traced the whole print set again).
            let read: Vec<Value> = job
                .stage(StageName::Rooms)
                .and_then(|st| st.result.as_ref())
                .and_then(|r| r.get("rooms"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            // How many rooms of a level carry each name: a name several carry is a unit type
            // (every DOUBLE Q of the floor), one a single room carries is that room's (LOBBY).
            let mut named: BTreeMap<(String, String), usize> = BTreeMap::new();
            // And those of the rooms traced on the plan alone (Q6899: a name the room tags no
            // outline was traced round give it too).
            let mut named_traced: BTreeMap<(String, String), usize> = BTreeMap::new();
            for r in &read {
                let level = r.get("level").and_then(Value::as_str).unwrap_or("").to_string();
                let name = r.get("name").and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
                if !super::walls_rooms::untraced_tag(r) {
                    *named_traced.entry((level.clone(), name.clone())).or_default() += 1;
                }
                *named.entry((level, name)).or_default() += 1;
            }
            let found: Vec<cadaddy_walk3d::SpecRoom> = read
                .iter()
                .filter_map(|r| {
                    let name = r.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
                    let number = r.get("number").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()).map(String::from);
                    // A numbered room with a unit type for a name goes by its number alone: a type
                    // label would claim the first room so named. The traced room takes its name
                    // from the labels in its outline.
                    let level = r.get("level").and_then(Value::as_str).unwrap_or("").to_string();
                    let key = (level, name.to_ascii_uppercase());
                    let type_name = named.get(&key).is_some_and(|n| *n > 1);
                    // A room tag no outline was traced round on the plan: traced on its storey's
                    // floor from where the tag is (Q6899). Put there, its name claims no other
                    // room of it: it keeps its name. So does a numbered room whose name only those
                    // tags print again (its tag's place given too).
                    let shared_with_untraced = number.is_some() && type_name && named_traced.get(&key).is_some_and(|n| *n <= 1);
                    let at = r
                        .get("at")
                        .and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?]))
                        .filter(|a| a.iter().all(|v| v.is_finite()) && (super::walls_rooms::untraced_tag(r) || shared_with_untraced));
                    let name = if number.is_some() && type_name && at.is_none() { String::new() } else { name };
                    (!name.is_empty() || number.is_some()).then(|| cadaddy_walk3d::SpecRoom { name, number, at, ..Default::default() })
                })
                .collect();
            if !found.is_empty()
                && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
            {
                for r in found {
                    if !sp.rooms.iter().any(|x| x.name == r.name && x.number == r.number) {
                        sp.rooms.push(r);
                    }
                }
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
            // Each level's region is its architectural floor plan's view: the draft guessed the
            // upper floors' regions from stray objects (slivers), so their walls weren't built.
            // (Its floor plan where one is titled so, not its finish or furniture plan.)
            let arch: Vec<&SheetRegion> =
                job.sheet_regions.iter().filter(|r| r.kind == "plan" && r.not_built.is_empty() && r.discipline.eq_ignore_ascii_case("A")).collect();
            // Each plan with its place among its level's plans (titled as a floor plan, plainly,
            // how many levels it draws): the one the draft read is the one built (Q6676).
            let arch_plans: Vec<(String, [f64; 4], bool, bool, usize)> = floor_plans_first(job, arch)
                .into_iter()
                .map(|r| {
                    let (rect, floor, plain, levels) = plan_rank(job, r);
                    (r.level.clone(), rect, floor, plain, levels)
                })
                .collect();
            if !arch_plans.is_empty()
                && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
            {
                let key = |l: &str| {
                    let l = l.trim().to_ascii_uppercase();
                    let digits: String = l.chars().filter(char::is_ascii_digit).collect();
                    if digits.is_empty() { l.trim_start_matches("LEVEL").trim().chars().take(1).collect() } else { digits }
                };
                for level in &mut sp.levels {
                    let want = key(&level.name);
                    let rects: Vec<([f64; 4], bool, bool, usize)> =
                        arch_plans.iter().filter(|(l, ..)| !l.is_empty() && key(l) == want).map(|x| (x.1, x.2, x.3, x.4)).collect();
                    if let Some(r) = level_plan_rect(rects) {
                        progress_line(&format!("  level {}: region from its architectural plan {:?}", level.name, r.map(|v| v.round())));
                        level.region = Some(r);
                    }
                }
                // A level without a floor plan (the roof) or with a placeholder region takes the
                // region of the level below: a far-off placeholder put its devices a billion units
                // away and the whole-building view framed a dot.
                let mut below: Option<[f64; 4]> = None;
                for level in &mut sp.levels {
                    let placeholder = level.region.is_none_or(|r| r.iter().any(|v| !v.is_finite() || v.abs() > 1.0e8));
                    if placeholder && let Some(r) = below {
                        progress_line(&format!("  level {}: no plan of its own, uses the region below", level.name));
                        level.region = Some(r);
                    }
                    below = level.region.filter(|r| r.iter().all(|v| v.is_finite() && v.abs() <= 1.0e8)).or(below);
                }
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
            // A building of storeys and no roof level (a one-storey set whose roof plan shares
            // the floor plan's sheet, so no plan is the roof's) gets one, at the roof the levels
            // stage read: never no roof at all (Q6772).
            if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
                let read = job.stage(StageName::Levels).and_then(|st| st.result.as_ref()).and_then(super::exterior::roof_reading);
                if let Some(note) = super::exterior::ensure_roof_level(&mut sp, read) {
                    progress_line(&format!("  {note}"));
                    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                }
            }
            // Where each sheet of the set sits, so what lies on the other disciplines' sheets
            // is theirs (not "outside every level's region").
            if !job.sheet_regions.is_empty()
                && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
            {
                add_sheet_links(&mut sp, &job.sheet_regions);
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
            // Runs whose size wasn't read: one larger than any size the system's tags give on its
            // level is two unrelated lines measured; it takes the system's usual tagged size. And a
            // run drawn over the same segment again (traced back and forth) is one run.
            if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
                let upf = sp.units_per_foot;
                let ducts: BTreeSet<String> =
                    sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Duct).map(|y| y.name.clone()).collect();
                let (sized, dropped) = tidy_runs(&mut sp.mep.runs, upf, &ducts);
                if sized + dropped > 0 {
                    progress_line(&format!("  MEP runs tidied: {sized} unread sizes set from the tags, {dropped} repeated runs dropped"));
                    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                }
            }
            // The MEP plans' runs, terminals and equipment were read in their own sheet's place
            // (the sheets sit side by side): each is put onto its level's architectural plan by
            // its sheet's registration (shared door and room numbers), so it is in the building.
            // With no architectural plan in the set there is nothing to place onto: the items stay
            // where their sheets draw them.
            // (Or, with no architectural floor plans, onto the plans the floors were taken from.)
            let reference = placement_discipline(job);
            if let Some(reference) = reference.as_deref()
                && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
            {
                let shell = shells
                    .get_or_insert_with(|| {
                        let (shells, found, corners) = building_shells(s, &sp, job);
                        *circulation = found;
                        *loop_corners = corners;
                        shells
                    })
                    .clone();
                let (place, log) = arch_placer(
                    s.doc()?,
                    &sp,
                    &shell,
                    enlarged_fits(job),
                    &sheet_import_scales(job),
                    reference,
                    &sheet_views,
                    room_types(&job_rooms(job)),
                );
                let place = answered_placer(job, place, &log);
                *placer_log = Some(log);
                let sim = placer.insert(held_placer(place));
                // Architecture is the rule: what can't be put onto the plans isn't drawn (a finding).
                let before = (sp.mep.runs.len(), sp.mep.terminals.len(), sp.mep.equipment.len());
                // Which sheets' runs can't be placed (both ends, or one end off the plan), and how
                // much of them: where a registration is missing.
                let upf_runs = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
                // By (an estimated route's piece, sheet on level).
                let mut unplaced: BTreeMap<(bool, String), (usize, f64)> = BTreeMap::new();
                // A circuit's estimated route drawn in a view of rooms (a typical-room plan) that
                // can't be placed: each room's own circuits go in instead (with the devices
                // stamped into the rooms), so it isn't a missing registration.
                let estimated = |r: &cadaddy_walk3d::MepRun| r.system == super::printcond::CIRCUIT_SYSTEM;
                let lost: BTreeSet<String> = sp
                    .mep
                    .runs
                    .iter()
                    .filter(|r| estimated(r) && r.points.first().is_none_or(|p| sim(*p, &r.level).is_none()))
                    .map(|r| sheet_key(&r.source_sheet))
                    .collect();
                let views = if lost.is_empty() { BTreeMap::new() } else { room_view_regions(s.doc()?, job, &lost) };
                let mut in_views = 0usize;
                // Each unplaced key's first run: its sheet, level and the point not placed.
                let mut run_miss: BTreeMap<(bool, String), (String, String, [f64; 2])> = BTreeMap::new();
                // The runs no registration places, with what the report says of them: a typical
                // room's plan's go into its rooms below.
                let mut lost_runs: Vec<((bool, String), f64, cadaddy_walk3d::MepRun)> = Vec::new();
                sp.mep.runs.retain_mut(|r| {
                    let start = r.points.first().and_then(|p| sim(*p, &r.level));
                    let end = start.and_then(|_| r.points.last().and_then(|p| sim(*p, &r.level)));
                    match (start, end) {
                        (Some(t), Some(_)) => {
                            r.points.iter_mut().for_each(|p| *p = t.apply(*p));
                            true
                        }
                        _ if in_room_view(r, &views) => {
                            in_views += 1;
                            if let Some(c) = super::printcond::circuit_of_run(r) {
                                room_view_circuits.insert(c.to_string());
                            }
                            false
                        }
                        _ => {
                            let why = if start.is_some() { " one end" } else { "" };
                            let ft = r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf_runs;
                            // An estimated route's piece is not drawn conduit: said apart, so a
                            // count of unplaced runs is never read as drawn work left out.
                            let key =
                                (estimated(r), format!("{} on {}{why}", if r.source_sheet.is_empty() { "?" } else { &r.source_sheet }, r.level));
                            // The point that wasn't placed, for why (Q6679).
                            let miss = if start.is_some() { r.points.last() } else { r.points.first() };
                            if let Some(p) = miss
                                && !run_miss.contains_key(&key)
                            {
                                run_miss.insert(key.clone(), (r.source_sheet.clone(), r.level.clone(), *p));
                            }
                            if lost_runs.len() < MAX_STAMPED {
                                lost_runs.push((key, ft, r.clone()));
                            } else {
                                let e = unplaced.entry(key).or_default();
                                e.0 += 1;
                                e.1 += ft;
                            }
                            false
                        }
                    }
                });
                // A typical room's plan's pipes and ducts (ENLARGED GUESTROOM - SANITARY): into each
                // room of its type, as its devices are.
                let lost: Vec<cadaddy_walk3d::MepRun> = lost_runs.iter().map(|(_, _, r)| r.clone()).collect();
                let typical = if lost.is_empty() { StampedRuns::default() } else { stamp_typical_runs(s.doc()?, job, &sp, &lost) };
                for ((key, ft, _), taken) in lost_runs.iter().zip(typical.taken.iter().copied().chain(std::iter::repeat(false))) {
                    if !taken {
                        let e = unplaced.entry(key.clone()).or_default();
                        e.0 += 1;
                        e.1 += ft;
                    }
                }
                if !typical.runs.is_empty() {
                    progress_line(&format!(
                        "  MEP runs of typical-room plans stamped into the rooms of their type: {} from {} runs ({:?})",
                        typical.runs.len(),
                        typical.taken.iter().filter(|t| **t).count(),
                        typical.report
                    ));
                    sp.mep.runs.extend(typical.runs);
                }
                // Why each sheet's drawn runs were left out, once every run was asked (the placer's
                // log names the registrations it made on the way).
                let placer_said: Vec<Value> = placer_log.as_ref().and_then(|l| l.lock().ok().map(|l| l.clone())).unwrap_or_default();
                let sheet_boxes = super::identity::sheets_of(Some(&sp));
                let run_why: BTreeMap<(bool, String), String> = run_miss
                    .iter()
                    .filter(|((est, _), _)| !*est)
                    .map(|(k, (sheet, level, p))| {
                        let views = s.doc().ok().and_then(|d| {
                            let b = sheet_boxes.iter().find(|b| sheet_key(&b.number) == sheet_key(sheet))?;
                            Some(own_views_titled(&sheet_views, d, &b.rect))
                        });
                        let sheet = if sheet.is_empty() { "?" } else { sheet.as_str() };
                        (k.clone(), unplaced_why(&placer_said, sheet, level, &view_said(sheet, *p, &views.unwrap_or_default())))
                    })
                    .collect();
                let (lines, out) = unplaced_runs_report(&unplaced, &run_why);
                for l in lines {
                    progress_line(&l);
                }
                left_out.extend(out.into_iter().take(MAX_LEFT_OUT));
                if in_views > 0 {
                    progress_line(&format!("  estimated circuit routes in typical-room views (each room's own circuits instead): {in_views}"));
                }
                // A circuit some of whose route was placed keeps its tag.
                for r in &sp.mep.runs {
                    if let Some(c) = super::printcond::circuit_of_run(r) {
                        room_view_circuits.remove(c);
                    }
                }
                sp.mep.terminals.retain_mut(|t| match sim(t.at, &t.level) {
                    Some(m) => {
                        t.at = m.apply(t.at);
                        true
                    }
                    None => false,
                });
                // The plans' invert notes go with their drains (Q6148).
                sp.mep.inverts.retain_mut(|v| match sim(v.at, &v.level) {
                    Some(m) => {
                        v.at = m.apply(v.at);
                        true
                    }
                    None => false,
                });
                // The units the roof plans read, before their sheets are placed: a tag the floors
                // print once that the roof reads is the roof's unit though its sheet won't line up
                // (Q6897).
                let roof_read = crate::cmd::roofunits::roof_marks(&sp.mep.equipment);
                sp.mep.equipment.retain_mut(|e| match sim(e.min, &e.level) {
                    Some(m) => {
                        let (a, b) = (m.apply(e.min), m.apply(e.max));
                        e.min = [a[0].min(b[0]), a[1].min(b[1])];
                        e.max = [a[0].max(b[0]), a[1].max(b[1])];
                        true
                    }
                    None => false,
                });
                // The drawn runs left out (an estimated route's pieces are counted apart: drawn on no
                // print), the terminals and equipment.
                let left = |est: bool| unplaced.iter().filter(|((e, _), _)| *e == est).map(|(_, (n, _))| *n).sum::<usize>();
                let est_left = left(true);
                let dropped = (left(false), before.1.saturating_sub(sp.mep.terminals.len()), before.2.saturating_sub(sp.mep.equipment.len()));
                for (what, n) in [("mep_terminals", dropped.1), ("mep_equipment", dropped.2)] {
                    if n > 0 {
                        left_out.push(json!({"what": what, "count": n, "why": "no registration puts their sheet's view onto its level's architectural plan: kept out of the model"}));
                    }
                }
                progress_line(&format!(
                    "  MEP onto the plans: {} runs, {} terminals, {} equipment placed; not placeable (no fit to the architecture): {} drawn runs, {} estimated circuit route pieces (drawn on no print), {} terminals, {} equipment",
                    sp.mep.runs.len(),
                    sp.mep.terminals.len(),
                    sp.mep.equipment.len(),
                    dropped.0,
                    est_left,
                    dropped.1,
                    dropped.2
                ));
                // A pipe or duct both an enlarged plan and the floor's plan draw (or two views of
                // one floor, or one sheet's line read twice) is one: the enlarged plan's stays.
                // Each sheet's reading is placed by its own registration, so this is where two
                // sheets' lines of one run first lie together.
                let enlarged: BTreeSet<String> =
                    job_sheet_refs(job).iter().filter(|r| r.kind == "enlarged_plan").map(|r| sheet_key(&r.number)).collect();
                let pipes: BTreeSet<String> =
                    sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Pipe).map(|y| y.name.clone()).collect();
                let ducts: BTreeSet<String> =
                    sp.mep.systems.iter().filter(|y| y.kind == cadaddy_walk3d::MepKind::Duct).map(|y| y.name.clone()).collect();
                let (twice, twice_cut, twice_ft) = super::runtidy::drop_drawn_twice(
                    &mut sp.mep.runs,
                    upf_runs,
                    &|r| pipes.contains(&r.system) || ducts.contains(&r.system),
                    &|sheet| u8::from(!enlarged.contains(&sheet_key(sheet))),
                );
                if twice + twice_cut > 0 {
                    progress_line(&format!(
                        "  pipe and duct runs drawn twice, one kept: {twice} dropped, {twice_cut} cut where a stretch is drawn again ({twice_ft:.0} ft)"
                    ));
                    job.add_finding(
                        StageName::BimBuild,
                        "Pipe drawn twice, one kept",
                        &format!(
                            "{twice} pipe and duct runs lie along another sheet's run of their system (or their own sheet's, traced again) over most of their length and are dropped; {twice_cut} more are drawn again over a stretch, which is cut out, the rest kept: {twice_ft:.1} ft taken out of the takeoff in all. The enlarged plans' runs stay over the floor plans'"
                        ),
                        1,
                        vec!["Check the pipe drawn twice on the plans where the takeoff differs from the plans' own length".into()],
                        None,
                        false,
                    );
                }
                // A water manifold (and its valve) the floor plan and an enlarged plan both draw is
                // one, the enlarged plan's kept as its pipe is (fix-manifolds-not-from-plan-symbols).
                let manifolds_twice =
                    super::manifolds::drop_drawn_twice(&mut sp.mep.equipment, upf_runs, &|sheet| u8::from(!enlarged.contains(&sheet_key(sheet))));
                if manifolds_twice > 0 {
                    progress_line(&format!("  water manifolds and their valves drawn on two sheets, one kept: {manifolds_twice} dropped"));
                }
                // A level whose plans draw its drainage but no water: the plumbers piped it all
                // the same. Over the area where its rooms stack on the floor it is piped like
                // (rules data: the one below, else above), that floor's drawn mains are copied,
                // marked derived; the rest is inferred from its fixtures and its rooms' branches
                // once the fixtures are read. Never passed off as drawn.
                let floor_plan = |r: &cadaddy_walk3d::MepRun| {
                    !enlarged.contains(&sheet_key(&r.source_sheet)) && super::waterfill::provenance(r) == super::waterfill::DRAWN
                };
                let roof = |l: &str| super::wallgen::roof_level(&sp.levels, l);
                let missing_water = levels_without_water(&sp.mep.runs, &floor_plan, &roof);
                let layout_rooms = if missing_water.is_empty() { Vec::new() } else { job_rooms(job) };
                let fill = super::waterfill::rules();
                // What the plumbing plans' notes say feeds those floors (Q6738).
                let feed_notes = if missing_water.is_empty() {
                    Vec::new()
                } else {
                    let mut n = plumbing_feed_notes(s.doc()?, &job.sheet_regions, &fill.feed);
                    n.extend(general_feed_notes(job, &fill.feed));
                    n
                };
                no_water_levels.clone_from(&missing_water);
                for level in missing_water {
                    progress_line(&format!("  {level}: drainage drawn, no domestic water drawn"));
                    let key = storey_key(&level);
                    let learned = job.rules.iter().find(|r| r.key == format!("{WATER_FEED_RULE}{key}")).map(|r| r.value.clone());
                    let derived = match planless_water(&sp, &layout_rooms, &level, &feed_notes, learned.as_deref(), &floor_plan, &fill) {
                        PlanlessWater::Fed { from, basis } => {
                            progress_line(&format!("  {level}: fed from {from}'s water service by the notes: no mains copied ({basis})"));
                            fed_water.insert(key.clone(), (from.clone(), basis.clone()));
                            job.add_finding(
                                StageName::BimBuild,
                                &format!("{level}'s water is fed from {from}"),
                                &format!(
                                    "The plumbing plans draw {level}'s sanitary and vent piping but no domestic water piping, and say {from}'s service feeds it: no water mains are copied onto {level}, and its fixtures' water lines are {from}'s (none inferred on {level}). Basis: {basis}"
                                ),
                                1,
                                vec!["Check the fixtures' connections to the feeding floor's manifolds or riser".into()],
                                None,
                                false,
                            );
                            continue;
                        }
                        PlanlessWater::Asked { from } => {
                            progress_line(&format!("  {level}: no plan or note says how its water is fed: asked, no mains copied"));
                            water_feed_question(job, &level, from.as_deref(), &fill.feed.ask_basis);
                            job.add_finding(
                                StageName::BimBuild,
                                &format!("No water plan for {level}: asked how it is fed"),
                                &format!(
                                    "The plumbing plans draw {level}'s sanitary and vent piping but no domestic water piping, and no plan or note says whether it repeats {} water mains or is fed from another floor's service. No mains are copied onto it until that is answered. Basis: {}",
                                    from.as_deref().map_or_else(|| "another floor's".to_string(), |f| format!("{f}'s")),
                                    fill.feed.ask_basis
                                ),
                                2,
                                vec!["Answer the question: a typical floor of the one below, or fed from its service".into()],
                                None,
                                false,
                            );
                            continue;
                        }
                        PlanlessWater::Copied { derived, basis } => (derived, basis),
                    };
                    let (derived, typical_basis) = derived;
                    let what = match derived {
                        Some(d) => {
                            let mut ft: BTreeMap<&str, f64> = BTreeMap::new();
                            for r in &d.runs {
                                *ft.entry(r.system.as_str()).or_default() +=
                                    r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>() / upf_runs;
                            }
                            let ft: Vec<String> = ft.iter().map(|(k, v)| format!("{k} {v:.0} ft")).collect();
                            let line = format!(
                                "{} of its {} rooms stand on a room of their type on {}: its drawn water mains are copied over that area only, marked derived ({} runs: {})",
                                d.stacked,
                                d.rooms,
                                d.from,
                                d.runs.len(),
                                if ft.is_empty() { "none there".to_string() } else { ft.join(", ") }
                            );
                            progress_line(&format!("  {level}: {line}; rooms that don't stack: {:?}", d.unstacked));
                            sp.mep.runs.extend(d.runs);
                            format!(
                                "{line}. Where the rooms don't stack ({}), the water is inferred from the level's own fixtures and its rooms' branches (see the inferred-water item). Basis: {}",
                                if d.unstacked.is_empty() { "none".to_string() } else { d.unstacked.join(", ") },
                                typical_basis
                            )
                        }
                        None => {
                            progress_line(&format!("  {level}: no floor with drawn water and like rooms to derive it from"));
                            "no floor with drawn water has rooms that lay over its own: its water is inferred from its fixtures and its rooms' branches (see the inferred-water item)".to_string()
                        }
                    };
                    job.add_finding(
                        StageName::BimBuild,
                        &format!("No water plan for {level}: derived where its rooms stack"),
                        &format!(
                            "The plumbing plans draw {level}'s sanitary and vent piping but no domestic water piping. {what}. None of it is reported as drawn; the engineer may confirm it (optional)"
                        ),
                        1,
                        vec!["Check the derived mains against the riser diagram and enlarged details".into()],
                        None,
                        false,
                    );
                }
                // The guest rooms the plumbing plans don't draw take the pipes of a room of their
                // type that they do, as its fixtures do.
                // (Drawn pipes only: a floor's derived mains are no room's to copy.)
                let (room_pipes, room_pipe_report) = copy_room_pipes(s.doc()?, job, &sp.mep.runs, &|r| {
                    pipes.contains(&r.system) && super::waterfill::provenance(r) == super::waterfill::DRAWN
                });
                if !room_pipes.is_empty() {
                    let ft = room_pipes
                        .iter()
                        .map(|r| r.points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum::<f64>())
                        .sum::<f64>();
                    progress_line(&format!(
                        "  pipes laid into the rooms of their type: {} ({:.0} ft; {room_pipe_report:?})",
                        room_pipes.len(),
                        ft / upf_runs
                    ));
                    sp.mep.runs.extend(room_pipes);
                }
                // A derived main where a room's own drawn pipe now runs along it is that pipe.
                let cut = super::waterfill::clip_derived(&mut sp.mep.runs, upf_runs, &fill);
                if cut > 0.0 {
                    progress_line(&format!("  derived water along drawn pipe of its system, taken out: {cut:.0} ft"));
                }
                // An elevator hoistway is closed floor to roof: a duct, pipe or conduit through
                // one is a clash.
                let through = runs_through_hoistways(&sp.mep.runs, &circulation, upf_runs);
                if !through.is_empty() {
                    let mut by: BTreeMap<String, usize> = BTreeMap::new();
                    for r in through.iter().filter_map(|i| sp.mep.runs.get(*i)) {
                        *by.entry(format!("{} on {}", r.system, r.level)).or_default() += 1;
                    }
                    progress_line(&format!("  MEP runs through an elevator hoistway: {} {by:?}", through.len()));
                    job.add_finding(
                        StageName::BimBuild,
                        "MEP through an elevator hoistway",
                        &format!(
                            "{} duct, pipe or conduit runs pass through an elevator shaft, which nothing may run through: {by:?}",
                            through.len()
                        ),
                        3,
                        vec!["Route them round the shaft".into()],
                        None,
                        false,
                    );
                }
                // The reflected ceiling plans set each area's ceiling (a lobby higher, back of
                // house lower): read now the floor's spaces are known, then each run with no
                // height of its own sits over the highest ceiling it passes under, and each
                // diffuser is in its area's ceiling.
                sp.circulation = circulation.clone();
                let rcp_sheets: Vec<&SheetRegion> = job.sheet_regions.iter().filter(|r| r.kind == "rcp").collect();
                let traced: Vec<(String, Vec<[f64; 2]>, String)> = job_rooms(job)
                    .into_iter()
                    .filter_map(|(name, l, outline, n)| {
                        let level = sp.level(&l)?.name.clone();
                        Some((level, outline.iter().map(|v| [v.x, v.y]).collect(), if n.trim().is_empty() { name } else { n }))
                    })
                    .collect();
                let (mut areas, read) = rcp_ceiling_areas(s.doc()?, &sp, &rcp_sheets, &traced);
                for line in &read {
                    progress_line(&format!("  RCP {line}"));
                }
                // And the typical rooms' own ceiling plans, into every room of their type.
                let (typical, tags) = typical_rcp_areas(s.doc()?, &sp, job);
                if tags > 0 {
                    progress_line(&format!("  RCP typical rooms: {tags} height tags read, {} areas set", typical.len()));
                }
                // A typical room's elevations and sections (measured), by room type.
                let measured = typical_elevation_heights(s.doc()?, job);
                if !measured.is_empty() {
                    let said: Vec<String> = measured
                        .iter()
                        .map(|(w, ft, _)| format!("{} {}", w.iter().cloned().collect::<Vec<_>>().join(" "), ft_in_label(*ft)))
                        .collect();
                    progress_line(&format!("  ceilings measured on the typical rooms' elevations and sections: {said:?}"));
                }
                // Each room's height by the rule (A-CEILING-HEIGHT, Q6512): its own RCP tag, the
                // unit RCP of its type, its ceiling type's legend, a section or elevation, only
                // then derived (inferred, asked).
                let rule = super::ceilheight::Rule::load();
                let (cands, other_level) = room_ceiling_candidates(&sp, &areas, &typical, &measured, job);
                let room_levels = spec_room_levels(&sp, job);
                let settled = super::ceilheight::settle(&mut sp, &cands, &rule, &room_levels);
                progress_line(&format!(
                    "  room ceiling heights by rule {} ({} rooms): {:?}; {} left at the level's ceiling (no level); {} where a lower source disagrees; {} rooms of an RCP area's name on another level not given its height",
                    super::ceilheight::RULE,
                    sp.rooms.len(),
                    settled.by_source,
                    settled.unset,
                    settled.disagree.len(),
                    other_level
                ));
                job.audit("ceiling_heights", "pipeline", None, Some(StageName::BimBuild), Some(settled.to_json()));
                // Each rejected room asked (Q6898), at its place on the plan.
                let placed: Vec<(String, Option<String>, [f64; 2], String)> = job_rooms(job)
                    .into_iter()
                    .map(|(name, l, outline, n)| {
                        let k = outline.len().max(1) as f64;
                        let at = [outline.iter().map(|p| p.x).sum::<f64>() / k, outline.iter().map(|p| p.y).sum::<f64>() / k];
                        (name, sp.level(&l).map(|x| x.name.clone()), at, n)
                    })
                    .collect();
                let at_of = |level: &str, room: &str| -> Option<[f64; 2]> {
                    placed
                        .iter()
                        .find(|(name, l, _, n)| {
                            (n.trim().eq_ignore_ascii_case(room) || (n.trim().is_empty() && name.trim().eq_ignore_ascii_case(room)))
                                && l.as_deref().is_none_or(|x| x.eq_ignore_ascii_case(level))
                        })
                        .map(|(_, _, at, _)| *at)
                };
                let asked = super::ceilheight::raise_rfis(&mut sp, &settled, &rule, &at_of);
                if asked > 0 {
                    progress_line(&format!("  room ceiling heights not derived (over a one-storey building's most): {asked} rooms asked"));
                }
                if !settled.rejected.is_empty() {
                    let first = settled.rejected.iter().take(12).map(|(_, r, _, _)| r.clone()).collect::<Vec<_>>().join(", ");
                    let (most, kept) =
                        settled.rejected.iter().fold((0.0f64, f64::NAN), |(m, k), (_, _, ft, left)| (m.max(*ft), if k.is_nan() { *left } else { k }));
                    job.add_finding(
                        StageName::BimBuild,
                        &format!(
                            "Ceiling heights not derived for {} rooms: the storey runs up to {} over them, more than a one-storey building's ceiling",
                            settled.rejected.len(),
                            ft_in_label(most)
                        ),
                        &format!(
                            "No reflected ceiling plan, unit RCP, legend or section gives these rooms a ceiling height ({first}{}), and the underside of what is over them ({} at most) is the roof, parapet or canopy of a one-storey building, not a ceiling: over {} no ceiling is derived where no RCP prints it. They are left at the level's ceiling ({}), marked inferred: {}. The architect should give the heights (optional; alternative: the RCP's heights, or the structure left exposed if the rooms have no ceiling)",
                            if settled.rejected.len() > 12 { ", …" } else { "" },
                            ft_in_label(most),
                            ft_in_label(rule.one_storey_most_ft),
                            if kept.is_finite() { ft_in_label(kept) } else { "none".to_string() },
                            rule.basis
                        ),
                        2,
                        vec!["Give the rooms' ceiling heights (rcp.read or bspec.set rooms ceiling_ft)".into(), "Confirm the level's ceiling height".into()],
                        None,
                        false,
                    );
                }
                if !settled.derived.is_empty() {
                    let mut by: BTreeMap<String, (usize, f64)> = BTreeMap::new();
                    for (level, _, ft, _) in &settled.derived {
                        let e = by.entry(level.clone()).or_insert((0, *ft));
                        e.0 += 1;
                    }
                    let list: Vec<String> = by.iter().map(|(l, (n, ft))| format!("{l}: {n} rooms at {}", ft_in_label(*ft))).collect();
                    let first = settled.derived.iter().take(12).map(|(_, r, _, _)| r.clone()).collect::<Vec<_>>().join(", ");
                    job.add_finding(
                        StageName::BimBuild,
                        &format!("Ceiling heights derived for {} rooms: no RCP, unit RCP, legend or section gives one", settled.derived.len()),
                        &format!(
                            "The reflected ceiling plans, the typical rooms' ceiling plans, the ceiling legend and the sections and elevations give no ceiling height for these rooms ({first}{}). Each is built at the underside of the assembly over it ({}) and marked inferred: {}. Every ceiling device, sprinkler head, diffuser, duct and pipe in the ceiling hangs off it, so the architect should confirm it (optional; alternative: the height the architect gives)",
                            if settled.derived.len() > 12 { ", …" } else { "" },
                            list.join("; "),
                            rule.basis
                        ),
                        2,
                        vec!["Confirm the ceiling heights with the architect".into(), "Give the heights (rcp.read or bspec.set rooms ceiling_ft)".into()],
                        None,
                        false,
                    );
                }
                areas.extend(typical);
                if !areas.is_empty() {
                    let seated = super::mep::seat_in_plenum_under(&mut sp, &areas);
                    let levels: BTreeSet<&str> = areas.iter().map(|a| a.level.as_str()).collect();
                    progress_line(&format!(
                        "  ceilings set per area from the RCPs: {} areas on {levels:?}; {seated} MEP runs and terminals reseated under them",
                        areas.len()
                    ));
                }
                // The typical rooms' mechanical views: each room's PTAC and exhaust fan (with its
                // duct), in their rooms' ceilings now those are known. A PTAC's face grille read as
                // a return grille isn't one.
                let mech = stamp_typical_mech(s.doc()?, &sp, job);
                if !mech.equipment.is_empty() {
                    let ptacs: Vec<([f64; 2], [f64; 2], String)> = sp
                        .mep
                        .equipment
                        .iter()
                        .chain(mech.equipment.iter())
                        .filter(|e| e.kind == "ptac")
                        .map(|e| (e.min, e.max, e.level.clone()))
                        .collect();
                    let reach = PTAC_GRILLE_FT * upf_runs;
                    let before = sp.mep.terminals.len();
                    sp.mep.terminals.retain(|t| {
                        !(t.terminal_kind == "return_grille"
                            && ptacs.iter().any(|(lo, hi, lv)| {
                                *lv == t.level
                                    && t.at[0] >= lo[0] - reach
                                    && t.at[0] <= hi[0] + reach
                                    && t.at[1] >= lo[1] - reach
                                    && t.at[1] <= hi[1] + reach
                            }))
                    });
                    let mut by: BTreeMap<(String, String), usize> = BTreeMap::new();
                    for e in &mech.equipment {
                        *by.entry((e.level.clone(), e.kind.clone())).or_default() += 1;
                    }
                    progress_line(&format!(
                        "  typical rooms' mechanical: {} equipment, {} exhaust ducts stamped {by:?}; {} PTAC faces read as return grilles left out ({:?})",
                        mech.equipment.len(),
                        mech.runs.len(),
                        before - sp.mep.terminals.len(),
                        mech.report
                    ));
                    sp.mep.equipment.extend(mech.equipment);
                    let (gone, relabelled) = drop_fan_duct_repeats(&mut sp.mep.runs, &sp.mep.systems, &mech.runs, upf_runs);
                    if gone > 0 {
                        progress_line(&format!(
                            "  ducts already laid along an exhaust fan's drawn duct (the same duct, now on the exhaust system): {gone} left out; on the plans as {relabelled:?}"
                        ));
                    }
                    sp.mep.runs.extend(mech.runs);
                }
                // The equipment the mechanical schedules list and a plan of a level tags (a roof's
                // heat pumps and outdoor air unit, on their curbs and stands), not built yet (the
                // typical rooms' units are by now): built where its plan tags it, put onto its
                // level's plan by its sheet's registration as the rest of the sheet was (Q6313).
                // Each tag's best place that lines up with its level's plan (a place whose sheet
                // doesn't is passed over for the next, else the tag is said not placeable).
                // The mechanical sheets that aren't plans (schedules, details), when the set has
                // mechanical plans to place anything on.
                let mut m_pages = if job_sheet_refs(job).iter().any(|r| r.discipline.eq_ignore_ascii_case("M") && r.builds()) {
                    non_plan_pages(job, "M")
                } else {
                    Vec::new()
                };
                // The plumbing schedules too (a plumbing fixture schedule's water heaters and
                // expansion tank), placed by the plumbing plans' tags (Q6316); read with the
                // mechanical ones, then set aside (what follows reads the mechanical sheets).
                let m_count = m_pages.len();
                if job_sheet_refs(job).iter().any(|r| r.discipline.eq_ignore_ascii_case("P") && r.builds()) {
                    m_pages.extend(non_plan_pages(job, "P"));
                }
                let found = scheduled_equipment(s, job, &sp, &m_pages);
                m_pages.truncate(m_count);
                let mut found = found?;
                // The air device schedule (Q6318): each diffuser, register and grille type by
                // its mark, for the terminals the plans tag with it.
                if !found.air_devices.is_empty() {
                    progress_line(&format!(
                        "  air device schedule: {} types ({})",
                        found.air_devices.len(),
                        found.air_devices.iter().take(20).map(|t| t.tag.as_str()).collect::<Vec<_>>().join(", ")
                    ));
                    sp.mep.air_device_schedule = std::mem::take(&mut found.air_devices);
                }
                // The air devices the plans tag with the schedule's own marks (Q6698): a mark is
                // an air device's by the schedule that lists it, whatever its letters (`S1`,
                // `R1`), so each symbol a mechanical plan tags with one is that device, put onto
                // its level's plan as the rest of its sheet was. One the plans' reading has
                // already (the same place) is kept, given its mark if it had none.
                if !sp.mep.air_device_schedule.is_empty() {
                    let marks: Vec<String> = sp.mep.air_device_schedule.iter().map(|t| t.tag.clone()).collect();
                    let bottom = sp.mep.band_bottom_ft("terminal").unwrap_or(8.5);
                    let read = super::printmep::marked_air_devices(s.doc()?, &job_sheet_refs(job), job_units_per_foot(s), &marks, bottom);
                    let upf_t = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
                    let (mut added, mut had, mut tagged, mut unplaced) = (0usize, 0usize, 0usize, 0usize);
                    let mut by_mark: BTreeMap<String, usize> = BTreeMap::new();
                    for mut t in read {
                        let Some(m) = sim(t.at, &t.level) else {
                            unplaced += 1;
                            continue;
                        };
                        t.at = m.apply(t.at);
                        let key = cadaddy_mepfix::duct_reader::mark_key(&t.tag);
                        let reach = AIR_DEVICE_SAME_FT * upf_t;
                        let same = sp.mep.terminals.iter_mut().find(|o| {
                            o.level == t.level && (o.at[0] - t.at[0]).hypot(o.at[1] - t.at[1]) <= reach && !o.terminal_kind.starts_with("sprinkler")
                        });
                        if let Some(o) = same {
                            had += 1;
                            if o.tag.trim().is_empty() {
                                o.tag.clone_from(&t.tag);
                                o.cfm = o.cfm.or(t.cfm);
                                tagged += 1;
                            }
                            continue;
                        }
                        if let Some((kind, sys)) = sp
                            .mep
                            .air_device_schedule
                            .iter()
                            .find(|r| cadaddy_mepfix::duct_reader::mark_key(&r.tag) == key)
                            .and_then(super::printmep::air_device_duty)
                        {
                            t.terminal_kind = kind.to_string();
                            t.system = sys.to_string();
                        }
                        *by_mark.entry(t.tag.trim().to_ascii_uppercase()).or_default() += 1;
                        sp.mep.terminals.push(t);
                        added += 1;
                    }
                    if added + had + unplaced > 0 {
                        progress_line(&format!(
                            "  air devices the plans tag with the air device schedule's marks: {added} added {by_mark:?}, {had} read already ({tagged} given their mark), {unplaced} on sheets not placeable"
                        ));
                    }
                }
                let read_n = found.candidates.len();
                found.choose(|e| match sim(e.min, &e.level) {
                    Some(m) => {
                        let (a, b) = (m.apply(e.min), m.apply(e.max));
                        e.min = [a[0].min(b[0]), a[1].min(b[1])];
                        e.max = [a[0].max(b[0]), a[1].max(b[1])];
                        true
                    }
                    None => false,
                });
                if read_n > 0 || !found.unplaced.is_empty() {
                    progress_line(&format!("  scheduled equipment the plans tag: {}", found.report()));
                    if !found.unplaced.is_empty() {
                        let tags: Vec<&str> = found.unplaced.iter().take(20).map(|(t, _)| t.as_str()).collect();
                        job.add_finding(
                            StageName::BimBuild,
                            &format!("{} scheduled piece(s) of equipment no plan places", found.unplaced.len()),
                            &format!(
                                "the mechanical or plumbing schedules list them but no plan of a level tags them, so they are not in the model: {}",
                                tags.join(", ")
                            ),
                            2,
                            vec!["Check the plans (a roof plan, an enlarged plan) for these tags".into()],
                            None,
                            false,
                        );
                    }
                    if !found.not_placeable.is_empty() {
                        let tags: Vec<&str> = found.not_placeable.iter().take(20).map(String::as_str).collect();
                        job.add_finding(
                            StageName::BimBuild,
                            &format!("{} scheduled piece(s) of equipment a plan tags but could not be placed", found.not_placeable.len()),
                            &format!(
                                "the mechanical or plumbing schedules list them and a plan tags them, but no sheet they are tagged on lines up with its level's plan, so they are not in the model (tag, the sheets): {}",
                                tags.join("; ")
                            ),
                            2,
                            vec!["Check that these sheets are assigned to their level and line up with its plan".into()],
                            None,
                            false,
                        );
                    }
                }
                let from = sp.mep.equipment.len();
                sp.mep.equipment.extend(std::mem::take(&mut found.equipment));
                let joined = super::schedequip::join_runs(&mut sp, from);
                if joined > 0 {
                    progress_line(&format!("  scheduled units joined to the drawn runs ending at them: {joined}"));
                }
                // One unit read twice by its tag with and without its number (`AHU` beside
                // `AHU-1`): one, the fuller tag kept (Q6579).
                let merged = super::schedequip::merge_tag_variants(&mut sp.mep.equipment, sp.units_per_foot);
                if !merged.is_empty() {
                    progress_line(&format!(
                        "  equipment read twice by its tag with and without its number, now one: {} ({})",
                        merged.len(),
                        merged.iter().take(10).cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
                // A rooftop unit a floor plan tags (at its duct drop, by its sensor) is on the roof,
                // never on the floor below: the roof's unit kept, else moved over the tag, its drops
                // built from the floor's drawn ducts (Q6897).
                let roof_units = crate::cmd::roofunits::to_roof(&mut sp, &found.rows, &roof_read);
                if !roof_units.is_empty() {
                    progress_line(&format!("  rooftop units the floor plans tag: {}", roof_units.to_json()));
                    if !roof_units.moved.is_empty() {
                        job.add_finding(
                            StageName::BimBuild,
                            &format!("{} rooftop unit(s) only a floor plan tags, set on the roof over the tag", roof_units.moved.len()),
                            &format!(
                                "a rooftop unit stands on the roof over the drops its floor plan tags (M-ROOF-UNIT); no roof plan places these, so each is on the roof over its floor tag (inferred): {}",
                                roof_units.moved.iter().take(20).cloned().collect::<Vec<_>>().join("; ")
                            ),
                            1,
                            vec!["Check each unit's place on the roof plan".into()],
                            None,
                            false,
                        );
                    }
                }
                // The equipment built some other way (a typical room's stamped fan) that a
                // schedule row lists or whose kind's row serves its room: that row's type and
                // data on it (Q6316).
                {
                    let names: BTreeMap<(String, String), String> = sp
                        .rooms
                        .iter()
                        .filter_map(|r| {
                            let n = r.number.clone().filter(|n| !n.trim().is_empty())?;
                            Some(((r.level.clone().unwrap_or_default().to_ascii_lowercase(), n.trim().to_ascii_uppercase()), r.name.clone()))
                        })
                        .collect();
                    // The room on its level, else a room of that number given no level.
                    let room_name = |level: &str, room: &str| {
                        let n = room.trim().to_ascii_uppercase();
                        names
                            .get(&(level.to_ascii_lowercase(), n.clone()))
                            .or_else(|| names.get(&(String::new(), n)))
                            .cloned()
                            .unwrap_or_else(|| room.to_string())
                    };
                    let typed = super::schedequip::type_built(&found.rows, &mut sp.mep.equipment, &room_name);
                    // A box far bigger than its schedule's (or its kind's usual) size is something
                    // else's its tag was read by: that size at its centre (Q6579).
                    let fitted = super::schedequip::fit_oversized(&found.rows, &mut sp.mep.equipment, sp.units_per_foot);
                    if fitted > 0 {
                        progress_line(&format!("  equipment boxes far bigger than the unit, set to its size: {fitted}"));
                    }
                    // Each unit's box from its approved submittal (a substitution's too), its
                    // roof curb's height from the same; the schedule's size beside it (Q6655).
                    let before = super::equipsize::basis_counts(&sp.mep.equipment);
                    if let Some((sized, reading)) = super::equipsize::size_spec(&mut sp, &job.submittals) {
                        let after = super::equipsize::basis_counts(&sp.mep.equipment);
                        progress_line(&format!(
                            "  equipment sized by their approved submittals: {} resized, {} confirmed, {} curbs ({} files read, {} sent back); boxes by basis before {:?}, after {:?}",
                            sized.resized.len(),
                            sized.confirmed,
                            sized.curbs,
                            reading.read.len(),
                            reading.sent_back.len(),
                            before,
                            after
                        ));
                        let diffs: Vec<String> = sized
                            .resized
                            .iter()
                            .take(20)
                            .map(|r| {
                                if r.row.is_empty() {
                                    format!("{}: {} → {} ({})", r.tag, r.was, r.now, r.source)
                                } else {
                                    format!("{}: {} → {} ({}, row \"{}\")", r.tag, r.was, r.now, r.source, r.row)
                                }
                            })
                            .collect();
                        if !diffs.is_empty() {
                            job.add_finding(
                                StageName::BimBuild,
                                &format!("{} piece(s) of equipment built at their approved submittal's size, not the schedule's or the usual size", sized.resized.len()),
                                &format!(
                                    "the field sets the unit the approved submittal shows (M-EQUIP-SUBMITTAL-SIZE); the size it had is kept beside it (the unit, was → built, the page): {}",
                                    diffs.join("; ")
                                ),
                                1,
                                vec!["Check clearances and coordination at the units that grew".into()],
                                None,
                                false,
                            );
                        }
                    }
                    if typed.by_tag + typed.by_room > 0 || !typed.untold.is_empty() {
                        progress_line(&format!(
                            "  built equipment given its schedule row: {} by its tag, {} by the row serving its room; {} with no one row ({:?})",
                            typed.by_tag,
                            typed.by_room,
                            typed.untold.len(),
                            typed.untold.iter().take(5).collect::<Vec<_>>()
                        ));
                    }
                    if !typed.untold.is_empty() {
                        let list: Vec<String> = typed.untold.iter().take(20).map(|(t, can)| format!("{t}: {can}")).collect();
                        job.add_finding(
                            StageName::BimBuild,
                            &format!("{} piece(s) of equipment with no schedule type", typed.untold.len()),
                            &format!(
                                "drawn with their kind's mark and no number, and more than one schedule row of that kind could be theirs, so their type, model and electrical data are not set (the equipment, the rows): {}",
                                list.join("; ")
                            ),
                            2,
                            vec!["Check which schedule row each serves".into()],
                            None,
                            false,
                        );
                    }
                }
                if !found.unscheduled.is_empty() {
                    let tags: Vec<String> = found.unscheduled.iter().take(20).map(|(t, sh)| format!("{t} ({sh})")).collect();
                    progress_line(&format!("  equipment tags the plans print that no schedule lists: {}", tags.join(", ")));
                    job.add_finding(
                        StageName::BimBuild,
                        &format!("{} equipment tag(s) the plans print that no schedule lists", found.unscheduled.len()),
                        &format!(
                            "a plan tags them like the scheduled equipment, but no mechanical or plumbing schedule row lists them, so what they are (type, size, electrical data) is not known (tag, the sheets): {}",
                            tags.join("; ")
                        ),
                        2,
                        vec!["Check the schedules for these tags".into()],
                        None,
                        false,
                    );
                }
                // The typical exhaust risers: each typical room's fan duct up its chase to the roof
                // terminal the roof plan places over it, as the riser details draw (Q6496).
                {
                    let hoods: BTreeSet<String> =
                        sp.mep.equipment.iter().filter(|e| e.kind == "relief_hood").map(|e| e.tag.trim().to_ascii_uppercase()).collect();
                    let hoods: Vec<String> = hoods.into_iter().collect();
                    let details = super::exhaustrisers::riser_details(&m_pages, &hoods);
                    if !details.is_empty() {
                        let d = s.doc()?;
                        // Each mechanical plan's whole sheet (its notes stand beside its views).
                        let mut seen: BTreeSet<String> = BTreeSet::new();
                        let plans: Vec<cadaddy_doc::Drawing> = job_sheet_refs(job)
                            .into_iter()
                            .filter(|r| r.discipline.eq_ignore_ascii_case("M") && r.builds() && seen.insert(r.number.clone()))
                            .take(MAX_STAMP_SHEETS)
                            .map(|r| super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..r }))
                            .collect();
                        let note = super::exhaustrisers::continuous_required(plans.iter().chain(m_pages.iter().map(|(_, p)| p)));
                        let stacked = super::exhaustrisers::stack_fan_ducts(&mut sp, &details, note.as_deref());
                        progress_line(&format!("  typical exhaust risers: {stacked}"));
                    }
                }
                // Each roof unit's line set to the indoor unit its schedule row pairs it with.
                let sets = super::schedequip::line_sets(&mut sp);
                if sets > 0 {
                    progress_line(&format!("  refrigerant line sets from the roof units to the units they serve: {sets}"));
                }
                // Nothing more than 5' outside its storey's shell: past it, it isn't in the
                // building (site work, or a reading put in the wrong place). Out, and said.
                let before_out = (sp.mep.runs.len(), sp.mep.terminals.len(), sp.mep.equipment.len());
                // What lies on its level's plan outside the walls (a patio, a canopy) is on the floor
                // (Q6679).
                let plan_regions = level_plan_regions(&sp);
                let off = |level: &str, p: [f64; 2]| off_the_floor(&shell, &plan_regions, level, p, upf_runs);
                sp.mep.runs.retain(|r| !r.points.iter().any(|p| off(&r.level, *p)));
                sp.mep.terminals.retain(|t| !off(&t.level, t.at));
                sp.mep.equipment.retain(|e| !off(&e.level, e.min) && !off(&e.level, e.max));
                let out = (before_out.0 - sp.mep.runs.len(), before_out.1 - sp.mep.terminals.len(), before_out.2 - sp.mep.equipment.len());
                if out.0 + out.1 + out.2 > 0 {
                    progress_line(&format!(
                        "  MEP outside the building (more than {OUTSIDE_SHELL_FT}' past its storey's shell and off its plan), left out: {} runs, {} terminals, {} equipment",
                        out.0, out.1, out.2
                    ));
                    job.add_finding(
                        StageName::BimBuild,
                        "MEP outside the building",
                        &format!(
                            "{} runs, {} terminals and {} pieces of equipment land more than {OUTSIDE_SHELL_FT} ft outside their storey's walls and off its plan (site work, or a sheet placed wrong); they are not in the model",
                            out.0, out.1, out.2
                        ),
                        2,
                        vec!["Check those sheets' registration onto the plans".into()],
                        None,
                        false,
                    );
                }
                if dropped.0 + dropped.1 + dropped.2 > 0 {
                    job.add_finding(
                        StageName::BimBuild,
                        "MEP items not placed",
                        &format!(
                            "{} drawn runs, {} terminals and {} pieces of equipment are on sheets that don't line up with an architectural plan; they are not drawn{}",
                            dropped.0,
                            dropped.1,
                            dropped.2,
                            if est_left > 0 { format!(" ({est_left} pieces of estimated circuit routes, drawn on no print, are left out too)") } else { String::new() }
                        ),
                        2,
                        vec!["Register those sheets onto their level's plan".into()],
                        None,
                        false,
                    );
                }
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
        }
        Err(e) => {
            // Spec draft failed — this is a finding, not a silent error.
            job.add_finding(
                StageName::BimBuild,
                &format!("Building spec draft failed: {e}"),
                "bspec.draft must succeed before bim.build can run",
                5,
                vec!["Check that rooms and levels were detected".into()],
                None,
                true,
            );
            return Err(bad("bim_build", format!("bspec.draft failed: {e}")));
        }
    }

    bim_step(s, job, "spec drafted (with MEP and sheet links)", t);
    Ok(())
}

fn step_devices_placed(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<Kept<Vec<(String, cadaddy_doc::Drawing)>>> {
    let BuildCtx {
        fa_shop_inputs,
        panel_top,
        placer,
        placer_log,
        sheet_views,
        shells,
        loop_corners,
        circulation,
        left_out,
        plan_diffs,
        no_water_levels,
        fed_water,
        placed,
        listed,
        schedule_picture,
        schedule_sheet,
        schedule,
        fixtures_read,
        symbol_report,
        architect_report,
        exclusions_report,
        unit_panels,
        ..
    } = cx;
    let t = web_time::Instant::now();
    *placed = None;
    // The devices stage's devices, on their levels (bspec.draft started a new spec), before the
    // build: it makes each one an element carrying what was read about it (Q6002).
    // The plumbing fixtures the plumbing plans tag (named by the set's fixture schedule) go in
    // with the devices: placed by their sheets the same way. The schedule may be on any trade's
    // sheet. What was found, for the finding when piped floors get no fixtures.
    let (found_schedule, schedule_pages, listed_now) = super::plumbing_runs::find_plumbing_schedule_added(s.doc()?, job);
    *listed = listed_now;
    if let Some((_, _, sheet)) = &found_schedule
        && !listed.is_empty()
    {
        let said: Vec<String> = listed.iter().take(50).map(|f| format!("{} {} ({} {})", f.tag, f.fixture, f.sheet, f.title)).collect();
        progress_line(&format!(
            "  plumbing fixture schedule on {sheet}: rows it has none for, named by the plumbing sheets' fixture tables: {} [{}]",
            listed.len(),
            said.join("; ")
        ));
    }
    // The rough-in table beside it: what sizes a fixture's waste and vent filled in.
    let rough_in = found_schedule.as_ref().map(|(_, page, _)| rough_in_table(job, page)).unwrap_or_default();
    // read off a picture (a schedule printed as an image, Q6895): its fixtures say so
    *schedule_picture = found_schedule.as_ref().and_then(|(sch, page, sheet)| {
        let (all, picture, sure, _) = super::schedule_tables::picture_texts(page, Some(sch.extent));
        super::schedule_tables::picture_basis(sheet, picture, sure, all)
    });
    if let Some(basis) = &schedule_picture {
        progress_line(&format!("  plumbing fixture schedule {basis}"));
    }
    *schedule_sheet = found_schedule.as_ref().map(|(_, _, sheet)| sheet.clone()).unwrap_or_default();
    // The fixtures' tag as the plumbing legend draws it, where the schedule marks them with bare
    // numbers or letters other symbols share (Q6893).
    let fixture_tag = match &found_schedule {
        Some((sch, page, sheet)) => fixture_tag_legend(s.doc()?, job, sch, page, sheet),
        None => None,
    };
    if let Some(t) = &fixture_tag {
        progress_line(&format!("  plumbing fixture tag the legend draws: {}", t.said()));
    }
    *schedule = found_schedule.map(|(sch, _, _)| sch);
    let schedule_read = schedule.is_some();
    *fixtures_read = match &schedule {
        Some(sch) => format!("the plumbing fixture schedule lists {} tags", sch.rows.len()),
        None => format!("no plumbing fixture schedule was found ({schedule_pages} pages looked at)"),
    };
    // A plumbing plan's fixture tag no schedule row is read for still builds its fixture (Q6878):
    // its letters name it by the trade's abbreviations (rules data; the plan's own note first),
    // made inferred. The devices stage read them, so its fixtures are among the devices it counts
    // (Q6916); their rows join the schedule here, naming, fitting and connecting those fixtures.
    // A mark the equipment schedules read since list is that equipment's, not a fixture.
    let prefix_rows = plan_tag_rows_for_build(s, job);
    if !prefix_rows.rows.is_empty() {
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for r in &prefix_rows.rows {
            *by.entry(r.fixture.to_ascii_lowercase()).or_default() += 1;
        }
        progress_line(&format!(
            "  plumbing fixture tags no schedule row is read for, named by their letters ({TAG_PREFIX_BASIS}; inferred; read by the devices stage): {} tags {by:?}",
            prefix_rows.rows.len()
        ));
        *fixtures_read = format!("{fixtures_read}; {} plan tags no schedule row lists named by their letters", prefix_rows.rows.len());
        match schedule {
            Some(sch) => sch.rows.extend(prefix_rows.rows.iter().cloned()),
            None => *schedule = Some(cadaddy_mepfix::fixture_schedule::FixtureSchedule { rows: prefix_rows.rows.clone(), ..Default::default() }),
        }
    }
    // The typical rooms' plans' marks the device reading left (symbols drawn loose, circuit labels
    // and switch designations no read device took): devices of the job's like the rest, so they
    // go into every room of the type and Validate expects them there (Q6159).
    let devices_clock = web_time::Instant::now();
    let restored = restore_typical_symbols(s.doc()?, job);
    if restored > 0 {
        progress_line(&format!(
            "  typical rooms' plans: devices read off them that were moved onto a floor's plan, put back on their views: {restored}"
        ));
    }
    // (A set with no devices read yet still has its plans searched for the symbol library's.)
    let legend_pages = Kept::new("legend pages", legend_pages(s.doc()?, job));
    let typical = typical_view_marks(s.doc()?, job, &legend_pages);
    if !typical.added.is_empty() {
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        // How each made from a label found its spot (Q6337): a leader's end, the symbol by it,
        // or (to check) the label's point.
        let mut spots: BTreeMap<&str, usize> = BTreeMap::new();
        for dv in &typical.added {
            *kinds.entry(super::unitmarks::kind_of(dv)).or_default() += 1;
            if dv.label_at.is_some() {
                *spots.entry(super::labelspot::Spot::key_of_basis(&dv.spot)).or_default() += 1;
            }
        }
        progress_line(&format!(
            "  typical rooms' plans: marks the device reading left, read now: {} ({:?}; by kind {kinds:?}; made from labels, spot by {spots:?}) in {:.1} s",
            typical.added.len(),
            typical.report,
            devices_clock.elapsed().as_secs_f64()
        ));
        job.devices.extend(typical.added.iter().cloned());
    }
    // Every plan searched for the set's symbol table (Q6484): the shared library's symbols and
    // the set's legend rows, wherever they are drawn as linework.
    // The objects the architect draws, completed by the electrical sheets (Q6612).
    *architect_report = Value::Null;
    *exclusions_report = Value::Null;
    {
        let symbols_clock = web_time::Instant::now();
        let lib = super::symtable::library(None);
        let folder = crate::control_auth::config_dir().map(|d| d.join("symbols"));
        let found = plan_symbols(s, job, &legend_pages, &typical, &lib, folder.as_deref())?;
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        let mut derived = 0usize;
        for dv in &found.added {
            *kinds.entry(super::unitmarks::kind_of(dv)).or_default() += 1;
            derived += usize::from(dv.symbol.as_ref().is_some_and(|y| y.status == "derived"));
        }
        let rows: Vec<String> = found
            .report
            .by_row
            .iter()
            .map(|(id, by)| format!("{id}: {}", by.iter().map(|(sh, n)| format!("{n} on {sh}")).collect::<Vec<_>>().join(", ")))
            .take(60)
            .collect();
        let sheets: Vec<String> = found
            .report
            .by_sheet
            .iter()
            .filter(|(_, c)| c.iter().any(|n| *n > 0))
            .map(|(sh, c)| format!("{sh} {}/{}/{}", c[0], c[1], c[2]))
            .take(80)
            .collect();
        progress_line(&format!(
            "  symbol table on every plan: {} entries ({} changes now); {} plans searched{}; devices found by their drawings: {} ({derived} from the shared library alone, derived; {} typed by a luminaire schedule's mark printed by them; {} typed by their legend's key printed by them) by kind {kinds:?}; copies of devices read already {}; overall plan copies an enlarged plan shows {}; plain outlines with no second cue left out {}; known non-devices {}; another trade's drawings on low-voltage plans {}; questions {} in {:.1} s",
            found.entries,
            found.calibrated,
            found.sheets,
            if found.timed_out { " (time or sheet limit reached: the rest not searched)" } else { "" },
            found.added.len(),
            found.by_schedule_mark,
            found.keyed,
            found.read_already,
            found.enlarged_authority,
            found.uncued,
            found.known_not_devices,
            found.other_trade,
            found.asked,
            symbols_clock.elapsed().as_secs_f64()
        ));
        // Q6884: how the copies found their printed circuits.
        progress_line(&format!(
            "  circuit labels by leader: {}, by distance: {}, unread: {} (devices found by their drawings; unread = plan labels no device took)",
            found.circuits_by_leader, found.circuits_by_distance, found.circuit_labels_unread
        ));
        if !found.enlarged_by.is_empty() {
            progress_line(&format!("  overall plan copies an enlarged plan shows, by kind and sheet: {:?}", found.enlarged_by));
        }
        if !rows.is_empty() {
            progress_line(&format!("  symbol table hits per row: {}", rows.join("; ")));
            progress_line(&format!("  symbol table per sheet (found/devices/asked): {}", sheets.join("; ")));
        }
        if !found.zero_rows.is_empty() {
            progress_line(&format!(
                "  legend rows no plan draws: {} {:?}",
                found.zero_rows.len(),
                found.zero_rows.iter().take(40).collect::<Vec<_>>()
            ));
        }
        if found.timed_out {
            job.add_finding(
                StageName::BimBuild,
                "Symbol search stopped early",
                &format!("the plans' symbol search stopped after {} sheets ({SYMBOL_SEARCH_SECS:.0} s or {MAX_SYMBOL_SHEETS} sheets): the plans after them were not searched", found.sheets),
                2,
                vec!["Report the set's size and sheet count".into()],
                None,
                false,
            );
        }
        *symbol_report = json!({
            "entries": found.entries,
            "changes": found.calibrated,
            "plans_searched": found.sheets,
            "stopped_early": found.timed_out,
            "devices": found.added.len(),
            "derived": derived,
            "by_kind": kinds,
            "keyed": found.keyed,
            "circuit_labels": {"by_leader": found.circuits_by_leader, "by_distance": found.circuits_by_distance, "unread": found.circuit_labels_unread},
            "read_already": found.read_already,
            "enlarged_plan_copies": found.enlarged_authority,
            "no_second_cue": found.uncued,
            "known_not_devices": found.known_not_devices,
            "questions": found.asked,
            "rows_on_no_plan": found.zero_rows,
            "by_row": found.report.by_row,
            "by_sheet": found.report.by_sheet.iter().map(|(sh, c)| (sh.clone(), json!({"found": c[0], "devices": c[1], "asked": c[2]}))).collect::<serde_json::Map<String, Value>>(),
        });
        job.devices.extend(found.added);
    }
    // An enlarged plan's sheet that names no level: its devices are on the level its view
    // registered onto (Q6700).
    let mut devices_now = std::mem::take(&mut job.devices);
    let leveled = levels_from_enlarged(job, &mut devices_now);
    job.devices = devices_now;
    if leveled > 0 {
        progress_line(&format!("  devices on enlarged views of no level, given the level their view registered onto: {leveled}"));
    }
    let mut all_devices = job.devices.clone();
    // Where each plumbing fixture went: onto the fixture the architectural plan draws, or left at
    // its tag (recorded on the model's fixtures once they are in it).
    let mut fixture_fits: Vec<super::fixturefit::Fit> = Vec::new();
    // The plumbing plans' fixture tags read, by mark: what each mark's fixtures came to (Q6893).
    let mut tags_by_mark: BTreeMap<String, usize> = BTreeMap::new();
    if let Some(sch) = &schedule {
        // The schedule's own rows: the plan tags' fixtures are the devices stage's already (Q6916).
        let read_rows = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
            rows: sch.rows.iter().filter(|r| !prefix_rows.basis.contains_key(&r.tag)).cloned().collect(),
            ..sch.clone()
        };
        let (fixtures, left) = if read_rows.rows.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            plumbing_fixtures_in(s.doc()?, job, &read_rows, &sheet_views, fixture_tag.as_ref())
        };
        progress_line(&format!(
            "  plumbing fixture schedule: {} tags; fixtures the plumbing plans tag: {}; tags that are no fixture (in a riser, isometric, schedule or detail view; a keynote's marker): {}",
            read_rows.rows.len(),
            fixtures.len(),
            left.len()
        ));
        *fixtures_read = format!("{fixtures_read}; the plumbing plans ({} sheets) tag {} of them", plumbing_sheets(job).len(), fixtures.len());
        for f in &fixtures {
            *tags_by_mark.entry(f.tag.clone()).or_default() += 1;
            fate(job, &f.handle, MarkFate::object("plumbing fixture", &format!("a tag the plumbing fixture schedule lists ({})", f.tag)));
        }
        for (handle, why) in &left {
            fate(job, handle, MarkFate::not_object(why));
        }
        // A mark the plumbing schedule lists, lettered on a plumbing plan (or the very text a
        // fixture was read from), is the plumbing fixture's: never another trade's device read off
        // a legend's letters (a floor sink's FS is no fire alarm flow switch, Q6705). Equipment, and
        // a row with an electrical connection, keep their own device.
        let fixture_handles: BTreeSet<String> = fixtures.iter().map(|f| f.handle.to_ascii_uppercase()).collect();
        let plain_rows: BTreeSet<&str> = sch.rows.iter().filter(|r| r.electrical.is_empty()).map(|r| r.tag.trim()).collect();
        let on_plumbing = plumbing_sheets(job);
        let others_mark = |dv: &super::readers::ReadDevice| {
            !dv.kind.starts_with("plumbing")
                && !dv.kind.contains("equipment")
                && (fixture_handles.contains(&dv.handle.to_ascii_uppercase())
                    || (plain_rows.contains(dv.tag.trim()) && on_plumbing.contains(&sheet_key(&dv.sheet))))
        };
        let taken: Vec<(String, String, String)> =
            all_devices.iter().filter(|dv| others_mark(dv)).map(|dv| (dv.handle.clone(), dv.tag.clone(), dv.kind.clone())).collect();
        if !taken.is_empty() {
            all_devices.retain(|dv| !others_mark(dv));
            job.devices.retain(|dv| !others_mark(dv));
            for (handle, tag, kind) in &taken {
                fate(
                    job,
                    handle,
                    MarkFate::not_object(&format!(
                        "{tag} is a mark of the plumbing fixture schedule, on a plumbing plan: a plumbing fixture, not a {kind}"
                    )),
                );
            }
            progress_line(&format!("  marks of the plumbing fixture schedule read as other trades' devices, left to the plumbing: {}", taken.len()));
        }
        all_devices.extend(fixtures);
    }
    if !schedule_read {
        progress_line(&format!("  plumbing fixture schedule: none found on {schedule_pages} pages looked at"));
        // A sheet titled for it that prints it as a picture: asked at the agent checkpoint.
        let asked = picture_plumbing_schedules(job);
        if !asked.is_empty() {
            progress_line(&format!("  plumbing fixture schedule printed as a picture, asked to be read off it: {asked:?}"));
            *fixtures_read = format!("{fixtures_read}; printed as a picture on {}: asked", asked.join(", "));
        }
    }
    if schedule.is_some() || !plumbing_sheets(job).is_empty() {
        let stacks = plumbing_stacks(s.doc()?, job);
        if !stacks.is_empty() {
            progress_line(&format!("  waste and vent stacks the plumbing plans letter: {}", stacks.len()));
            all_devices.extend(stacks);
        }
    }
    // Each guest unit's own panel against the units the rooms stage read (Q6351).
    *unit_panels = Value::Null;
    // How the devices go onto the plans (set below when a registration places them).
    job.device_placement = None;
    if !all_devices.is_empty() {
        // Onto the architecture like the MEP: a device that can't be placed is left out.
        // (Or onto the plans the floors were taken from, with no architectural floor plans.)
        let reference = placement_discipline(job);
        // (Not placed onto the architecture, stamped from typical-room plans.)
        let mut counts = (0usize, 0usize);
        // The typical rooms' devices two trades' plans showed at one place: the copies that went.
        let mut merged: Vec<super::readers::ReadDevice> = Vec::new();
        // The stamped rooms' panels (where a typical room's plan letters them), for their circuits.
        let mut room_panels: BTreeMap<String, Vec<(String, [f64; 2])>> = BTreeMap::new();
        let mut panel_rooms: BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)> = BTreeMap::new();
        // The guest rooms whose panel is the typical plan's of the type they vary, by the room: the basis.
        let mut derived_panels: BTreeMap<String, String> = BTreeMap::new();
        // The plans' breaker labels of the feeders to a typical panel, placed (Q6436).
        let mut feeder_marks: Vec<super::gearbuild::PlanLabel> = Vec::new();
        // Each stamped unit's footprint (its typical view's unit box in the room), by its room.
        let mut unit_footprints: BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>)> = BTreeMap::new();
        let mut sleeping: Vec<(String, Vec<cadaddy_geom::Vec2>)> = Vec::new();
        let devices: Vec<super::readers::ReadDevice> = match super::bspec::current(s, "bim_build") {
            Ok((sp, true)) if reference.is_some() => {
                if placer.is_none() {
                    let shell = shells
                        .get_or_insert_with(|| {
                            let (shells, found, corners) = building_shells(s, &sp, job);
                            *circulation = found;
                            *loop_corners = corners;
                            shells
                        })
                        .clone();
                    let (place, log) = arch_placer(
                        s.doc()?,
                        &sp,
                        &shell,
                        enlarged_fits(job),
                        &sheet_import_scales(job),
                        reference.as_deref().unwrap_or("A"),
                        &sheet_views,
                        room_types(&job_rooms(job)),
                    );
                    let place = answered_placer(job, place, &log);
                    *placer_log = Some(log);
                    *placer = Some(held_placer(place));
                }
                let Some(sim_sheet) = placer.as_deref() else { return Err(bad("bim_build", "device placer missing".to_string())) };
                // A typical room's view is no part of a floor: its devices go into the rooms of its
                // type, whatever registration its sheet has. A device in a typical room's view (or
                // one room's) is that view's: stamped into the rooms, never put where its sheet's
                // registration (another view's, the core plan beside it) would take it.
                let device_sheets: BTreeSet<String> = all_devices.iter().map(|dv| sheet_key(&dv.sheet)).collect();
                let views = room_view_regions(s.doc()?, job, &device_sheets);
                let in_view = |dv: &super::readers::ReadDevice| {
                    views
                        .get(&sheet_key(&dv.sheet))
                        .is_some_and(|rs| rs.iter().any(|r| dv.at[0] >= r[0] && dv.at[0] <= r[2] && dv.at[1] >= r[1] && dv.at[1] <= r[3]))
                };
                let placeable = |dv: &super::readers::ReadDevice| if typical.holds(dv) || in_view(dv) { None } else { sim_sheet(dv.at, &dv.level) };
                // Why a device no registration places is left out (Q6679): its sheet registered
                // with the mark off the level's plan, or the view it lies in that none places.
                // Every device asked first (the placer keeps each answer): its log then names every
                // registration it made.
                for dv in &all_devices {
                    let _ = placeable(dv);
                }
                let placer_said: Vec<Value> = placer_log.as_ref().and_then(|l| l.lock().ok().map(|l| l.clone())).unwrap_or_default();
                let sheet_boxes = super::identity::sheets_of(Some(&sp));
                let titled: std::cell::RefCell<BTreeMap<String, TitledViews>> = Default::default();
                let doc_now = s.doc()?;
                let unplaced_said = |dv: &super::readers::ReadDevice| -> String {
                    let sheet = if dv.sheet.is_empty() { "?" } else { dv.sheet.as_str() };
                    let mut titled = titled.borrow_mut();
                    let views = titled.entry(sheet_key(&dv.sheet)).or_insert_with(|| {
                        sheet_boxes
                            .iter()
                            .find(|b| sheet_key(&b.number) == sheet_key(&dv.sheet))
                            .map_or_else(TitledViews::default, |b| own_views_titled(&sheet_views, doc_now, &b.rect))
                    });
                    unplaced_why(&placer_said, sheet, if dv.level.is_empty() { "?" } else { &dv.level }, &view_said(sheet, dv.at, views))
                };
                // Each sheet's registration as the devices go through it: what Validate's overlay
                // maps the sheets' symbols through (Q6645).
                job.device_placement = Some(device_placement(all_devices.get(..job.devices.len()).unwrap_or(&all_devices), |dv| {
                    if typical.holds(dv) || in_view(dv) {
                        Placed::Stamped
                    } else {
                        sim_sheet(dv.at, &dv.level).map_or_else(|| Placed::Nowhere(unplaced_said(dv)), Placed::By)
                    }
                }));
                // A photometric plan's luminaires (its sheet's title, or the view of its sheet they
                // lie in, names one): the lighting designer's copy for the light calculation (Q6888).
                let photometric_sheets: BTreeSet<String> = job
                    .sheets
                    .as_ref()
                    .and_then(|v| v.get("sheets"))
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter(|c| c.get("title").and_then(Value::as_str).is_some_and(crate::cmd::sitework::photometric_title))
                    .filter_map(|c| c.get("number").and_then(Value::as_str).map(sheet_key))
                    .collect();
                let photometric_view = |dv: &super::readers::ReadDevice| {
                    let mut titled = titled.borrow_mut();
                    let views = titled.entry(sheet_key(&dv.sheet)).or_insert_with(|| {
                        sheet_boxes
                            .iter()
                            .find(|b| sheet_key(&b.number) == sheet_key(&dv.sheet))
                            .map_or_else(TitledViews::default, |b| own_views_titled(&sheet_views, doc_now, &b.rect))
                    });
                    let inside = |r: &[f64; 4]| {
                        dv.at[0] >= r[0].min(r[2]) && dv.at[0] <= r[0].max(r[2]) && dv.at[1] >= r[1].min(r[3]) && dv.at[1] <= r[1].max(r[3])
                    };
                    let area = |r: &[f64; 4]| ((r[2] - r[0]) * (r[3] - r[1])).abs();
                    views
                        .0
                        .iter()
                        .filter(|(r, _)| inside(r))
                        .min_by(|a, b| area(&a.0).total_cmp(&area(&b.0)))
                        .is_some_and(|(_, t)| crate::cmd::sitework::photometric_title(t))
                };
                let from_photometric = |dv: &super::readers::ReadDevice| {
                    super::devices_marks::read_luminaire(dv) && (photometric_sheets.contains(&sheet_key(&dv.sheet)) || photometric_view(dv))
                };
                let mut photometric_flags: Vec<bool> = Vec::new();
                let out: Vec<_> = all_devices
                    .iter()
                    .filter_map(|dv| {
                        let m = placeable(dv)?;
                        photometric_flags.push(from_photometric(dv));
                        let mut dv = dv.clone();
                        dv.at = m.apply(dv.at);
                        Some(dv)
                    })
                    .collect();
                progress_line(&format!("  devices onto the plans: {} placed, {} not placeable", out.len(), all_devices.len() - out.len()));
                // Nothing more than 5' outside its storey's shell (as for the MEP).
                let upf_dev = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
                // A photometric plan adds only the luminaires no lighting plan covers (Q6888): its
                // copy of a lighting plan's fixture is not built again.
                let out = drop_photometric_copies(job, out, &photometric_flags, shells.as_deref().unwrap_or(&[]), upf_dev, left_out);
                let placed_n = out.len();
                let plan_regions = level_plan_regions(&sp);
                let out: Vec<_> = out
                    .into_iter()
                    .filter(|dv| {
                        let outside = off_the_floor(shells.as_deref().unwrap_or(&[]), &plan_regions, &dv.level, dv.at, upf_dev);
                        if outside {
                            let why =
                                format!("lands more than {OUTSIDE_SHELL_FT} ft outside its storey's walls (site work, or its sheet placed wrong)");
                            fate(job, &dv.handle, MarkFate::left_out(device_kind_of(dv), super::inventory::NOT_BUILT, &why));
                        }
                        !outside
                    })
                    .collect();
                if out.len() < placed_n {
                    let n = placed_n - out.len();
                    progress_line(&format!(
                        "  devices outside the building (more than {OUTSIDE_SHELL_FT}' past its storey's shell and off its plan), left out: {n}"
                    ));
                    left_out.push(json!({
                        "what": "devices",
                        "count": n,
                        "why": format!("placed more than {OUTSIDE_SHELL_FT} ft outside their storey's exterior walls and off its architectural plan (site lighting, or a sheet placed wrong): kept out of the model"),
                    }));
                    job.add_finding(
                        StageName::BimBuild,
                        "Devices outside the building",
                        &format!("{n} devices land more than {OUTSIDE_SHELL_FT} ft outside their storey's walls and off its plan (site lighting, or a sheet placed wrong); they are not in the model"),
                        2,
                        vec!["Check those sheets' registration onto the plans".into()],
                        None,
                        false,
                    );
                }
                // A plumbing fixture whose tag lands outside the building is misplaced (a number
                // read off a table or a site plan, its sheet placed wrong): flagged, never built
                // out there (Q6893).
                let mut outside_fixtures: BTreeMap<String, usize> = BTreeMap::new();
                let out: Vec<_> = out
                    .into_iter()
                    .filter(|dv| {
                        if dv.kind != "plumbing fixture" || !outside_shell(shells.as_deref().unwrap_or(&[]), &dv.level, dv.at, upf_dev) {
                            return true;
                        }
                        let why = format!(
                            "its tag {} lands more than {OUTSIDE_SHELL_FT} ft outside its storey's walls: a fixture's tag maps inside the building, so this one is misplaced (read off a table, a site plan, or its sheet placed wrong)",
                            dv.tag
                        );
                        fate(job, &dv.handle, MarkFate::left_out("plumbing fixture", super::inventory::NOT_BUILT, &why));
                        *outside_fixtures.entry(dv.tag.clone()).or_default() += 1;
                        false
                    })
                    .collect();
                if !outside_fixtures.is_empty() {
                    let n: usize = outside_fixtures.values().sum();
                    progress_line(&format!(
                        "  plumbing fixtures whose tags land outside the building (more than {OUTSIDE_SHELL_FT}' past its storey's shell), left out: {n} {outside_fixtures:?}"
                    ));
                    job.add_finding(
                        StageName::BimBuild,
                        "Plumbing fixtures outside the building",
                        &format!(
                            "{n} plumbing fixture tags land more than {OUTSIDE_SHELL_FT} ft outside their storey's walls (by mark: {outside_fixtures:?}); a fixture is inside the building, so they are not built there"
                        ),
                        2,
                        vec!["Check the plumbing sheets' registration onto the plans, and whether those marks are fixture tags".into()],
                        None,
                        false,
                    );
                }
                // The panel schedules (read into the spec later in the build: read here too).
                let schedules =
                    if sp.mep.panel_schedules.is_empty() { panel_schedules(&panel_pages(s.doc()?, job)) } else { sp.mep.panel_schedules.clone() };
                // The plans' breaker labels of the feeders to a typical panel (`SB2-5` in a unit),
                // placed as the devices are: each for the copy of the panel in its room (Q6436).
                let breakers = super::gearbuild::typical_breakers(&schedules);
                if !breakers.is_empty() {
                    let read = feeder_label_marks(s.doc()?, job, &breakers);
                    let n = read.len();
                    for dv in read {
                        let Some(m) = placeable(&dv) else { continue };
                        let at = m.apply(dv.at);
                        if outside_shell(shells.as_deref().unwrap_or(&[]), &dv.level, at, upf_dev) {
                            continue;
                        }
                        feeder_marks.push(super::gearbuild::PlanLabel { text: dv.tag, level: dv.level, at, sheet: dv.sheet });
                    }
                    progress_line(&format!(
                        "  feeder breaker labels on the plans (typical panels' feeders): {n} read, {} placed",
                        feeder_marks.len()
                    ));
                }
                let mut why: BTreeMap<String, usize> = BTreeMap::new();
                // By sheet on level and why (a sheet can have both: marks in a view no registration
                // places, and marks its registration puts off the plan).
                let mut why_said: BTreeMap<(String, String), usize> = BTreeMap::new();
                let unplaced: Vec<&super::readers::ReadDevice> = all_devices.iter().filter(|dv| placeable(dv).is_none()).collect();
                let mut fates: Vec<(String, String, String)> = Vec::new();
                for dv in &unplaced {
                    let at =
                        format!("{} on {}", if dv.sheet.is_empty() { "?" } else { &dv.sheet }, if dv.level.is_empty() { "?" } else { &dv.level });
                    *why.entry(at.clone()).or_default() += 1;
                    let said = unplaced_said(dv);
                    *why_said.entry((at, said.clone())).or_default() += 1;
                    fates.push((dv.handle.clone(), device_kind_of(dv).to_string(), said));
                }
                progress_line(&format!("  devices not placeable by sheet: {why:?}"));
                for ((k, said), n) in why_said.iter().take(MAX_LEFT_OUT) {
                    progress_line(&format!("  devices not placeable, {k}: {n}: {said}"));
                    left_out.push(json!({
                        "what": "devices",
                        "where": k,
                        "count": n,
                        "why": format!("{said} (a typical room's plan stamps its devices into the rooms of its type instead)"),
                    }));
                }
                for (handle, kind, said) in &fates {
                    fate(job, handle, MarkFate::left_out(kind, super::inventory::NOT_PLACEABLE, said));
                }
                let stamp_clock = web_time::Instant::now();
                let StampedRooms {
                    devices: mut stamped,
                    report,
                    authority,
                    panels,
                    rooms,
                    sleeping: guest,
                    footprints,
                    differs,
                    duplicates,
                    derived_panels: derived,
                    fits: view_fits,
                } = stamp_typical_rooms(s.doc()?, job, &out, &unplaced);
                *plan_diffs = differs;
                progress_line(&format!("  typical rooms stamped in {:.1} s", stamp_clock.elapsed().as_secs_f64()));
                for line in view_fit_lines(&view_fits) {
                    progress_line(&line);
                }
                ask_view_fits(job, &view_fits);
                // One room's two copies of a tag at one spot are one device (its plan read it twice).
                let twice = one_per_spot(&mut stamped, upf_dev / 4.0, upf_dev * SAME_FIXTURE_FT);
                if twice > 0 {
                    progress_line(&format!("  typical-room devices read twice at one spot, one kept: {twice}"));
                }
                // The heights the typical rooms' plans print by their devices.
                let heights = typical_heights(s.doc()?, job, &mut stamped, &schedules);
                if heights.notes + heights.elevations > 0 {
                    progress_line(&format!(
                        "  typical rooms' height notes: {} read, {} stamped devices took theirs ({} from the architecture's plans first: {} sheets send locations or heights there {:?}; {} moved to the architecture's symbols, {} of them to the spot its dimensions give (symbols already at their dimensioned spot {}, too far off it and left {}); gangs lettered under one note set in one box {}); interior elevations: {} read, {} devices took their heights (at {:.1} s)",
                        heights.notes,
                        heights.set,
                        heights.from_architecture,
                        heights.deferring_sheets.len(),
                        heights.deferring_sheets,
                        heights.moved,
                        heights.dimensioned,
                        heights.dimension_settled,
                        heights.dimension_too_far,
                        heights.lettered_gangs,
                        heights.elevations,
                        heights.from_elevations,
                        stamp_clock.elapsed().as_secs_f64()
                    ));
                }
                // A keynote by a receptacle that makes it a piece of equipment's (`30A/2P
                // RECEPTACLE FOR <unit>, SET UNDER IT`): the note onto the receptacle, every room's
                // copy of it alike.
                let (markers, keyed) = typical_keynotes(s.doc()?, job, &mut stamped);
                if keyed > 0 {
                    progress_line(&format!("  typical rooms' devices by their keynotes: {markers} markers read, {keyed} devices took theirs"));
                }
                let side_by_side = gang_together(&mut stamped, upf_dev);
                let e_pages = electrical_pages(s.doc()?, job);
                let mut out = out;
                let noted = keynoted_devices(s.doc()?, &e_pages, &mut [&mut out[..]]);
                if !noted.is_empty() {
                    progress_line(&format!("  plans' devices by their keynotes: {} ({noted:?})", noted.values().sum::<usize>()));
                }
                let side_by_side = side_by_side + gang_together(&mut out, upf_dev);
                if side_by_side > 0 {
                    progress_line(&format!("  devices a keynote gangs set side by side in their box: {side_by_side}"));
                }
                // The luminaires built into casework (their plans draw only their junction
                // boxes): laid along their casework at the heights and distances the
                // architecture's casework details dimension (Q6354).
                let laid = casework_luminaires(s.doc()?, job, &mut [&mut out[..], &mut stamped[..]], upf_dev / 12.0);
                if laid.luminaires > 0 {
                    progress_line(&format!(
                        "  casework luminaires (built at their junction boxes): {}; heights from the architecture's casework details {}, laid along their casework {}; types no detail dimensions {:?}",
                        laid.luminaires, laid.heights, laid.moved, laid.undimensioned
                    ));
                }
                // An electrical tag naming mechanical equipment (EF, PTAC) is its connection: at
                // the equipment the room's mechanical plan puts there, not a device of its own.
                let reach = CONNECT_REACH_FT * upf_dev;
                // Equipment in a unit room no plan connects (its feed only a keynote): its
                // connection on the circuit the room's panel schedule names it on.
                // (The panel schedules, read above.)
                drop(e_pages);
                let scheduled = scheduled_connections(&schedules, &sp.mep.equipment, &stamped);
                if !scheduled.is_empty() {
                    progress_line(&format!("  equipment connections from the unit panel's schedule: {}", scheduled.len()));
                    stamped.extend(scheduled);
                }
                let mut connected = connect_to_equipment(&sp.mep.equipment, &mut stamped, reach);
                // A mechanical plan's mark of a typical room's fan or unit is that equipment (built
                // from the mechanical plans with the room), no electrical device of its own.
                let marks = drop_equipment_marks(&mut stamped);
                if marks > 0 {
                    progress_line(&format!("  typical rooms: mechanical plans' equipment marks (the equipment itself), not devices: {marks}"));
                }
                // A typical room's device its circuit's line in the room's panel schedule limits to
                // one floor (`WET BAR (THIRD FLOOR ONLY)`) goes only into that floor's rooms.
                let limited = floor_limited(&schedules, &mut stamped);
                if !limited.is_empty() {
                    let n: usize = limited.values().sum();
                    progress_line(&format!("  typical-room devices a note limits to another floor, left out of these rooms: {n} ({limited:?})"));
                    job.add_finding(
                        StageName::BimBuild,
                        "Devices a note limits to one floor",
                        &format!(
                            "{n} copies of typical-room devices were left out of rooms on other floors: their circuit's line in the panel schedule limits them to one floor ({})",
                            limited.keys().cloned().collect::<Vec<_>>().join("; ")
                        ),
                        1,
                        vec!["Check the floor-only items against the enlarged plans' keynotes".into()],
                        None,
                        false,
                    );
                }
                // One thing two trades' plans of a typical room show is one device.
                merged = super::unitmarks::merge_across_trades(&mut stamped, TRADES_MERGE_FT * upf_dev);
                if !merged.is_empty() {
                    let mut by: BTreeMap<String, usize> = BTreeMap::new();
                    for k in merged.iter().map(super::unitmarks::kind_of) {
                        *by.entry(k).or_default() += 1;
                    }
                    progress_line(&format!("  typical rooms: devices two trades' plans show at one place, one kept: {} ({by:?})", merged.len()));
                }
                room_panels = panels;
                panel_rooms = rooms;
                derived_panels = derived;
                unit_footprints = footprints.iter().map(|(l, r, c, _)| (r.clone(), (l.clone(), c.clone()))).collect();
                sleeping = guest;
                // A room an enlarged plan of its own shows: that plan's devices, not the overall
                // plan's copies of some of them.
                // The floor plans' copies of devices a typical plan stamped where they are.
                if !duplicates.is_empty() {
                    for (i, (of, room)) in &duplicates {
                        if let Some(dv) = out.get(*i) {
                            let why = format!("the typical plan's copy of its {} tag stamped into {room} at its spot is that device", dv.tag.trim());
                            fate(job, &dv.handle, MarkFate::duplicate(device_kind_of(dv), of, &why));
                        }
                    }
                    let mut i = 0usize;
                    out.retain(|_| {
                        let keep = !duplicates.contains_key(&i);
                        i += 1;
                        keep
                    });
                    progress_line(&format!("  floor plans' devices a typical plan stamped at their spot (left out): {}", duplicates.len()));
                }
                // A typical view's copy takes its room's own floor plan's labels where that plan
                // tags it (above); one whose view's label no schedule row or plan of its level
                // supports is asked about.
                let own_labels = stamped.iter().filter(|dv| !dv.circuit_basis.is_empty()).count();
                let (by_row, asked) = template_label_review(&mut stamped, &out, &schedules);
                if own_labels + by_row + asked > 0 {
                    progress_line(&format!(
                        "  typical views' copies on their room's own floor plan's circuit: {own_labels}; on their level's schedule row for the same use: {by_row}; view labels no schedule row or plan of the room's level supports (asked): {asked}"
                    ));
                }
                // A floor plan's device found by its drawing (Q6484) in a room a typical view
                // stamped: that view shows the room's devices (no second count).
                let level_key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
                let in_unit = |dv: &super::readers::ReadDevice| {
                    dv.symbol.is_some()
                        && footprints.iter().any(|(l, _, c, _)| {
                            level_key(l) == level_key(&dv.level) && cadaddy_geom::point_in_polygon(c, cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]))
                        })
                };
                let n = out.len();
                out.retain(|dv| !in_unit(dv));
                if out.len() < n {
                    progress_line(&format!(
                        "  floor plans' symbols found by their drawings in a room a typical view stamped (that view counts them), left out: {}",
                        n - out.len()
                    ));
                }
                // A device of the plans in no room but in a unit's footprint (its bath, its entry:
                // the unit's label's room leaves them out) is that unit's.
                // (What a unit's own plans show: its stamped tags; and plumbing, which its plumbing
                // plans give. A corridor's sconce by the unit's door is the corridor's.)
                let mut own: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
                // The panels the unit's own devices are on (its load center).
                let mut fed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
                for dv in &stamped {
                    own.entry(dv.room.clone()).or_default().insert(format!("{}@{}", dv.tag.trim().to_ascii_uppercase(), units_trade(&dv.sheet)));
                    if let Some(p) = super::propfill::panel_of(&dv.circuit) {
                        fed.entry(dv.room.clone()).or_default().insert(p.to_ascii_uppercase());
                    }
                }
                // Each unit's type (the words of its name: SINGLE Q), for the fixtures its type has.
                let unit_types: BTreeMap<String, BTreeSet<String>> = job_rooms(job)
                    .iter()
                    .enumerate()
                    .map(|(i, (name, _, _, number))| (stamped_room(name, number, i), type_words(name, None)))
                    .collect();
                let booked = book_into_units(&mut out, &footprints, &own, &fed, &unit_types, NEIGHBOUR_FIXTURE_FT * upf_dev);
                if booked > 0 {
                    progress_line(&format!("  devices booked to their unit by its plan's footprint (bath, entry): {booked}"));
                }
                connected += connect_to_equipment(&sp.mep.equipment, &mut out, reach);
                // A mark naming a unit a schedule row built (a roof heat pump's `HP` over `3`) is
                // its connection: at that unit, on its level, never in the room under it (Q6313).
                let followed = super::schedequip::follow_units(&sp.mep.equipment, &mut out);
                if followed > 0 {
                    progress_line(&format!("  equipment connections moved to the scheduled unit their mark names: {followed}"));
                }
                // One connection per piece of equipment: the electrical plan's and the mechanical
                // plan's tags of one fan, both put at it, are one.
                let doubled = one_connection_each(&mut stamped, &mut out, upf_dev);
                if doubled > 0 {
                    progress_line(&format!("  equipment connections two plans tag, one kept: {doubled}"));
                }
                // One mark two sheets tag at one place (an architectural food-service plan's and
                // the electrical plan's) is one connection, the electrical plan's (Q6880).
                let electrical_sheet = |sheet: &str| {
                    let number = sheet.split('/').next().unwrap_or(sheet);
                    job.sheet_regions
                        .iter()
                        .find(|r| r.number.eq_ignore_ascii_case(number))
                        .map_or_else(|| number.trim().to_ascii_uppercase().starts_with('E'), |r| r.discipline.eq_ignore_ascii_case("E"))
                };
                let across = one_connection_across_sheets(&mut out, SAME_CONNECTION_ACROSS_SHEETS_FT * upf_dev, &electrical_sheet);
                if !across.is_empty() {
                    progress_line(&format!("  equipment connections two sheets tag at one place, one kept: {}", across.len()));
                    for (gone, kept, sheet) in &across {
                        let why = format!("one equipment connection tagged on two sheets: {sheet}'s copy kept");
                        fate(job, gone, MarkFate::duplicate("equipment connection", kept, &why));
                    }
                }
                // A fixture both an enlarged plumbing plan and the floor's plan tag is one fixture.
                let near = DUPLICATE_FIXTURE_FT * upf_dev;
                // (And one tag in one unit from two sheets, the enlarged plan's and the floor's,
                // is one fixture however far apart their registrations put it.)
                // Two plans' tags of one fixture (the sanitary plan's and the water plan's) on two
                // sheets register a little apart: within [`CROSS_SHEET_FIXTURE_FT`] they are one.
                // Of the two, the one in a unit that has no other of its tag stays (the neighbour's
                // water closet across the wall they share is not this unit's second).
                let across = CROSS_SHEET_FIXTURE_FT * upf_dev;
                let before_dupes = out.len();
                let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
                let mut kept: Vec<usize> = Vec::new();
                // Each fixture left out, by the one kept for it.
                let mut gone: BTreeMap<usize, usize> = BTreeMap::new();
                for i in 0..out.len() {
                    let Some(dv) = out.get(i) else { break };
                    if dv.kind != "plumbing fixture" && dv.kind != "plumbing stack" {
                        continue;
                    }
                    let same = |o: &super::readers::ReadDevice| {
                        let d = (o.at[0] - dv.at[0]).hypot(o.at[1] - dv.at[1]);
                        o.tag == dv.tag
                            && digits(&o.level) == digits(&dv.level)
                            && (d <= near
                                || (d <= across && o.sheet != dv.sheet)
                                || (!dv.room.is_empty() && o.room == dv.room && o.sheet != dv.sheet))
                    };
                    let Some(pos) = kept.iter().position(|&k| out.get(k).is_some_and(same)) else {
                        kept.push(i);
                        continue;
                    };
                    let k = kept.get(pos).copied().unwrap_or(i);
                    let others = |room: &str, but: usize| {
                        kept.iter().filter(|&&j| j != but && out.get(j).is_some_and(|o| o.room == room && o.tag == dv.tag)).count()
                    };
                    let theirs = out.get(k).map_or_else(String::new, |o| o.room.clone());
                    if !dv.room.is_empty() && dv.room != theirs && others(&theirs, k) >= 1 && others(&dv.room, k) == 0 {
                        gone.insert(k, i);
                        if let Some(slot) = kept.get_mut(pos) {
                            *slot = i;
                        }
                    } else {
                        gone.insert(i, k);
                    }
                }
                let mut twice: Vec<(String, MarkFate)> = Vec::new();
                for (g, k) in &gone {
                    if let (Some(dv), Some(o)) = (out.get(*g), out.get(*k)) {
                        let why = format!("one fixture with the {} tag on {}: tagged on two plans", o.tag, o.sheet);
                        twice.push((dv.handle.clone(), MarkFate::duplicate(device_kind_of(dv), &o.handle, &why)));
                    }
                }
                let mut i = 0usize;
                out.retain(|_| {
                    let keep = !gone.contains_key(&i);
                    i += 1;
                    keep
                });
                for (h, f) in twice {
                    fate(job, &h, f);
                }
                if out.len() < before_dupes {
                    progress_line(&format!("  plumbing fixtures tagged on two plans, one kept: {}", before_dupes - out.len()));
                }
                // The guest rooms the plumbing plans don't show take the fixture set of a room of
                // their type that the plans do.
                let fixture_kinds: BTreeMap<String, String> =
                    schedule.as_ref().map(|sch| sch.rows.iter().map(|r| (r.tag.trim().to_string(), r.fixture.clone())).collect()).unwrap_or_default();
                let (fixture_copies, fixture_report) = copy_room_fixtures(s.doc()?, job, &out, &stamped, &fixture_kinds);
                if !fixture_copies.is_empty() {
                    progress_line(&format!("  plumbing fixtures laid into the rooms of their type: {} ({fixture_report:?})", fixture_copies.len()));
                    stamped.extend(fixture_copies);
                }
                if connected > 0 {
                    progress_line(&format!("  equipment connections (EF, PTAC tags) put at their equipment: {connected}"));
                }
                let mut shown: Vec<(String, MarkFate)> = Vec::new();
                // (Counted here: the steps above leave devices out of their own.)
                let before = out.len();
                out.retain(|dv| {
                    let Some((level, outline, _)) = room_plan_over(&authority, dv) else {
                        return true;
                    };
                    // The room plan's own copy: the stamped device of its mark nearest it in the room.
                    let gap = |o: &super::readers::ReadDevice| (o.at[0] - dv.at[0]).hypot(o.at[1] - dv.at[1]);
                    let kept = stamped
                        .iter()
                        .filter(|o| {
                            o.level == *level && o.tag == dv.tag && cadaddy_geom::point_in_polygon(outline, cadaddy_geom::Vec2::new(o.at[0], o.at[1]))
                        })
                        .min_by(|a, b| gap(a).total_cmp(&gap(b)));
                    let f = match kept {
                        Some(k) => MarkFate::duplicate(
                            device_kind_of(dv),
                            &k.handle,
                            "an enlarged plan of its room shows it: the overall plan's copy is left out",
                        ),
                        None => MarkFate::left_out(
                            device_kind_of(dv),
                            super::inventory::NOT_BUILT,
                            &format!(
                                "an enlarged plan of its room is the authority there but shows no {} in it: the overall plan's is left out",
                                dv.tag
                            ),
                        ),
                    };
                    shown.push((dv.handle.clone(), f));
                    false
                });
                for (h, f) in shown {
                    fate(job, &h, f);
                }
                if out.len() < before {
                    progress_line(&format!("  rooms an enlarged plan shows: {} of the overall plans' devices in them left out", before - out.len()));
                }
                if !report.is_empty() {
                    progress_line(&format!("  typical-room devices stamped into rooms of their type: {} ({report:?})", stamped.len()));
                }
                let not_placed = all_devices.len() - out.len();
                if not_placed > 0 {
                    job.add_finding(
                        StageName::BimBuild,
                        "Devices not placed",
                        &format!("{not_placed} devices are on sheets or views that don't line up with an architectural plan (and no typical-room plan); they are not drawn"),
                        2,
                        vec!["Register those sheets onto their level's plan".into()],
                        None,
                        false,
                    );
                }
                counts = (not_placed, stamped.len());
                out.extend(stamped);
                // A plumbing plan's tag is set beside its fixture, clear of it: each fixture goes
                // onto the fixture the architectural plan draws (Q6240), not its tag balloon.
                if let Some(sch) = &schedule {
                    let names: BTreeMap<String, String> = sch.rows.iter().map(|r| (r.tag.trim().to_string(), r.fixture.clone())).collect();
                    let rules = super::fixturefit::rules();
                    let rep = super::fixturefit::fit_fixtures(s.doc()?, &arch_plan_spans(job), &names, &mut out, upf_dev, rules);
                    if !rep.fits.is_empty() {
                        progress_line(&format!(
                            "  plumbing fixtures onto the fixtures the architectural plans draw: {} moved {:?} (middle move {:.1} ft, largest {:.1} ft); at their tags, none drawn within {} ft: {} {:?}",
                            rep.moved.values().sum::<usize>(),
                            rep.moved,
                            rep.median_move_ft,
                            rep.largest_move_ft,
                            rules.reach_ft,
                            rep.at_tag.values().sum::<usize>(),
                            rep.at_tag
                        ));
                    }
                    fixture_fits = rep.fits;
                    // A bare number with no fixture drawn beside it, where its level's plans draw
                    // them, is a note's number (Q6705): unless it is drawn in the fixture tag the
                    // legend shows, which says it is a fixture's whether or not the architectural
                    // plan draws one there (Q6893: a sink the architect left off is still tagged).
                    let notes = if fixture_tag.is_some() { Vec::new() } else { numbered_marks_off_fixtures(&out, &fixture_fits, rules.reach_ft) };
                    if !notes.is_empty() {
                        let gone: BTreeSet<usize> = notes.iter().map(|(i, _)| *i).collect();
                        for (i, why) in &notes {
                            if let Some(dv) = out.get(*i) {
                                let handle = dv.handle.clone();
                                fate(job, &handle, MarkFate::not_object(why));
                            }
                        }
                        progress_line(&format!(
                            "  bare numbers with no fixture drawn beside them (notes' numbers, not fixture tags): {} left out",
                            gone.len()
                        ));
                        let gone_at: Vec<(String, [f64; 2])> =
                            gone.iter().filter_map(|i| out.get(*i)).map(|dv| (dv.handle.to_ascii_uppercase(), dv.at)).collect();
                        fixture_fits.retain(|f| !gone_at.iter().any(|(h, at)| f.handle.eq_ignore_ascii_case(h) && f.at == *at));
                        let mut k = 0usize;
                        out.retain(|_| {
                            let keep = !gone.contains(&k);
                            k += 1;
                            keep
                        });
                    }
                    // A receptacle read inside a drawn tub or shower is one of the fixture's own
                    // marks (its drain) that a circuit label printed over the fixture named: no
                    // receptacle symbol is drawn inside a tub (NEC 406.9(C)).
                    let inside = super::fixturefit::receptacles_inside(&fixture_fits, &out, upf_dev, rules);
                    if !inside.is_empty() {
                        let gone: BTreeSet<usize> = inside.iter().map(|i| i.index).collect();
                        // A symbol copied into several rooms stays an object while one copy stays.
                        let kept: BTreeSet<String> =
                            out.iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|(_, dv)| dv.handle.to_ascii_uppercase()).collect();
                        for i in &inside {
                            if let Some(dv) = out.get(i.index).filter(|dv| !kept.contains(&dv.handle.to_ascii_uppercase())) {
                                let handle = dv.handle.clone();
                                fate(job, &handle, MarkFate::not_object(&i.reason));
                            }
                        }
                        progress_line(&format!(
                            "  receptacles read inside a drawn tub or shower (its own marks a circuit label named, no receptacle symbol): {} left out",
                            gone.len()
                        ));
                        let mut k = 0usize;
                        out.retain(|_| {
                            let keep = !gone.contains(&k);
                            k += 1;
                            keep
                        });
                    }
                }
                out
            }
            _ => all_devices.clone(),
        };
        // Per mark: the tags the plumbing plans print, and the fixtures that came of them (Q6893).
        if !tags_by_mark.is_empty() {
            let mut placed: BTreeMap<String, usize> = BTreeMap::new();
            for dv in devices.iter().filter(|dv| dv.kind == "plumbing fixture") {
                *placed.entry(dv.tag.clone()).or_default() += 1;
            }
            let mut marks: Vec<&String> = tags_by_mark.keys().chain(placed.keys()).collect();
            marks.sort_by(|a, b| (a.len(), a.as_str()).cmp(&(b.len(), b.as_str())));
            marks.dedup();
            let per: Vec<String> = marks
                .iter()
                .map(|m| format!("{m}: {} -> {}", tags_by_mark.get(*m).copied().unwrap_or(0), placed.get(*m).copied().unwrap_or(0)))
                .collect();
            progress_line(&format!("  plumbing fixtures by mark (tags read -> placed): {}", per.join(", ")));
        }
        // A stamped room's circuits are its own (a guest room's own panel, in the room's wall):
        // their routes in the room, where the sheet's reading can't put them.
        if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
            let (mut gear, room_panels) = super::printcond::room_panel_equipment(&room_panels, &panel_rooms, sp.units_per_foot);
            mark_derived_panels(&mut gear, &derived_panels);
            if !derived_panels.is_empty() {
                progress_line(&format!(
                    "  guest rooms of a type no typical plan is drawn for: {} took the unit panel of the type they vary",
                    derived_panels.len()
                ));
            }
            *unit_panels = unit_panel_check(job, &gear, &panel_rooms);
            // Each copy of a typical panel takes the breaker label lettered in its room (Q6436).
            if !feeder_marks.is_empty() {
                let rep = super::gearbuild::label_typical_copies(&mut gear, &feeder_marks, &panel_rooms, &unit_footprints, sp.units_per_foot);
                progress_line(&format!(
                    "  typical panels' feeder labels: {} copies took the label lettered by them; {} labels no copy took {:?}",
                    rep.labelled, rep.unmatched, rep.misses
                ));
            }
            let (runs, circuits) = super::printcond::room_circuits(&devices, &room_panels, sp.units_per_foot);
            if !gear.is_empty() || !circuits.is_empty() {
                progress_line(&format!(
                    "  stamped rooms' panels: {}; circuits: {} ({} runs) at {:.1} s",
                    gear.len(),
                    circuits.len(),
                    runs.len(),
                    devices_clock.elapsed().as_secs_f64()
                ));
                super::printcond::store_room_panels(&mut sp, gear);
                super::printcond::store_room_circuits(&mut sp, runs, &circuits);
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
        }
        // A "receptacle" that is only a circuit-like name (a panel's feeder, DP2-11) by a keynote's
        // box (its number drawn in it) is no device: every receptacle symbol is round.
        let mut devices = devices;
        let before_boxes = devices.len();
        {
            let d = s.doc()?;
            let mut shapes: BTreeMap<String, bool> = BTreeMap::new();
            let mut boxed: Vec<String> = Vec::new();
            devices.retain(|dv| {
                let keynote = keynote_receptacle(d, dv, &mut shapes);
                if keynote {
                    boxed.push(dv.handle.clone());
                }
                !keynote
            });
            for h in boxed {
                fate(job, &h, MarkFate::not_object("a circuit or panel name in a keynote's box (its number drawn in it): not a receptacle"));
            }
        }
        if devices.len() < before_boxes {
            progress_line(&format!(
                "  circuit names by a keynote's box (its number in it), not receptacles: {} left out",
                before_boxes - devices.len()
            ));
        }
        // What each device is, by the legend row its symbol is.
        let legend = legend_symbols_on(&legend_pages);
        if !legend.is_empty() {
            let n = kinds_from_legend(s.doc()?, &legend, &mut devices);
            let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
            for dv in &devices {
                *kinds.entry(if dv.kind.is_empty() { super::readers::device_kind(&dv.tag).to_string() } else { dv.kind.clone() }).or_default() += 1;
            }
            progress_line(&format!(
                "  device kinds from the legends: {} symbols in {} rows; {n} devices took theirs; by kind {kinds:?}",
                legend.len(),
                legend.values().collect::<BTreeSet<_>>().len()
            ));
            // The ones still of no kind: their marks, each a question for the legend.
            let mut unknown: BTreeMap<&str, usize> = BTreeMap::new();
            for dv in devices.iter().filter(|dv| dv.kind.is_empty() && super::readers::device_kind(&dv.tag) == "device") {
                *unknown.entry(dv.tag.as_str()).or_default() += 1;
            }
            if !unknown.is_empty() {
                progress_line(&format!("  devices of no kind (their mark is in no legend row or known list): {unknown:?}"));
            }
        }
        // A fire alarm plan's symbols with no mark (strobes, horn/strobes): loose strokes, each
        // its legend row's by its drawn sample's shape (Q6167).
        if !legend.is_empty() {
            let (pages, notes) = fa_pages_as_drawn(job);
            // Placed as the devices read were (their sheet's registration onto its level's plan
            // when the set has one); none more than its storey's margin outside its walls.
            let place = |at: [f64; 2], level: &str| match placer.as_deref() {
                Some(sim) => sim(at, level).map(|m| m.apply(at)),
                None => Some(at),
            };
            let (mut loose, mut st) = fa_loose_devices(s.doc()?, job, &legend, &devices, &pages, &place);
            st.unplaced.extend(notes);
            if let Some(sh) = shells.as_deref()
                && let Ok((sp, _)) = super::bspec::current(s, "bim_build")
            {
                let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
                let n = loose.len();
                loose.retain(|dv| !outside_shell(sh, &dv.level, dv.at, upf));
                st.unplaceable += n - loose.len();
            }
            if !st.sheets.is_empty() {
                let mut by: BTreeMap<&str, usize> = BTreeMap::new();
                for dv in &loose {
                    *by.entry(dv.tag.as_str()).or_default() += 1;
                }
                progress_line(&format!(
                    "  fire alarm symbols with no mark, by their legend rows' shapes: {} {by:?} (plans {:?}, read as drawn {:?}, not {:?}, fire alarm legend rows {}, copies found {}, off every level {}, not placeable {}, a device read there {})",
                    loose.len(),
                    st.sheets,
                    st.as_drawn,
                    st.unplaced,
                    st.rows,
                    st.found,
                    st.off_level,
                    st.unplaceable,
                    st.read_already
                ));
                devices.extend(loose);
            }
        }
        // Still of no kind: the electrical and mechanical sheets that aren't plans (the legend
        // sheet, the fixture and equipment schedules, the panel schedules' load names).
        if devices.iter().any(unresolved_mark) {
            let n = kinds_from_pages(job, &mut devices);
            progress_line(&format!("  device marks resolved off the legend, schedule and panel schedule pages: {n}"));
        }
        // The approved fire alarm shop drawings among the submittals supersede the design
        // plans' notification appliances on the levels they lay onto (Q6495).
        if !job.submittals.is_empty() {
            *fa_shop_inputs = fa_shop_step(s, job, &mut devices);
        }
        let report = designation_report(&devices);
        if !report.is_empty() {
            progress_line(&format!("  device designations (mark: kind from source, count): {}", report.join("; ")));
        }
        // The stacks are pipes through the storey, not devices.
        let (stacks, mut devices): (Vec<super::readers::ReadDevice>, Vec<super::readers::ReadDevice>) =
            devices.into_iter().partition(|dv| dv.kind == "plumbing stack");
        if !stacks.is_empty()
            && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
        {
            let n = stacks_as_risers(&mut sp, &stacks);
            if n > 0 {
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
            let mut by: BTreeMap<(String, String), usize> = BTreeMap::new();
            for st in &stacks {
                *by.entry((st.level.clone(), st.leg.clone())).or_default() += 1;
            }
            progress_line(&format!("  waste and vent stacks as risers: {n} ({by:?})"));
        }
        // Each fitted fixture's drain connection (Q6757): a tub's at its drain end, never its
        // middle; one with nothing drawn in it to say which end, the end nearer its floor's
        // drainage. The fill-in joins waste, vent (and a tub's water) there.
        if fixture_fits.iter().any(|f| f.drain.is_some() || f.drain_ends.is_some())
            && let Ok((sp, true)) = super::bspec::current(s, "bim_build")
        {
            let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
            let drains = super::plumbing::drainage_systems();
            let fit_rules = super::fixturefit::rules();
            let settled = super::fixturefit::settle_drain_ends(
                &mut fixture_fits,
                &sp.mep.runs,
                &drains,
                &|a, b| storey_key(a) == storey_key(b),
                upf,
                fit_rules,
            );
            let mut by: BTreeMap<(String, &str), usize> = BTreeMap::new();
            for f in &fixture_fits {
                if let Some(d) = &f.drain {
                    *by.entry((f.family.clone(), d.provenance)).or_default() += 1;
                }
            }
            let unsettled = fixture_fits.iter().filter(|f| f.drain.is_none() && f.drain_ends.is_some()).count();
            progress_line(&format!(
                "  fixture drain connections (family, drawn/derived/inferred): {by:?}; drain ends set by the floor's drainage {settled}, none to settle by {unsettled}"
            ));
        }
        // A floor with no water plan: the water its derived mains don't reach, inferred from its
        // fixtures and its rooms' branches.
        // Where the building stands: no pipe is inferred to a fixture read outside it (Q6883).
        // (The shells the build traced: the spec holds them only once `model.build` has run.)
        let footprint = match super::bspec::current(s, "bim_build") {
            Ok((sp, true)) => {
                let (shell, found) = match &shells {
                    Some(sh) => (sh.clone(), circulation.clone()),
                    None => {
                        let (sh, found, _) = building_shells(s, &sp, job);
                        (sh, found)
                    }
                };
                match s.doc() {
                    Ok(d) => BuildingFootprint::of_shells(d, &sp, &shell, &found),
                    Err(_) => BuildingFootprint::none(),
                }
            }
            _ => BuildingFootprint::none(),
        };
        if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
            let inferred =
                infer_missing_water(job, &mut sp, &footprint, &no_water_levels, &fed_water, &devices, &fixture_fits, schedule.as_ref(), &rough_in);
            if inferred.as_object().is_some_and(|o| !o.is_empty()) {
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
        }
        // The rest of the fill-in pass (Q6216): each fixture's waste and vent no drain or vent
        // line of its floor reaches, each air terminal no duct of its system reaches.
        if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
            let filled = fill_in_rest(job, &mut sp, &footprint, &devices, &fixture_fits, schedule.as_ref(), &rough_in);
            let cut = filled.pointer("/inferred_duct_on_drawn/runs_cut").and_then(Value::as_u64).unwrap_or(0);
            if filled.get("runs").and_then(Value::as_u64).unwrap_or(0) > 0 || cut > 0 {
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
            progress_line(&format!("  filled in where no plan connects it: {filled}"));
        }
        // The falls the documents ask of the gravity pipes (their slope notes), over the code's.
        let slopes = drain_slope_notes(s.doc()?, job);
        if !slopes.notes.is_empty() {
            let said: Vec<String> =
                slopes.notes.iter().take(12).map(|n| format!("{} {} in/ft for {}", n.sheet, n.in_per_ft, n.services.join("/"))).collect();
            progress_line(&format!("  slope notes: {} ({})", slopes.notes.len(), said.join("; ")));
        }
        // The drainage as it is installed: falling at its documents' or code's slope, the lowest
        // floor's under its slab; each stack one riser through the floors it serves.
        if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
            let drains = super::plumbing::drainage(&mut sp, &slopes);
            let stacks = super::plumbing::continuous_risers(&mut sp);
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            progress_line(&format!("  drainage: {drains}; stacks through the floors: {stacks}"));
        }
        // The stacks the storeys' drains no stack serves go down by, then each fixture
        // connection's vertical leg to the run that serves it (after the stacks are joined: a
        // fixture's leg is not a stack, though the fixtures stack).
        if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
            let carried = super::plumbing::drain_stacks(&mut sp, &same_storey, &slopes);
            let n = |k: &str| carried.get(k).and_then(Value::as_u64).unwrap_or(0);
            if n("stacks") + n("joined_by_arm") + n("offsets") > 0 {
                job.add_finding(
                    StageName::BimBuild,
                    &format!(
                        "Stacks inferred: {} storeys' drains no stack serves carried down to the building drain ({} ft), {} joined to the stack beside them, {} offset in a floor space to the stack the floor below draws ({} ft)",
                        n("stacks"),
                        carried.get("stacks_ft").and_then(Value::as_f64).unwrap_or(0.0).round(),
                        n("joined_by_arm"),
                        n("offsets"),
                        carried.get("offsets_ft").and_then(Value::as_f64).unwrap_or(0.0).round()
                    ),
                    &format!(
                        "Each is marked inferred, never reported as drawn; by storey: {}; stacks still passing a floor whose plan draws their line elsewhere only: {}. Basis: {}. Offsets: {}.",
                        carried.get("by_storey").map(Value::to_string).unwrap_or_default(),
                        n("through_undrawn"),
                        carried.get("basis").and_then(Value::as_str).unwrap_or(""),
                        carried.get("offset_basis").and_then(Value::as_str).unwrap_or("")
                    ),
                    1,
                    vec!["Check each inferred stack against the plumbing riser diagram and the wet walls of the floors below".into()],
                    None,
                    false,
                );
            }
            progress_line(&format!("  stacks for the storeys' drains no stack serves: {carried}"));
            // Every gravity drain falling toward its outlet, before the vent stacks find the
            // drains at their feet and the fixtures' arms are laid to the heights it ends at (Q6760).
            let falls = super::plumbing::fall_to_outlets(&mut sp, &same_storey, &slopes);
            progress_line(&format!("  gravity drains falling to their outlets: {falls}"));
            // The vent stacks down through the storeys whose drainage they vent, from their
            // connection, and up through the roof, before the fixtures' vents look for them.
            let vents = super::plumbing::vent_stacks(&mut sp, &same_storey);
            progress_line(&format!("  vent stacks: {vents}"));
            let legs = fixture_legs_step(job, s.doc().ok(), &mut sp, &footprint, &devices, &fixture_fits, schedule.as_ref(), &rough_in, &slopes);
            let bases = super::plumbing::vent_stack_bases(&mut sp, &same_storey);
            progress_line(&format!("  vent stack branches and bases: {bases}"));
            vent_stack_finding(job, &vents, &bases);
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            progress_line(&format!("  fixture legs (vertical pipe from each fixture's rough-in to its runs): {legs}"));
            // What of the plumbing was inferred, and why (Q6883).
            let inferred = inferred_pipe_report(&sp);
            progress_line(&format!("  inferred plumbing pipe (ft): {inferred}"));
            if inferred["vertical_ft"].as_f64().unwrap_or(0.0) + inferred["horizontal_ft"].as_f64().unwrap_or(0.0) > 0.0 {
                job.add_finding(
                    StageName::BimBuild,
                    &format!(
                        "Plumbing pipe inferred: {:.0} ft vertical, {:.0} ft horizontal",
                        inferred["vertical_ft"].as_f64().unwrap_or(0.0),
                        inferred["horizontal_ft"].as_f64().unwrap_or(0.0)
                    ),
                    &format!(
                        "Marked inferred, never reported as drawn. Vertical by system {} and by reason {}; horizontal by system {} and by reason {}",
                        inferred["vertical_by_system"], inferred["vertical_by_reason"], inferred["horizontal_by_system"], inferred["horizontal_by_reason"]
                    ),
                    1,
                    vec!["Check the inferred horizontal pipe against the plumbing plans: a line they draw is inferred only as the fixtures' legs and arms".into()],
                    None,
                    false,
                );
            }
            let check = super::plumbing::slope_check(&sp, &slopes);
            progress_line(&format!("  gravity pipe falls checked: {check}"));
            slope_findings(job, &falls, &check);
        }
        // Each unit type: what its views show by kind against what each of its rooms holds.
        let unit_table = unit_type_table(job, &typical, &devices, &merged);
        if !unit_table.is_empty() {
            progress_line(&format!("  unit types' devices counted at {:.1} s", devices_clock.elapsed().as_secs_f64()));
        }
        for line in &unit_table {
            let short: Vec<String> = line
                .kinds
                .iter()
                .filter(|(_, k)| k.rooms_short > 0 || k.most > k.sheets)
                .map(|(kind, k)| format!("{kind} {}/{}..{} ({} short)", k.sheets, k.fewest, k.most, k.rooms_short))
                .collect();
            let shown: usize = line.kinds.values().map(|k| k.sheets).sum();
            progress_line(&format!(
                "  unit type {}: {} rooms, its views show {shown} devices; kinds off (views/fewest..most): {}",
                line.unit_type,
                line.rooms,
                if short.is_empty() { "none".to_string() } else { short.join(", ") }
            ));
        }
        // Each unit type's plumbing set, and every room that holds another (Q6317): a finding
        // naming the rooms, never only a count in the log.
        let fixture_names: BTreeMap<String, String> =
            schedule.as_ref().map(|sch| sch.rows.iter().map(|r| (r.tag.trim().to_string(), r.fixture.clone())).collect()).unwrap_or_default();
        let (plumbing_sets, plumbing_off) = unit_plumbing_check(job, &devices, &fixture_names);
        for set in &plumbing_sets {
            let off: Vec<String> = plumbing_off.iter().filter(|o| o.unit_type == set.unit_type).map(|o| format!("{} {}", o.level, o.room)).collect();
            progress_line(&format!(
                "  unit plumbing {}: {} rooms, set {:?} in {}; rooms off it: {}",
                set.unit_type,
                set.rooms,
                set.set,
                set.holding,
                if off.is_empty() { "none".to_string() } else { format!("{} {off:?}", off.len()) }
            ));
        }
        if !plumbing_off.is_empty() {
            let mut listed: Vec<String> = plumbing_off.iter().take(MAX_PLUMBING_OFF_LISTED).map(UnitPlumbingOff::line).collect();
            if plumbing_off.len() > MAX_PLUMBING_OFF_LISTED {
                listed.push(format!("and {} more (job.report unit_plumbing lists them all)", plumbing_off.len() - MAX_PLUMBING_OFF_LISTED));
            }
            job.add_finding(
                StageName::BimBuild,
                "Units whose plumbing differs from their type's",
                &format!(
                    "{} rooms hold other bath fixtures than the rooms of their type (units of one type carry one plumbing set, their enlarged plan's; a mirrored unit the same): {}",
                    plumbing_off.len(),
                    listed.join("; ")
                ),
                2,
                vec![
                    "Check each room's plumbing plan and its type's enlarged plan: a fixture lost or read twice is a reading fault; a unit built otherwise is an override of its type".into(),
                ],
                None,
                false,
            );
        }
        // The objects the architect draws (Q6612): built like every drawn object and completed by
        // the electrical sheets; what none completes (type, circuit, control) is the finding, its
        // objects built inferred and unsure, completed by proposal.
        let t_arch = web_time::Instant::now();
        *architect_report = match architect_objects_step(
            s,
            job,
            &mut devices,
            shells.as_deref().unwrap_or(&[]),
            reference.as_deref().unwrap_or("A"),
            &typical.views,
            &sheet_views,
        ) {
            Ok(v) => {
                progress_line(&format!(
                    "  the architect's objects completed by the electrical sheets: {}; open groups {}, built {} in {:.1} s",
                    v["requirements"],
                    v["open_groups"],
                    v["built"],
                    t_arch.elapsed().as_secs_f64()
                ));
                v
            }
            Err(e) => json!({"error": e.to_string()}),
        };
        // A keynote that forbids a kind of device in its area (`… OCCUPANCY SENSORS ONLY, NO
        // MANUAL CONTROL`): no device of that kind is built there, whatever proposed it (Q6720).
        {
            let e_pages = discipline_pages_upto(s.doc()?, job, "E", MAX_EXCLUSION_PAGES);
            let rooms = job_rooms(job);
            let place = |at: [f64; 2], level: &str| placer.as_deref().and_then(|sim| sim(at, level)).map(|m| m.apply(at));
            let ex = keynote_exclusions(&e_pages, job, &rooms, &place, &mut devices);
            *exclusions_report = exclusions_record(job, &ex);
        }
        let placed_now = super::readers::place_devices(s, &devices, "guided job");
        // A unit whose receptacle its keynote puts in its sub-base sits on that sub-base.
        if placed_now.is_ok()
            && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
        {
            let seated = seat_on_sub_bases(&mut sp.mep.equipment, devices.iter());
            if seated > 0 {
                progress_line(&format!("  units set on the sub-base their receptacle's keynote puts under them: {seated}"));
                s.doc_mut()?.building_spec = Some(sp.to_json()).into();
            }
        }
        // The fittings a plumbing note asks for at every stack, one a stack (Q6919): after the
        // stacks and the devices are in the model.
        let stack_fittings = if placed_now.is_ok() {
            stack_fittings_step(s, job, schedule.as_ref()).unwrap_or_else(|e| json!({"error": e.to_string()}))
        } else {
            Value::Null
        };
        if !stack_fittings.is_null() {
            progress_line(&format!("  fittings at the stack bases a plumbing note asks for: {stack_fittings}"));
        }
        match placed_now {
            Ok(mut v) => {
                v["stack_fittings"] = stack_fittings;
                // What the devices stage read and the model doesn't hold, and what typical-room
                // plans added: read = inserted + not placed - stamped.
                v["not_placed"] = json!(counts.0);
                v["stamped"] = json!(counts.1);
                // The typical rooms' plans: the marks read now and the per-type table (Q6159).
                v["typical_marks_read"] = json!(typical.added.len());
                v["unit_devices"] = json!(unit_table);
                v["unit_plumbing"] = json!({"types": plumbing_sets, "rooms_off": plumbing_off});
                *placed = Some(v);
                // What the legend says each switch and sensor is (its designations).
                let mut designations = legend_designations(s.doc()?, job);
                for (k, v) in unimported_designations(job) {
                    designations.entry(k).or_insert(v);
                }
                if !designations.is_empty() {
                    let keys: Vec<&str> = designations.keys().map(String::as_str).collect();
                    progress_line(&format!("  the legends' designations: {}", keys.join(" ")));
                }
                if !designations.is_empty()
                    && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
                {
                    let n = super::readers::legend_onto_devices(&mut sp, &designations);
                    if n > 0 {
                        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                        progress_line(&format!("  switches and sensors named by the legend's designations: {n}"));
                    }
                }
                // The set's typical mounting heights (a general note: "DEVICE MOUNTED HEIGHTS (UNO):
                // TOGGLE SWITCH 4'-0\" AFF TO TOP…") onto each device of those kinds with none of its own.
                let pages = electrical_pages(s.doc()?, job);
                // The fire alarm symbol list (SYMBOL, DESCRIPTION, MOUNTING) onto the fire alarm
                // devices: what each mark is, and its ceiling or its height.
                let rows = symbol_list_rows(&pages);
                if !rows.is_empty()
                    && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
                {
                    let n = apply_symbol_list(&mut sp, &rows);
                    if n > 0 {
                        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                    }
                    progress_line(&format!(
                        "  fire alarm symbol list: {} marks ({}); {n} devices named",
                        rows.len(),
                        rows.iter().map(|r| r.mark.as_str()).collect::<Vec<_>>().join(", ")
                    ));
                }
                let typical = typical_mounting_heights(&pages);
                *panel_top = typical.iter().find(|t| t.kind == "panel" && t.to == "top").map(|t| (t.given_in, t.doc.clone()));
                if !typical.is_empty()
                    && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
                {
                    let n = apply_typical_heights(&mut sp, &typical);
                    if n > 0 {
                        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                    }
                    progress_line(&format!(
                        "  typical mounting heights (general note): {} kinds ({}); {n} devices took theirs",
                        typical.len(),
                        typical.iter().map(|t| format!("{} {:.1}\"", t.kind, t.inches)).collect::<Vec<_>>().join(", ")
                    ));
                }
                // The typical rooms as unit types: their views and each room's hand and fit, for the
                // packets and the unit takeoff (written unless the spec has its own).
                if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
                    let empty = |v: &Value| v.is_null() || v.as_array().is_some_and(Vec::is_empty);
                    if empty(&sp.unit_types) && empty(&sp.unit_instances) {
                        let (types, instances) = job_unit_types(s.doc()?, job);
                        if !types.is_empty() {
                            let mirrored = instances.iter().filter(|i| i["hand"] == "mirrored").count();
                            let fitted = instances.iter().filter(|i| i.get("fit").is_some()).count();
                            progress_line(&format!(
                                "  unit types: {} ({} views); {} rooms ({fitted} with their layout fit, {mirrored} mirrored)",
                                types.len(),
                                types.iter().map(|t| t["views"].as_array().map_or(0, Vec::len)).sum::<usize>(),
                                instances.len()
                            ));
                            // Each room's level as the spec names it (the job's rooms carry its codes).
                            let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
                            let mut instances = instances;
                            for inst in &mut instances {
                                let code = inst["level"].as_str().unwrap_or_default().to_string();
                                let name = sp
                                    .level(&code)
                                    .or_else(|| sp.levels.iter().find(|l| !digits(&code).is_empty() && digits(&l.name) == digits(&code)))
                                    .map(|l| l.name.clone());
                                if let Some(n) = name {
                                    inst["level"] = json!(n);
                                }
                            }
                            sp.unit_types = Value::Array(types);
                            sp.unit_instances = Value::Array(instances);
                            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                        }
                    }
                }
                // The plumbing fixtures named by their schedule.
                if let Some(sch) = &schedule
                    && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
                {
                    let n = super::readers::plumbing_onto_fixtures(&mut sp, &sch.rows, &prefix_rows.basis);
                    // One RFI for the tags no schedule row was read for (Q6878).
                    if n > 0
                        && let Some(id) = prefix_rows_rfi(&mut sp, &prefix_rows)
                    {
                        progress_line(&format!("  plumbing fixture tags with no schedule row asked by {id}: {}", prefix_rows.rows.len()));
                    }
                    if n > 0 {
                        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                        progress_line(&format!("  plumbing fixtures named by the schedule: {n}"));
                    }
                }
                // Where each fixture sits and why: on the drawn fixture, its tag kept beside it.
                if !fixture_fits.is_empty()
                    && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
                {
                    let n = super::fixturefit::record(&mut sp, &fixture_fits);
                    if n > 0 {
                        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                    }
                }
                // The code's devices the plans don't mark: a guest room's receptacles are
                // tamper-resistant.
                if !sleeping.is_empty()
                    && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
                {
                    let (n, rooms) = super::readers::tamper_resistant_in_rooms(&mut sp, &sleeping);
                    if n > 0 {
                        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                        progress_line(&format!("  tamper-resistant receptacles (NEC 406.12): {n} in {rooms} guest rooms"));
                        job.add_finding(
                            StageName::BimBuild,
                            "Tamper-resistant receptacles in the guest rooms",
                            &format!(
                                "{n} receptacles in {rooms} guest rooms are taken off as tamper-resistant: NEC 406.12 requires them in hotel guest rooms and dwelling units; the plans don't mark them TR"
                            ),
                            2,
                            vec!["Confirm the TR devices with the engineer (the wiring devices section lists them)".into()],
                            None,
                            false,
                        );
                    }
                }
                // A receptacle by a sink is a GFCI device (non-feed-through GFCIs).
                if schedule.is_some()
                    && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
                {
                    let (n, sinks) = super::readers::gfci_by_sinks(&mut sp);
                    if n > 0 {
                        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                        progress_line(&format!("  receptacles within 6' of a sink taken off as GFCI (NEC 210.8): {n} by {sinks} sinks"));
                        job.add_finding(
                            StageName::BimBuild,
                            "Receptacles by sinks taken off as GFCI",
                            &format!(
                                "{n} receptacles within 6' of {sinks} sinks and lavatories aren't marked GFCI on the plans: NEC 210.8 protects them, and GFCI receptacles that don't feed through make each one a GFCI device; measured from where the plumbing plans tag each sink"
                            ),
                            3,
                            vec!["Check them on the plans: a GFCI breaker on the circuit would protect them instead".into()],
                            None,
                            false,
                        );
                    }
                }
            }
            Err(e) => job.add_finding(
                StageName::BimBuild,
                &format!("The devices could not be put in the model: {e}"),
                "the devices stage found devices but the model has none",
                4,
                vec!["Run mep.read_devices {preview: false} once the model is built".into()],
                None,
                false,
            ),
        }
    }

    // Use model.build directly — it returns walls/doors/rooms/levels counts.
    // (bim.build wraps model.build but constructs its own result without those counts.)
    // Q6029 MUST 3: pass a configurable time budget (default 20 min).
    bim_step(s, job, "devices placed", t);
    Ok(legend_pages)
}

fn step_model_built(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    legend_pages: Kept<Vec<(String, cadaddy_doc::Drawing)>>,
) -> Result<crate::Result<bool>> {
    let BuildCtx { placer, shells, loop_corners, circulation, room_view_circuits, prev_trades, circuits, scope_docs, drain_slope, result, .. } = cx;
    // The legend sheets were read for the devices: no later step reads them.
    drop(legend_pages);
    let t = web_time::Instant::now();
    // The light fixture schedule into the spec before the model is built: the luminaires'
    // mounting heights can come from its rows.
    let schedule_no_subs = fixture_schedule_step(s, job);
    if let Some(place) = placer.as_deref() {
        let n = anchor_other_trade_rooms(s, job, place)?;
        if n > 0 {
            progress_line(&format!("  rooms traced from other trades' tags: {n}"));
        }
    }
    // The room finishes the set prints into the spec rooms (Q6773): the build gives each room its
    // floor finish and leaves a room open to the structure without a ceiling.
    if let Err(e) = finish_schedule_step(s, job) {
        progress_line(&format!("  room finishes not read: {e}"));
    }
    // The toilet accessories, partitions, countertops and casework the set's schedules list
    // (Q6798), kept as the trades' facts: the build lays them in the toilet rooms by their fixtures.
    let scheduled_specialties = accessory_schedule_step(s, job).unwrap_or_else(|e| {
        progress_line(&format!("  accessory and casework schedules not read: {e}"));
        json!({"error": e.to_string()})
    });
    // The finish and accessory codes the typical units' plans and elevations tag (Q6850): the
    // build lays each in every room of its type (a window sill at each window, a backsplash over
    // the counter).
    let unit_codes = unit_codes_step(s, job).unwrap_or_else(|e| {
        progress_line(&format!("  typical units' finish codes not read: {e}"));
        json!({"error": e.to_string()})
    });
    // The circulation goes in the spec before the rooms are traced: they are traced in what it
    // leaves.
    if !circulation.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        sp.circulation = std::mem::take(circulation);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // Each storey stacks by its shell's lower-left corner (the building's outline), not by the
    // lower-left of all its wall linework: a stray line or a site note there moved a storey
    // off the ones above and below it (B4-016). Q6735: the corner of its closed loop of exterior
    // walls, the wall pieces outside it or not joined to it left out (a canopy's or a symbol's
    // pieces a few feet out pulled the corner, and the storey, 4-7 ft). A level given a base
    // keeps it.
    if let Some(sh) = shells.as_ref() {
        stack_storeys(s, job, sh, &loop_corners)?;
    }
    // Each fuel-burning appliance's vent and combustion-air intake (Q6813): what the plans draw
    // joined to it and ended at its termination, what they don't built as the field runs it
    // (inferred, with its basis); an appliance left unvented is a finding. After the shells are
    // in the spec: a vent ends at the nearest outside face of its storey's shell.
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let vented = super::appvent::vent_appliances(&mut sp);
        let n = |k: &str| vented.get(k).and_then(Value::as_u64).unwrap_or(0);
        if n("appliances") > 0 || n("mechanical_plan_vents_at_no_appliance") > 0 {
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
        progress_line(&format!("  appliance vents and combustion air: {vented}"));
        if n("vents_inferred") + n("intakes_inferred") > 0 {
            job.add_finding(
                StageName::BimBuild,
                &format!(
                    "Appliance venting inferred: {} vent(s) and {} combustion-air intake(s) no plan draws ({} ft), {} termination(s)",
                    n("vents_inferred"),
                    n("intakes_inferred"),
                    vented.get("inferred_ft").and_then(Value::as_f64).unwrap_or(0.0).round(),
                    n("terminations")
                ),
                "Each fuel-burning appliance's flue and, for a direct-vent one, its intake are built from its connection to the nearest outside wall (a condensing appliance's, sloped back to it) or up through the roof (an atmospheric one's); each is marked inferred with its basis, never reported as drawn",
                1,
                vec!["Check each inferred vent, intake and termination against the mechanical plans, the appliance's installation instructions and the clearances to openings".into()],
                None,
                false,
            );
        }
        let unvented: Vec<String> = vented
            .get("unvented")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        if !unvented.is_empty() {
            job.add_finding(
                StageName::BimBuild,
                &format!("{} fuel-burning appliance(s) left unvented", unvented.len()),
                &unvented.join("; "),
                2,
                vec!["Route each one's vent on the mechanical plans, or confirm it is a vent-free appliance".into()],
                None,
                false,
            );
        }
    }
    // Each duct that ends at an outside wall ends in its termination (Q6918): a wall cap, dryer
    // vent hood or intake hood on the outside face, centred on the duct, its product as the note
    // at its end or its fan's schedule row names it, else the usual one for what it carries
    // (inferred, with its basis). After the shells are in the spec: the faces are theirs.
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let capped = super::ductcaps::cap_ends(&mut sp);
        let n = |k: &str| capped.get(k).and_then(Value::as_u64).unwrap_or(0);
        let listed = |k: &str| capped.get(k).and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        if n("ends_at_outside") > 0 || n("typical_copies_dropped") > 0 || listed("notes_at_no_wall") {
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
        progress_line(&format!("  duct terminations at outside walls: {capped}"));
        if n("inferred") > 0 {
            job.add_finding(
                StageName::BimBuild,
                &format!("Duct terminations inferred: {} of {} duct end(s) at outside walls", n("inferred"), n("ends_at_outside")),
                "Each exhaust, dryer or outside-air duct ending at an outside wall gets its termination on the outside face (a wall cap with backdraft damper, a dryer vent hood, an intake hood); where no note at its end and no schedule row names the product, the usual one for what the duct carries is built, marked inferred with its basis",
                1,
                vec!["Check each inferred termination's product against the mechanical keynotes, the fan schedule and the specifications".into()],
                None,
                false,
            );
        }
        let unseated: Vec<String> = capped
            .get("notes_at_no_wall")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        if !unseated.is_empty() {
            job.add_finding(
                StageName::BimBuild,
                &format!("{} keynoted duct termination(s) at no outside wall", unseated.len()),
                &unseated.iter().take(20).cloned().collect::<Vec<_>>().join("; "),
                2,
                vec!["Check which duct each note's marker points at and that the duct reaches the outside wall on the mechanical plan".into()],
                None,
                false,
            );
        }
        let open: Vec<String> = capped
            .get("open")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        if !open.is_empty() {
            job.add_finding(
                StageName::BimBuild,
                &format!("{} duct end(s) at outside walls with no termination", open.len()),
                &open.iter().take(20).cloned().collect::<Vec<_>>().join("; "),
                2,
                vec!["Say what each duct carries (its system on the mechanical plans) or key its termination".into()],
                None,
                false,
            );
        }
    }
    // How every wall is built: the partition legend's types, the walls the plans' tags type.
    if job.sheet_regions.iter().any(|r| r.kind == "legend")
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        for line in apply_wall_legend(s, &mut sp, job, placer.as_deref())? {
            progress_line(&format!("  wall types {line}"));
        }
        // The floor/ceiling and roof/ceiling assemblies the legends list (Q6779).
        let legends: Vec<([f64; 4], String)> = job.sheet_regions.iter().filter(|r| r.kind == "legend").map(|r| (r.rect, r.number.clone())).collect();
        for line in super::floortypes::apply(s.doc()?, &mut sp, &legends) {
            progress_line(&format!("  floor/roof types {line}"));
        }
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // The wall types no legend lists (Q6712): block where the documents name block walls of
    // their width, the scheduled finishes' substrate where they name one and no board.
    for line in wall_buildup_step(s, job)? {
        progress_line(&format!("  wall build-ups {line}"));
    }
    // The stairs in the circulation's stair spaces, found from their treads on any layer: the
    // build makes their steps, landings and rails. Confirmed stairs stay.
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
        && !sp.circulation.is_empty()
    {
        let found = super::stairs::detect_in_circulation(s, &sp).unwrap_or_default();
        if !found.is_empty() {
            let names: Vec<String> = found.iter().map(|st| format!("{} ({} flights)", st.name, st.runs.len())).collect();
            progress_line(&format!("  stairs found in their stair spaces: {}", names.join(", ")));
            sp.stairs.retain(|x| x.confirmed);
            // A stair no code lets be built as read (a misread flight: risers of 31", or 30 of
            // 3½") is left out and asked about, never built.
            let mut unbuildable = Vec::new();
            for st in found {
                if sp.stairs.iter().any(|x| x.name.eq_ignore_ascii_case(&st.name)) {
                    continue;
                }
                match sp.stair_unbuildable(&st) {
                    Some(why) => unbuildable.push(format!("{} on {}: {why}", st.name, st.level)),
                    None => sp.stairs.push(st),
                }
            }
            if !unbuildable.is_empty() {
                progress_line(&format!("  stairs left out (can't be built as read): {}", unbuildable.join("; ")));
                job.add_finding(
                    StageName::BimBuild,
                    "Stairs left out: they can't be built as read",
                    &format!("{} stairs found in their stair spaces measure risers no code allows: {}", unbuildable.len(), unbuildable.join("; ")),
                    2,
                    vec!["Check the stair's treads and the levels it joins on the plans, then add it with stairs.detect or the building spec".into()],
                    None,
                    false,
                );
            }
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
    }
    // The branch circuits (their runs went in with the MEP parts): one tag each, for the takeoff;
    // not the typical-room views' (each room's own circuits are those). In the spec before the
    // build, so each piece of a run knows its circuit, panel and conductors (Q6157).
    *circuits = job.circuits.iter().filter(|c| !room_view_circuits.contains(&c.id)).cloned().collect();
    if !circuits.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        super::printcond::store_circuits(&mut sp, &circuits);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // The mounting heights the notes of the sheets it didn't import list (a legend sheet's
    // general notes, an accessibility sheet): the devices' heights after their own notes, the
    // elevations, the enlarged plans and the legends (Q6158).
    let t_notes = web_time::Instant::now();
    let notes = mount_notes(job);
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let sheets: BTreeSet<&str> = notes.iter().map(|n| n.sheet.as_str()).collect();
        progress_line(&format!(
            "  mounting heights the sheets' notes list: {} on {} ({:.1} s)",
            notes.len(),
            if sheets.is_empty() { "no sheet".to_string() } else { sheets.into_iter().collect::<Vec<_>>().join(", ") },
            t_notes.elapsed().as_secs_f64()
        ));
        sp.mount_notes = notes;
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // The trades' documents (Q6162): the submittals' and specification sections' facts every
    // trade's pieces are laid out from (concrete mix, PT design, joists, trusses, hardware sets,
    // accessories…). Read once: a resumed job keeps what it read. A job given no submittals
    // still reads its specifications (Q6835: a project manual's door hardware sets).
    let trade_specs = job_specs(job);
    if (!job.submittals.is_empty() || !trade_specs.is_empty())
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        let t_docs = web_time::Instant::now();
        let line = match prev_trades.take() {
            Some(prev) => {
                sp.trades = prev;
                "kept from the job's earlier read".to_string()
            }
            None => {
                let mut paths = job.submittals.clone();
                paths.extend(trade_specs);
                super::tradeatoms::read_documents(s, &mut sp, &paths)
            }
        };
        progress_line(&format!("  trade documents: {line} ({:.1} s)", t_docs.elapsed().as_secs_f64()));
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // The opening headers the structural sheets give (Q6741): the header schedule's column per
    // stud wall and the typical opening details naming a header for a kind of room. Read every
    // run (a resumed job's spec may predate the reader).
    let structural_texts = header_documents_step(s, job)?;
    // The shear walls (Q6790): the shear wall and anchor schedules, the wall sheathing note and the
    // framing plans' shear wall and hold-down tags put onto their levels' plans.
    shear_documents_step(s, job, placer.as_deref(), structural_texts)?;
    // The layer values the legends and typical details state (Q6780): an R-value legend, the
    // board behind a tub or shower, the blocking's mineral wool, the floor/ceiling rating. Read
    // every run, before the build lays the trades' pieces out. The window details and approved
    // window submittals too: each window's frame depth and plane (Q6828).
    layer_documents_step(s, job)?;
    // What a general note calls for at every exposed corner (Q6869: corner guards), before the
    // build lays the specialties out.
    corner_documents_step(s, job)?;
    // Whose work each element is (Q6167): the notes, specifications and submittals read for who
    // furnishes and installs what another trade may own, the fire alarm devices given their kinds
    // by the legends. Before the build: its pieces leave out a box that isn't ours.
    let t_scope = web_time::Instant::now();
    let (scope_summary, scope_docs_read) = scope_step(s, job);
    *scope_docs = scope_docs_read;
    progress_line(&format!("  whose work: read in {:.1} s", t_scope.elapsed().as_secs_f64()));
    let budget_s = super::bspec::BUILD_BUDGET_S;
    // The job merges walls read off several sheets after the build: its own line says the counts
    // the model ends with (= bim.tree), the build's would be a second, earlier set.
    // The specification's wiring methods by area, minimum raceway and circuits per homerun: what
    // the build routes the circuits by (Q6152).
    route_methods_step(s, job, &scope_docs);
    // The specifications' insulation schedules and hanger tables (Q6868): what the build lays
    // on every pipe and duct.
    crate::cmd::pipeaccess::job_step(s, &job_specs(job));
    // The documents' low-voltage pathways (Q6203): what the build routes each outlet's by.
    lv_pathways_step(s, job, &scope_docs);
    // The slab level's drains its plans give no height (Q6148): under its floor to the building
    // drain, built there, not in its ceiling.
    *drain_slope = Value::Null;
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let (moved, length) = super::ugplan::slab_drains(&mut sp);
        if moved > 0 {
            let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
            progress_line(&format!(
                "  slab-level drains under the floor: {moved} runs, {:.0} ft, at the building drain's invert ({} ft, rule) where the plans give no invert",
                length / upf,
                super::ugplan::rules().depths.drain_invert_ft
            ));
        }
        // Then sloped between the inverts the plans print by them.
        let sloped = super::ugplan::slope_drains(&mut sp);
        if sloped.inverts > 0 {
            progress_line(&format!(
                "  slab-level drains sloped between the plans' inverts: {} of {} invert notes on a drain ({} networks, {} runs, {}), {} span(s) flatter than the code's least fall{}",
                sloped.attached,
                sloped.inverts,
                sloped.networks,
                sloped.runs,
                sloped.range_ft.map_or_else(|| "no depth".to_string(), |(a, b)| format!("{a:.2}-{b:.2} ft below the floor")),
                sloped.flatter_than_code,
                if sloped.unattached.is_empty() { String::new() } else { format!("; no drain by {:?}", sloped.unattached) }
            ));
        }
        if sloped.inverts > 0 {
            *drain_slope = sloped.json();
        }
        if moved > 0 || sloped.runs > 0 {
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
    }
    // An earlier pass's site work out of the spec: the site work step builds it again from the
    // site plans (never twice).
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
        && super::sitework::forget(&mut sp) > 0
    {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // The elevator submittal's hoistway (Q6608): its clear size, pit and overhead, which the
    // build sets the shaft, its pit and the overrun by.
    if !job.submittals.is_empty() {
        let t = web_time::Instant::now();
        match s.execute("elevator.read", &json!({"files": job.submittals})) {
            Ok(r) if !r["elevator_data"].is_null() => progress_line(&format!(
                "  elevator hoistway read from the submittals in {:.1} s: {} ({:?})",
                t.elapsed().as_secs_f64(),
                r["elevator_data"],
                r["files"]
            )),
            Ok(r) => progress_line(&format!("  elevator submittals: no hoistway size, pit or overhead read ({:?})", r["files"])),
            Err(e) => progress_line(&format!("  elevator submittals not read: {e}")),
        }
    }
    // The delegated slab and foundation design among the submittals (Q6791): the PT tendon
    // layouts, the forming plan's ribs and footings, which the build lays the slab out by instead
    // of the default slab rule.
    if !job.submittals.is_empty() {
        let t = web_time::Instant::now();
        match s.execute("foundation.read", &json!({"files": job.submittals})) {
            Ok(r) if r["applied"].as_bool() == Some(true) => progress_line(&format!(
                "  slab and foundation design read from the submittals in {:.1} s: {} page(s) {}; {} footing schedule row(s), slab {} in, ribs {:?} in",
                t.elapsed().as_secs_f64(),
                r["design_pages"].as_array().map_or(0, Vec::len),
                r["design_pages"],
                r["footing_types"].as_array().map_or(0, Vec::len),
                r["slab_in"],
                r["rib_in"]
            )),
            Ok(r) => progress_line(&format!(
                "  slab and foundation design: no design page read ({} file(s) looked at): the slab is laid out by the default rule",
                r["files"].as_array().map_or(0, Vec::len)
            )),
            Err(e) => progress_line(&format!("  slab and foundation design not read: {e}")),
        }
    }
    *result = s.execute("model.build", &json!({"budget_s": budget_s, "echo": false}))?;
    result["scheduled_specialties"] = scheduled_specialties;
    result["unit_codes"] = unit_codes;
    few_openings_findings(job, &result);
    result["scope"] = scope_summary;
    // Foreign pipe and duct out of electrical gear's dedicated space (NEC 110.26(E)(1)): what the
    // plans run through it the build offset past the gear's side as the field installs it, the
    // drawn route kept on the run beside the corrected one.
    gear_space_finding(job, &result["gearSpace"], "");
    window_tag_findings(job, &result["window_tags"]);
    bim_step(s, job, "model built", t);
    Ok(schedule_no_subs)
}

fn step_circuits_and_model_rooms(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx, schedule_no_subs: crate::Result<bool>) -> Result<()> {
    let BuildCtx {
        placer,
        placer_log,
        shells,
        left_out,
        plan_diffs,
        placed,
        symbol_report,
        architect_report,
        exclusions_report,
        unit_panels,
        circuits,
        drain_slope,
        result,
        ..
    } = cx;
    // Door hardware, furniture and casework: read and built, or why none (Q6835).
    let furnishings = furnishings_summary(&result);
    progress_line(&furnishings_line(&furnishings));
    result["furnishings"] = furnishings;
    result["left_out"] = json!(left_out);
    // Each sheet's registration onto its level's plan: how, the transform and its error or
    // score, or why none holds (its elements are left out above, never built off the building).
    if let Some(log) = &placer_log
        && let Ok(l) = log.lock()
    {
        result["sheet_registration"] = json!(*l);
    }
    if !drain_slope.is_null() {
        result["drain_slope"] = std::mem::take(drain_slope);
    }
    match schedule_no_subs {
        Ok(no_subs) => result["fixture_schedule_no_substitutions"] = json!(no_subs),
        Err(e) => result["fixture_schedule_error"] = json!(e.to_string()),
    }
    result["typical_plan_diffs"] = json!(plan_diffs.iter().take(MAX_PLAN_DIFFS).collect::<Vec<_>>());
    if !unit_panels.is_null() {
        unit_panel_findings(job, &unit_panels);
        result["unit_panels"] = std::mem::take(unit_panels);
    }
    if let Some(db) = result.get("deviceBuild") {
        let line = format!(
            "  device heights: {}; defaults (no document) by kind: {}; set in a wall's face: {}, no wall there: {}; drawn apart but seated on one spot, spread along their face: {}; drawn clear of the walls, hung from the ceiling: {}; outside their level's footprint: {}",
            db["heights_from"],
            db["defaults_by_kind"],
            db["in_wall"],
            db["no_wall"],
            db["spread_off_one_spot"],
            db["hung_from_ceiling"],
            db["misplaced"]
        );
        progress_line(&line);
        // Devices read outside the building with no circuit: not built, each a review item.
        if let Some(n) = db.get("outside_unbuilt").and_then(Value::as_u64).filter(|n| *n > 0) {
            let first: Vec<String> = db["outside_unbuilt_first"]
                .as_array()
                .into_iter()
                .flatten()
                .take(20)
                .map(|v| format!("{} on {} ({} ft out)", v["mark"].as_str().unwrap_or("?"), v["sheet"].as_str().unwrap_or("?"), v["outside_ft"]))
                .collect();
            progress_line(&format!("  read outside the building with no circuit, not built (review): {n}"));
            job.add_finding(
                StageName::BimBuild,
                "Devices read outside the building with no circuit (not built)",
                &format!(
                    "{n} devices were read more than 2 ft outside their level's footprint with no circuit, on sheets whose other devices stand in the building: nothing ties them to the building (a grid bubble's label, a tag or a note read as a device), so they are not built: {}",
                    first.join("; ")
                ),
                2,
                vec!["Confirm each on its sheet: place it (a site or canopy item) or leave it out".into()],
                None,
                false,
            );
        }
        // A view that did not register onto its level's plan: its devices not built, the view named.
        if let Some(views) = db.get("unregistered_views").and_then(Value::as_array).filter(|v| !v.is_empty()) {
            unregistered_views_finding(job, "devices", views);
        }
        // A plumbing fixture type whose rough-in height no schedule, detail or note gives: one
        // review item a type, not a silent default.
        if let Some(types) = db.get("fixture_defaults_by_type").and_then(Value::as_object) {
            for (ty, n) in types {
                let n = n.as_u64().unwrap_or(0);
                job.add_finding(
                    StageName::BimBuild,
                    &format!("No rough-in height for plumbing fixture {ty}"),
                    &format!(
                        "No fixture schedule, detail or note gives the mounting height of {ty} ({n} in the model): they stand at the rules data's usual height, marked a default"
                    ),
                    2,
                    vec!["Find the height in the fixture's detail or cut sheet, or ask the engineer (RFI)".into(), "Set the type's height".into()],
                    None,
                    false,
                );
            }
        }
    }
    if let Some(place) = placer.as_deref() {
        let (n, missed) = number_rooms_from_other_trades(s, job, place)?;
        if n > 0 || !missed.is_empty() {
            progress_line(&format!("  rooms numbered from other trades' plans and the plans' stray numbers: {n}; not numbered: {missed:?}"));
        }
        let trade_rooms = name_rooms_from_other_trades(s, job, place)?;
        result["trade_rooms"] = trade_rooms;
    }
    let scraps = drop_numbered_scraps(s)?;
    if scraps > 0 {
        progress_line(&format!("  room scraps dropped (under {SCRAP_SF} sf, a bigger room of the level has their number): {scraps}"));
    }
    if let Some(shell) = shells.as_ref() {
        let outside = drop_rooms_outside_shell(s, shell)?;
        if outside > 0 {
            progress_line(&format!("  rooms outside the building's shell dropped: {outside}"));
            job.add_finding(
                StageName::BimBuild,
                "Rooms outside the building",
                &format!("{outside} rooms traced outside their level's exterior walls were left out"),
                1,
                vec!["Check the plan's labels outside the building".into()],
                None,
                false,
            );
        }
    }
    let stacked = number_stacked_rooms(s)?;
    if stacked > 0 {
        progress_line(&format!("  rooms numbered from the same room on another floor: {stacked}"));
    }
    // Every room the rooms stage kept with an outline is in the model: the build's own trace
    // missed some (Q6285: 16 of 167 built); those are built from the stage's trace, and one that
    // can't be is reported with why.
    let (from_trace, not_built) = build_kept_rooms(s, job, shells.as_deref())?;
    if from_trace > 0 || !not_built.is_empty() {
        progress_line(&format!(
            "  rooms read but missed by the build's trace: {from_trace} built from the rooms stage's trace, {} not built",
            not_built.len()
        ));
    }
    // Per level: the room tags the rooms stage read against the rooms built with their numbers
    // (Q6899).
    let tags = tags_read_vs_built(s, job);
    if !tags.is_empty() {
        let each: Vec<String> = tags.iter().map(|(l, (read, built))| format!("{l}: {read} read, {built} built")).collect();
        progress_line(&format!("  room tags read vs rooms built, by level: {}", each.join("; ")));
        result["room_tags_by_level"] =
            json!(tags.iter().map(|(l, (read, built))| (l.clone(), json!({"read": read, "built": built}))).collect::<serde_json::Map<_, _>>());
    }
    // Every room element, however the build made or renamed it, with its scheduled finishes.
    let stamped = stamp_room_finishes(s)?;
    if stamped > 0 {
        progress_line(&format!("  room finishes onto rooms built or renamed after the model: {stamped}"));
    }
    if from_trace > 0 {
        result["rooms_built_from_trace"] = json!(from_trace);
    }
    if !not_built.is_empty() {
        let mut why: BTreeMap<String, usize> = BTreeMap::new();
        for r in &not_built {
            *why.entry(r.get("why").and_then(Value::as_str).unwrap_or("").to_string()).or_default() += 1;
        }
        job.add_finding(
            StageName::BimBuild,
            "Rooms read but not built",
            &format!("{} rooms the rooms stage kept (with an outline, or a room tag) are not in the model: {why:?}", not_built.len()),
            2,
            vec!["See bim_build rooms_not_built for each room and why".into()],
            None,
            false,
        );
        result["rooms_not_built"] = json!(not_built);
    }
    // The rooms numbered since the build are no longer asked about; one of a numbered name still
    // with none is (Q6593).
    let unnumbered = super::bspec::ask_unnumbered_rooms(s.doc_mut()?);
    if !unnumbered.is_empty() {
        progress_line(&format!("  rooms of a numbered name with no number (asked which): {}", unnumbered.len()));
        result["rooms_unnumbered"] = json!(unnumbered.len());
    }
    let t = web_time::Instant::now();
    if let Some(v) = placed.take() {
        result["devices"] = v;
    }
    result["symbol_table"] = std::mem::take(symbol_report);
    result["architect_objects"] = std::mem::take(architect_report);
    if !exclusions_report.is_null() {
        result["keynote_exclusions"] = std::mem::take(exclusions_report);
    }
    // The circuits stay in the spec after the build's own steps.
    if !circuits.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        super::printcond::store_circuits(&mut sp, &circuits);
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        result["circuits"] = json!(circuits.len());
    }
    // The model's rooms are the job's rooms on the levels it built.
    if let Some(by_level) = rooms_from_model(s, job)
        && let Some(o) = result.as_object_mut()
    {
        o.insert("rooms_by_level".into(), by_level);
    }
    // Q6002: the rooms as elements, then what the readers found on every element.
    bim_step(s, job, "circuits and model rooms", t);
    Ok(())
}

fn step_room_volumes(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    let t = web_time::Instant::now();
    // The architectural floor plans only: tracing the whole print set took over 10 min.
    let arch: Vec<&SheetRegion> =
        job.sheet_regions.iter().filter(|r| r.kind == "plan" && r.not_built.is_empty() && r.discipline.eq_ignore_ascii_case("A")).collect();
    let arch: Vec<[f64; 4]> = floor_plans_first(job, arch).into_iter().map(SheetRegion::plan_rect).collect();
    let volumes = if arch.is_empty() { json!({}) } else { json!({"regions": arch}) };
    // A print set's room volumes: after the build the stacked model sits on the lowest level's
    // plan and the trace ran for 18+ min on Windows. The rooms are already model elements.
    let no_rooms = s.doc().map_or(true, |d| super::bspec::room_elements(d).is_empty());
    let volumes = if job.sheet_regions.len() > 8 && no_rooms { json!({"clear": true}) } else { volumes };
    match s.execute("rooms.build", &volumes) {
        Ok(v) => result["room_volumes"] = v.get("built").cloned().unwrap_or(Value::Null),
        Err(e) => result["room_volumes_error"] = json!(e.to_string()),
    }
    bim_step(s, job, "room volumes built", t);
    Ok(())
}

fn step_panel_schedules(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
) -> Result<(Kept<Vec<(String, cadaddy_doc::Drawing)>>, Kept<Vec<(String, cadaddy_doc::Drawing)>>)> {
    let BuildCtx { result, .. } = cx;
    // The panel schedules (each circuit's breaker and its type), for the devices' props.
    let t = web_time::Instant::now();
    let pages = Kept::new("electrical pages", s.doc().map(|d| electrical_pages(d, job)).unwrap_or_default());
    let sched_pages = Kept::new("panel schedule pages", s.doc().map(|d| panel_pages(d, job)).unwrap_or_default());
    // (the schedules the sheet-index answers gave, Q6517, and those an answer gave off a sheet
    // lettered in strokes, Q6516)
    let schedules = super::strokesheets::with_answered_panels(
        with_answered_panels(job, panel_schedules(&sched_pages)),
        super::strokesheets::answered_tables(job).0,
    );
    result["panel_schedule_sheets"] = json!(sched_pages.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>());
    // Q6703: the schedules and panels the set marks as a bid alternate's: kept apart, never built
    // as base bid.
    {
        let texts: Vec<(&str, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> =
            sched_pages.iter().map(|(n, d)| (n.as_str(), super::panelsched::sheet_texts(d))).collect();
        let set: Vec<(&str, &[cadaddy_mepfix::sheet_facts::TextItem])> = texts.iter().map(|(n, t)| (*n, t.as_slice())).collect();
        let noted = super::panelsched::alternate_panels(&set, &schedules);
        let scheduled: Vec<String> = schedules
            .iter()
            .filter(|p| super::panelsched::is_alternate(p))
            .map(|p| format!("{} ({})", p.panel, p.header.get(super::panelsched::BID_BASIS).cloned().unwrap_or_default()))
            .collect();
        if !noted.is_empty() || !scheduled.is_empty() {
            let all: Vec<String> = scheduled.iter().cloned().chain(noted.iter().map(|(t, (sh, note))| format!("{t} ({sh}: \"{note}\")"))).collect();
            progress_line(&format!("  panels kept as bid alternates (not built as base bid): {}", all.join("; ")));
            result["alternate_panels"] = json!({"scheduled": scheduled, "noted": noted.iter().map(|(t, (sh, note))| json!({"panel": t, "sheet": sh, "note": note})).collect::<Vec<_>>()});
        }
    }
    if schedules.is_empty() {
        no_panel_schedules(job, &sched_pages, result);
    }
    if !schedules.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        let typed = schedules.iter().flat_map(|p| &p.circuits).filter(|c| !c.protection.is_empty()).count();
        progress_line(&format!(
            "  panel schedules: {} ({} circuits, {typed} with their breaker's type): {}",
            schedules.len(),
            schedules.iter().map(|p| p.circuits.len()).sum::<usize>(),
            schedules.iter().map(|p| p.panel.as_str()).collect::<Vec<_>>().join(", ")
        ));
        result["panel_schedules"] = json!(schedules.len());
        let off_pictures: Vec<String> = schedules
            .iter()
            .filter(|p| p.header.contains_key(super::schedule_tables::PICTURE_READ))
            .map(|p| format!("{} ({})", p.panel, p.source))
            .collect();
        if !off_pictures.is_empty() {
            progress_line(&format!(
                "  panel schedules read off pictures (raster OCR of schedules printed as images; derived, flagged on each panel): {}",
                off_pictures.join(", ")
            ));
            result["panel_schedules_off_pictures"] = json!(off_pictures);
        }
        sp.mep.panel_schedules = schedules;
        // The load summaries and demand calculations beside them (the load calculation's check).
        let lc = super::loadcalc::rules();
        let mut summaries: Vec<cadaddy_walk3d::LoadSummary> = Vec::new();
        for (number, sub) in sched_pages.iter() {
            summaries.extend(super::loadcalc::read_summaries(&cadaddy_mepfix::sheet_facts::texts(sub), number, &lc));
        }
        if !summaries.is_empty() {
            progress_line(&format!(
                "  load summaries: {} ({})",
                summaries.len(),
                summaries.iter().map(|x| format!("{} {}", x.source, x.title)).collect::<Vec<_>>().join("; ")
            ));
            result["load_summaries"] = json!(summaries.len());
        }
        sp.mep.load_summaries = summaries;
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    // The wire-length tables these pages print that the drawing doesn't hold (Q6545), kept in
    // the spec: the router sizes the circuits by them as Validate checks them.
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let kept = super::wiretable::keep_job_tables(s.doc()?, &mut sp, &sched_pages);
        if kept > 0 {
            progress_line(&format!("  wire-length tables off the job's pages: {kept} ({})", sp.mep.wire_length_read));
        }
        result["wire_length_tables"] = json!({"kept": kept, "read": sp.mep.wire_length_read});
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    bim_step(s, job, "panel schedules", t);
    Ok((pages, sched_pages))
}

fn step_electrical_gear(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>,
    sched_pages: Kept<Vec<(String, cadaddy_doc::Drawing)>>,
) -> Result<()> {
    let BuildCtx { placer, result, .. } = cx;
    // Q6516: the tables of sheets lettered in strokes that read unsure or not at all are asked
    // for, with their pictures.
    if let Ok((sp, _)) = super::bspec::current(s, "bim_build") {
        super::strokesheets::table_questions(job, &sched_pages, &sp.mep.panel_schedules, &sp.mep.fixture_schedule, result);
    }
    // The panel schedules are read: their sheets go.
    drop(sched_pages);
    // The electrical gear the plans don't place, from the schedules, the one-line and the gear
    // submittals, in its rooms; the feeders between; the gear checked (entry, lugs) and reviewed.
    let t = web_time::Instant::now();
    // Q6763: a plan keynote by a unit's tag that says its disconnect comes with it (`CONNECT TO
    // FACTORY MOUNTED DISCONNECT`) onto the unit's record: no field disconnect is added for it.
    match equipment_keynotes(s, job, &pages) {
        Ok(n) if n > 0 => {
            progress_line(&format!("  equipment keynotes saying the unit brings its own disconnect: {n}"));
            result["equipment_integral_disconnects"] = json!(n);
        }
        Ok(_) => {}
        Err(e) => result["equipment_keynotes_error"] = json!(e.to_string()),
    }
    if let Err(e) = gear_step(s, job, &pages, placer.as_deref(), result) {
        result["gear_error"] = json!(e.to_string());
    }
    bim_step(s, job, "electrical gear", t);
    Ok(())
}

fn step_rcp_lights(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, ceiling_moved, .. } = cx;
    // Each typical room's ceiling lights where its reflected ceiling plan draws and dimensions
    // them (after the gear, whose step may build the devices again; before the conduit).
    let t = web_time::Instant::now();
    *ceiling_moved = 0usize;
    match rcp_light_step(s, job) {
        Ok(v) if !v.is_null() => {
            progress_line(&format!("  ceiling lights set where the typical rooms' reflected ceiling plans draw them: {v}"));
            *ceiling_moved += v["moved"].as_u64().map_or(0, |n| usize::try_from(n).unwrap_or(0));
            result["rcp_lights"] = v;
        }
        Ok(_) => {}
        Err(e) => result["rcp_lights_error"] = json!(e.to_string()),
    }
    // The ceiling devices no document gives a height at the ceiling over them as the rooms stand
    // now (rooms numbered since the build take their spec room's ceiling).
    if let Ok((sp, true)) = super::bspec::current(s, "bim_build") {
        let n = super::propfill::reseat_ceiling_devices(s.doc_mut()?, &sp);
        if n > 0 {
            s.touch();
            progress_line(&format!("  ceiling devices set at the ceiling over them as the rooms stand now: {n}"));
            result["ceiling_devices_reseated"] = json!(n);
            *ceiling_moved += n;
        }
    }
    bim_step(s, job, "lights at their RCP spots", t);
    Ok(())
}

fn step_fire_alarm_panels(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { scope_docs, result, .. } = cx;
    // The fire alarm panels where the documents put them (proposed, in their rooms).
    let t = web_time::Instant::now();
    fa_panels_step(s, job, &scope_docs, result);
    bim_step(s, job, "fire alarm panels", t);
    Ok(())
}

fn step_keynotes(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx, pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // What the electrical keynotes ask built (a BDA system's boxes and conduit).
    let t = web_time::Instant::now();
    if let Err(e) = keynote_step(s, job, &pages, result) {
        result["keynotes_error"] = json!(e.to_string());
    }
    bim_step(s, job, "keynotes", t);
    Ok(())
}

fn step_dampers(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx, pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>) -> Result<()> {
    let BuildCtx { placer, result, .. } = cx;
    // The dampers the mechanical plans tag, in their ducts, with their power and fire alarm
    // modules (Q6182).
    let t = web_time::Instant::now();
    if let Err(e) = dampers_step(s, job, &pages, placer.as_deref(), result) {
        result["dampers_error"] = json!(e.to_string());
    }
    bim_step(s, job, "dampers", t);
    Ok(())
}

fn step_fire_alarm_outputs(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx, pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>) -> Result<()> {
    let BuildCtx { placer, result, .. } = cx;
    site_then_documented_objects(s, job, &pages, placer.as_deref(), result);
    // What the fire alarm's sequence calls for, completed where the drawings show no relay (Q6647).
    let t = web_time::Instant::now();
    if let Err(e) = fa_outputs_step(s, result) {
        result["fa_outputs_error"] = json!(e.to_string());
    }
    bim_step(s, job, "fire alarm outputs", t);
    Ok(())
}

fn step_sprinkler_switches(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { fa_shop_inputs, result, .. } = cx;
    // The sprinkler valves' tamper and waterflow switches, each on its fire alarm input (Q6811).
    let t = web_time::Instant::now();
    if let Err(e) = fa_supervisory_step(s, job, &fa_shop_inputs, result) {
        result["fa_supervisory_error"] = json!(e.to_string());
    }
    bim_step(s, job, "sprinkler supervisory switches", t);
    Ok(())
}

fn step_feeder_routes(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { placer, result, .. } = cx;
    // Everything the sheets place is placed: the placer and the sheet linework it fits go.
    *placer = None;
    // The feeders' conduit, gear to gear (proposed).
    let t = web_time::Instant::now();
    if let Err(e) = feeder_step(s, job, result) {
        result["feeders_error"] = json!(e.to_string());
    }
    bim_step(s, job, "feeder routes", t);
    Ok(())
}

fn step_conduit_routes(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The circuits routed again now their panels and feeders stand (Q6152), and what it found.
    let t = web_time::Instant::now();
    // A step of the build: a model built with routing switched off stays unrouted (Q6657: only
    // conduit.reroute asked for by name turns it on again).
    match super::conduitroute::reroute(s) {
        Ok(v) => progress_line(&format!("  conduit rerouted with the gear placed: {v}")),
        Err(e) => result["conduit_reroute_error"] = json!(e.to_string()),
    }
    bim_step(s, job, "conduit routes", t);
    Ok(())
}

fn step_underground(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx, pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Buried work the set issues no plan for: its underground sheets generated.
    let t = web_time::Instant::now();
    if let Err(e) = underground_step(s, job, &pages, result) {
        result["underground_error"] = json!(e.to_string());
    }
    bim_step(s, job, "underground", t);
    Ok(())
}

fn step_finished_grade(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The buried runs outside the building laid to finished grade (Q6786), now every one is
    // built (the site work's, the services', the feeders routed to the site's gear).
    let t = web_time::Instant::now();
    if let Err(e) = grade_step(s, job, result) {
        result["finished_grade_error"] = json!(e.to_string());
    }
    bim_step(s, job, "finished grade", t);
    Ok(())
}

fn step_properties_filled(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { panel_top, schedule_picture, schedule_sheet, schedule, fixtures_read, result, .. } = cx;
    let t = web_time::Instant::now();
    // The build's rooms only: the rooms stage traced the plans sheet by sheet already.
    let fill = match &panel_top {
        Some((top, doc)) => json!({"panel_top_in": top, "panel_top_doc": doc, "rooms": "built"}),
        None => json!({"rooms": "built"}),
    };
    match s.execute("bim.props.fill", &fill) {
        Ok(v) => {
            if let Some(n) = v.get("panels_heighted").and_then(Value::as_u64) {
                progress_line(&format!("  panels at the general note's height to top: {n}"));
            }
            // Devices in no room (outside every room, not on a room's wall): per level.
            if let Some(m) = v.get("devices_in_no_room").and_then(Value::as_object).filter(|m| !m.is_empty()) {
                let per: Vec<String> = m.iter().map(|(l, n)| format!("{}: {n}", if l.is_empty() { "no level" } else { l })).collect();
                progress_line(&format!("  devices in no room: {}", per.join(", ")));
                // A finding, with why (Q6387): never '(no room)' silently in the schedules.
                let n: u64 = m.values().filter_map(Value::as_u64).sum();
                let why: Vec<String> = v
                    .get("devices_in_no_room_why")
                    .and_then(Value::as_object)
                    .map(|w| w.iter().map(|(k, c)| format!("{c} {k}")).collect())
                    .unwrap_or_default();
                job.add_finding(
                    StageName::BimBuild,
                    &format!("{n} devices in no room"),
                    &format!("By level: {}. Why: {}", per.join(", "), why.join("; ")),
                    2,
                    vec!["Check the rooms traced where they stand, and the face of the wall each is set in (each one's room_review note)".into()],
                    None,
                    false,
                );
            }
            // Boxes the partition legend gives no ring for: their wall's type is unknown.
            let untyped = v.get("wall_boxes_untyped").and_then(Value::as_u64).unwrap_or(0);
            if untyped > 0 {
                job.add_finding(
                    StageName::BimBuild,
                    &format!("{untyped} wall boxes on walls of unknown build-up: no mud ring"),
                    "No tag on the plans types their walls, and no tagged wall of the same thickness says what they are",
                    2,
                    vec!["Tag the walls (or check the partition legend's marks) so their boxes get rings".into()],
                    None,
                    false,
                );
            }
            result["props"] = v;
            // The plumbing fixtures, now their kinds are filled: each connected to its lines.
            if let Ok((sp, _)) = super::bspec::current(s, "bim_build") {
                // The lines each fixture's schedule row decides (Q6877), the ones it joins.
                if let Some(sch) = schedule.as_ref() {
                    let stamped = super::plumbing::stamp_services(s.doc_mut()?, sch);
                    progress_line(&format!("  plumbing fixtures whose schedule row decides their lines: {stamped}"));
                }
                let c = super::plumbing::connect(s.doc_mut()?, &sp);
                progress_line(&format!("  plumbing fixtures connected to their lines: {c}"));
                // typed by a schedule read off a picture: they say so (Q6895)
                if let (Some(basis), Some(sch)) = (&schedule_picture, &schedule) {
                    let tags: BTreeSet<String> = sch
                        .rows
                        .iter()
                        .flat_map(|r| cadaddy_mepfix::fixture_schedule::tags_of(&r.tag))
                        .map(|t| t.trim().to_ascii_uppercase())
                        .collect();
                    let n = super::schedule_tables::mark_picture_fixtures(
                        s.doc_mut()?,
                        &tags,
                        &format!("plumbing fixture schedule {basis}"),
                        &schedule_sheet,
                    );
                    progress_line(&format!("  plumbing fixtures typed by the schedule read off a picture, marked so: {n}"));
                }
                fixtureless_finding(job, &c, &fixtures_read);
                result["plumbing"] = c;
            }
            // The toilet accessories again, now every room is built (the rooms built from the
            // trace above weren't there when model.build laid the trade pieces) and each fixture
            // knows its room: each piece goes on a wall by the fixture its kind is set by, a
            // submittal's quantity shared over all the units (Q6795: half the units had none,
            // the rest two of each).
            match s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})) {
                Ok(r) => progress_line(&format!("  toilet accessories laid again over the finished rooms: {}", r["checks"]["accessories"])),
                Err(e) => progress_line(&format!("  toilet accessories not laid again over the finished rooms: {e}")),
            }
            // The doors' hardware again, now each door has its number and its door schedule row
            // (Q6835: the build laid it before the fill gave them, so no door list or row could
            // name a door's set): the report's counts are these.
            match s.execute("bim.atoms.build", &json!({"trades": ["openings"]})) {
                Ok(r) => {
                    result["tradeChecks"]["doorHardware"] = r["checks"]["doorHardware"].clone();
                    let furnishings = furnishings_summary(&result);
                    progress_line(&format!("  laid again with the doors' numbers and schedule rows:{}", furnishings_line(&furnishings)));
                    result["furnishings"] = furnishings;
                }
                Err(e) => progress_line(&format!("  door hardware not laid again with the doors' numbers: {e}")),
            }
        }
        Err(e) => job.add_finding(
            StageName::BimBuild,
            &format!("The elements' properties could not be filled: {e}"),
            "bim.props.fill failed after the build",
            3,
            vec!["Run bim.props.fill once the model is built".into()],
            None,
            false,
        ),
    }
    // Doors no document read gives a hardware set (after the fill: their final count).
    let practice = result["furnishings"]["door_hardware"]["trade_practice_set"].as_u64().unwrap_or(0);
    if practice > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("RFI: {practice} door(s) have no hardware set in the documents read"),
            "No hardware schedule, specification hardware set or door schedule row read gives these doors a set; each took the trade-practice set (hinges by its height, a lever lockset, a stop), marked inferred",
            3,
            vec![
                "Give the job the door hardware submittal or the specification's Door Hardware section (job.start submittals / specs)".into(),
                "Check the doors' hardware_set property (bim.props.find {kind: door, where: {hardware_set: ...}})".into(),
            ],
            None,
            false,
        );
    }
    // The plans kept out of the building (MUST 3), for the job report.
    let skipped = not_built_sheets(job);
    if !skipped.is_empty()
        && let Some(o) = result.as_object_mut()
    {
        o.insert("not_built".into(), json!(skipped));
    }
    // Tags are identities: one element per door, room and device however many sheets show it,
    // each door between its two rooms, and the schedules checked against the plans. Never stops
    // the job: a failure is a finding.
    bim_step(s, job, "properties filled", t);
    Ok(())
}

fn step_tag_identity(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    let t = web_time::Instant::now();
    identity_step(s, job, result);
    bim_step(s, job, "tag identity", t);
    Ok(())
}

fn step_submittals_applied(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, reseated, in_reach, .. } = cx;
    // The devices whose wall the identity merge removed: set in the wall there now.
    *reseated = 0usize;
    if let Ok((sp, true)) = super::bspec::current(s, "bim_build") {
        let n = super::propfill::rehost_devices(s.doc_mut()?, &sp);
        if n > 0 {
            progress_line(&format!("  devices set in their walls again (their walls merged): {n}"));
        }
        result["devices_reseated"] = json!(n);
        *reseated = n;
    }
    // The controls in rooms the documents mark accessible within reach (Q6555), now every element
    // has its room (a panel's is filled above): a panel topped at a general note's height comes
    // down to the accessible maximum, its record with it, the design height kept beside; the
    // conduit follows when the circuits are routed again below.
    *in_reach = 0usize;
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let k = super::reach::keep_within(s.doc_mut()?, &sp, None, &[]);
        if k.moved() > 0 && super::reach::follow_records(&mut sp, &k) > 0 {
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
        if k.moved() + k.recorded + k.too_tall > 0 {
            s.touch();
            let kinds: Vec<String> = k.by_kind.iter().map(|(kind, n)| format!("{kind} {n}")).collect();
            progress_line(&format!(
                "  controls in accessible rooms set within reach: {} of {} ({}); built from corrected records, their correction recorded: {}; too tall to be in reach, left for review: {}",
                k.moved(),
                k.checked,
                kinds.join(", "),
                k.recorded,
                k.too_tall
            ));
        }
        *in_reach = k.moved();
        result["accessible_reach"] = k.to_json();
    }
    if !job.submittals.is_empty() {
        let t = web_time::Instant::now();
        submittals_step(s, job, result);
        bim_step(s, job, "submittals applied", t);
    }
    Ok(())
}

fn step_room_wide_keynotes(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx, pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The keynotes over a kind of device in some rooms (`ALL … RECEPTACLES SHALL BE …`), onto
    // every such device there, before the code rules read what the documents say of them.
    let t = web_time::Instant::now();
    if let Err(e) = scoped_keynotes_step(s, &pages, result) {
        result["keynote_scopes_error"] = json!(e.to_string());
    }
    bim_step(s, job, "room-wide keynotes", t);
    Ok(())
}

fn step_code_rules(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The code rules on the devices first (their product follows the decision: a GFCI built standard is a receptacle,
    // a guest room's is the tamper-resistant one; tamper-resistant in guest rooms, GFCI by circuit), the
    // decisions the documents can't make left `undecided` and asked.
    let t = web_time::Instant::now();
    if let Ok((sp, true)) = super::bspec::current(s, "bim_build") {
        let differ = super::propfill::as_built_differences(s.doc()?, &sp.mep.panel_schedules);
        if !differ.is_empty() {
            job.add_finding(
                StageName::BimBuild,
                "Breakers as built differ from the panel schedule",
                &differ.join("; "),
                3,
                vec!["Keep the as-built breakers on the record: the schedule and any submittal behind it no longer say what is in the panel".into()],
                None,
                false,
            );
        }
    }
    match s.execute("bim.coderules", &json!({})) {
        Ok(v) => {
            let line = format!(
                "  code rules: {} receptacles; tamper-resistant {} (TR stated in the documents for {}); GFCI by circuit {}; receptacle circuits in GFCI places on breakers that aren't: {}",
                v.get("receptacles").and_then(Value::as_u64).unwrap_or(0),
                v.get("tamper_resistant").and_then(Value::as_u64).unwrap_or(0),
                v.pointer("/tr_documented/stated").and_then(Value::as_u64).unwrap_or(0),
                v.get("gfci").map(Value::to_string).unwrap_or_default(),
                gfci_places(&v).join("; ")
            );
            report_progress(s, json!({"step": "code rules"}), &line);
            s.echo(line);
            let places = gfci_places(&v);
            if !places.is_empty() {
                // Its cost: a GFCI receptacle for a standard one on each.
                let n = places.len() as f64;
                let change = s
                    .execute(
                        "estimate.change",
                        &json!({"lines": [{"item": "GFCI receptacle", "qty": n}, {"item": "Duplex receptacle", "qty": -n}], "why": "GFCI places"}),
                    )
                    .ok();
                let cost = change.as_ref().map_or_else(String::new, |c| {
                    format!(
                        " (change: ${:.2} material, {:.2} labor hours)",
                        c.pointer("/totals/material").and_then(Value::as_f64).unwrap_or(0.0),
                        c.pointer("/totals/labor_hours").and_then(Value::as_f64).unwrap_or(0.0)
                    )
                });
                // Corrected for the field (Q6216): each circuit whose first receptacle the model
                // holds gets it as a GFCI device, the drawings' standard type kept beside it.
                let fixed =
                    v.get("gfci_circuits").and_then(Value::as_array).map_or(0, |a| a.iter().filter(|c| c["corrected"] == json!(true)).count());
                job.add_conflict(
                    StageName::BimBuild,
                    &format!(
                        "{} receptacle circuits in places needing GFCI have breakers that aren't GFCI: {fixed} built with a GFCI receptacle first: {}{cost}",
                        places.len(),
                        places.join("; ")
                    ),
                    "a receptacle in an elevator pit, car or hoistway, on a roof, outdoors, in a garage, bathroom or laundry needs GFCI (NEC 620.6, 210.8); the breaker isn't, so the first receptacle on the circuit is a GFCI device (its drawn type kept as the design value); a circuit with no receptacle in the model stays open",
                    3,
                    vec!["Check the GFCI receptacles, or confirm the breaker is GFCI".into()],
                    places.len(),
                    fixed,
                );
            }
            let undecided = v.pointer("/gfci/undecided").and_then(Value::as_u64).unwrap_or(0);
            if undecided > 0 {
                job.add_finding(
                    StageName::BimBuild,
                    &format!("{undecided} GFCI receptacles are undecided: their breaker's type isn't in the panel schedule, or which is first on the circuit isn't known"),
                    "GFCI is judged per circuit: a receptacle under a GFCI breaker is standard; else the first on the circuit is the GFCI",
                    2,
                    vec!["Give the panel schedules' breaker types, or mark which receptacle is first on each circuit".into()],
                    None,
                    false,
                );
            }
            result["code_rules"] = v;
        }
        Err(e) => result["code_rules_error"] = json!(e.to_string()),
    }
    bim_step(s, job, "code rules", t);
    Ok(())
}

fn step_product_data(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The specifications' product data (and the submittals' as applied) onto the elements.
    let t = web_time::Instant::now();
    products_step(s, job, result);
    // A bath or shower unit's apron and own walls are read with its products (Q6850): the
    // specialties laid again so its walls stand with it.
    if result["plumbing_products"]["unit_shells"]["with_walls"].as_u64().unwrap_or(0) > 0 {
        match s.execute("bim.atoms.build", &json!({"trades": ["specialties"]})) {
            Ok(r) => {
                progress_line(&format!("  tubs' and showers' own walls and curtain sets laid with their products: {}", r["checks"]["fixture_parts"]))
            }
            Err(e) => progress_line(&format!("  tubs' and showers' own walls not laid: {e}")),
        }
    }
    bim_step(s, job, "product data", t);
    Ok(())
}

fn step_lighting(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx, pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The light fixture schedule on each luminaire, and the lighting documents checked against
    // each other (plans, schedule, submittal).
    let t = web_time::Instant::now();
    if let Err(e) = lighting_step(s, job, &pages, result) {
        result["lighting_error"] = json!(e.to_string());
    }
    bim_step(s, job, "lighting", t);
    Ok(())
}

fn step_devices_on_wall_faces(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    pages: Kept<Vec<(String, cadaddy_doc::Drawing)>>,
) -> Result<()> {
    let BuildCtx { result, late_moved, .. } = cx;
    // The electrical sheets were read for the gear, keynotes, dampers, site work, underground
    // and lighting: none of the steps after reads them.
    drop(pages);
    // Door hardware devices (card readers, door contacts, door holders) on their door's latch
    // side below the head, the drawn spot kept on each (Q6605), before they are set on their faces.
    *late_moved = 0usize;
    if let Ok((sp, true)) = super::bspec::current(s, "bim_build") {
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        let sd = super::doorside::side(s.doc_mut()?, upf, true);
        if sd.checked > 0 {
            progress_line(&format!(
                "  door hardware devices: {} looked at, {} moved to their door's latch side {:?}, {} brought below the head, {} already there; left as drawn: {} no door near, {} two doors as near, {} on a pair of doors",
                sd.checked, sd.moved, sd.by_kind, sd.lowered, sd.right_side, sd.no_door, sd.ambiguous, sd.pair
            ));
        }
        *late_moved = sd.moved + sd.lowered;
        if *late_moved > 0 {
            s.touch();
        }
        result["door_side"] = sd.report();
    }
    // Each wall device placed relative to its named wall face (Q6174 walllayout).
    let t_layout = web_time::Instant::now();
    match super::walllayout::rehost(s, 0.0, None) {
        Ok(v) => {
            progress_line(&format!(
                "  wall faces named: {}; wall devices on a named face: {} of {} (offsets documented {}, from the plan {})",
                v["faces"],
                v["devices"]["on_face"],
                v["devices"]["wall"],
                v["offsets"]["documented"].as_u64().unwrap_or(0),
                v["offsets"]["measured"].as_u64().unwrap_or(0)
            ));
            let dd = &v["drawn_dimensions"];
            progress_line(&format!(
                "  drawn dimensions: {} read, {} placed on the model; {} devices' offsets documented by them, {} conflicts for review ({} devices moved to their dimensioned spot)",
                dd["read"].as_u64().unwrap_or(0),
                dd["placed"].as_u64().unwrap_or(0),
                dd["devices_documented"].as_u64().unwrap_or(0),
                dd["conflicts"].as_u64().unwrap_or(0),
                dd["moved_to_drawn"].as_u64().unwrap_or(0)
            ));
            *late_moved += dd["moved_to_drawn"].as_u64().map_or(0, |n| usize::try_from(n).unwrap_or(0));
            result["layout"] = v;
        }
        Err(e) => result["layout_error"] = json!(e.to_string()),
    }
    bim_step(s, job, "devices placed on their wall faces", t_layout);
    Ok(())
}

fn step_outside_floors(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Nothing outside the building unsaid: every element outside its level's footprint flagged and
    // listed with why.
    let t = web_time::Instant::now();
    misplaced_step(s, job, result);
    bim_step(s, job, "elements outside the floors flagged", t);
    Ok(())
}

fn step_conduit_routes_final(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, ceiling_moved, reseated, in_reach, late_moved, .. } = cx;
    // The devices set in their walls again: the circuits routed again to where they stand now
    // (their boxes and drops with them, else left where the merged wall was), once the model's
    // devices are final; then what the routing found (once, after the last reroute).
    let t = web_time::Instant::now();
    // Devices moved since the build (set in their walls again, up to their ceilings, to their RCP
    // spots, a keynote's ceiling box raised): their boxes and drops are cut again where they are.
    let raised = result["keynotes_ceiling_boxes_raised"].as_u64().map_or(0, |n| usize::try_from(n).unwrap_or(0));
    match super::conduitroute::follow_reseated(s, *reseated + *ceiling_moved + raised + *in_reach + *late_moved) {
        Some(Ok(v)) => {
            progress_line(&format!("  conduit rerouted to the reseated devices: {v}"));
            // The GFCI decisions follow the circuits as now wired (Q6551): load side only where
            // the new route still passes a GFCI receptacle upstream.
            match s.execute("bim.coderules", &json!({})) {
                Ok(c) => {
                    let n = c.get("elements").and_then(Value::as_u64).unwrap_or(0);
                    progress_line(&format!(
                        "  code rules again on the final routes: {n} receptacles changed; GFCI by circuit {}",
                        c.get("gfci").map(Value::to_string).unwrap_or_default()
                    ));
                    // A receptacle whose decision changed takes its product again (GFCI or standard).
                    let specs = job_specs(job);
                    if n > 0
                        && !(specs.is_empty() && job.submittals.is_empty())
                        && let Err(e) = s.execute("bim.products", &json!({"specs": specs, "sheets": spec_sheet_pages(job)}))
                    {
                        result["products_final_error"] = json!(e.to_string());
                    }
                }
                Err(e) => result["coderules_final_error"] = json!(e.to_string()),
            }
        }
        Some(Err(e)) => result["conduit_reroute_error"] = json!(e.to_string()),
        None => {}
    }
    route_report_step(s, job, result);
    bim_step(s, job, "conduit routes final", t);
    Ok(())
}

fn step_breakers(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Each panel-schedule row a breaker inside its panel, linked to the circuits and devices as
    // they stand now (Q6166); the plans and the schedules that don't meet are review items.
    let t = web_time::Instant::now();
    match s.execute("bim.breakers", &json!({"limit": 20})) {
        Ok(v) => {
            let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
            let by_kind = v.get("mismatches_by_kind").map(Value::to_string).unwrap_or_default();
            progress_line(&format!(
                "  breakers: {} and {} spares in {} panels, {} spaces; devices on them {} (not linked {}); plans vs schedules: {} {by_kind}",
                n("breakers"),
                n("spares"),
                n("panels_total"),
                n("spaces"),
                n("devices_linked"),
                n("devices_unlinked"),
                n("mismatches_total")
            ));
            if n("mismatches_total") > 0 {
                let first: Vec<String> =
                    v["mismatches"].as_array().into_iter().flatten().take(5).filter_map(|m| m["title"].as_str().map(str::to_string)).collect();
                job.add_finding(
                    StageName::BimBuild,
                    &format!("{} circuits on the plans and rows of the panel schedules don't meet", n("mismatches_total")),
                    &first.join("; "),
                    2,
                    vec!["review.list {kind: \"conflict\"} lists them; the schedule or the plans settle each".into()],
                    None,
                    false,
                );
            }
            // Circuit labels naming a panel the documents don't have (Q6319): never panels.
            let unknown: Vec<&str> = v["unknown_panels"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            if !unknown.is_empty() {
                let shown: Vec<&str> = unknown.iter().copied().take(12).collect();
                job.add_finding(
                    StageName::BimBuild,
                    &format!("Circuit labels name {} panel(s) no panel schedule, one-line or riser has: {}", unknown.len(), shown.join(", ")),
                    &format!(
                        "no panel is made for them; their devices are fed from no panel (each label kept as printed, the design value beside) and each is a review item ({})",
                        super::breakers::rules().panel_rule
                    ),
                    2,
                    vec!["review.list {kind: \"conflict\"} lists them: a mark misread as a circuit, or a panel the documents leave out (RFI)".into()],
                    None,
                    false,
                );
            }
            let mut compact = v.clone();
            if let Some(o) = compact.as_object_mut() {
                o.remove("panels");
            }
            result["breakers"] = compact;
        }
        Err(e) => result["breakers_error"] = json!(e.to_string()),
    }
    bim_step(s, job, "breakers", t);
    Ok(())
}

fn step_value_engineering(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The wiring-method alternatives the code and the spec allow, priced from the final routes
    // (after the last reroute: the scenarios replace the pieces as they stand).
    let t = web_time::Instant::now();
    if let Err(e) = value_step(s, job, result) {
        result["value_engineering_error"] = json!(e.to_string());
    }
    bim_step(s, job, "value engineering", t);
    Ok(())
}

fn step_load_calculation(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The load calculation from the model, checked against the documents.
    let t = web_time::Instant::now();
    if let Err(e) = load_step(s, job, result) {
        result["load_calc_error"] = json!(e.to_string());
    }
    bim_step(s, job, "load calculation", t);
    Ok(())
}

fn step_print_inventory(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, built_count, .. } = cx;
    // Check for warnings.
    if let Some(warnings) = result.get("warnings").and_then(Value::as_array) {
        for w in warnings.iter().take(MAX_QUESTIONS_PER_STAGE) {
            let msg = w.get("message").and_then(Value::as_str).or_else(|| w.as_str()).unwrap_or("Build warning");
            let qid = job.next_qid(StageName::BimBuild);
            let q = Question {
                id: qid,
                stage: StageName::BimBuild,
                question: format!("BIM build warning: {msg} — accept?"),
                why: "Build produced a warning that may indicate an issue".into(),
                choices: vec!["Accept".into(), "Investigate".into()],
                evidence: Some(QuestionEvidence {
                    crop_png_path: None,
                    sheet: None,
                    at: None,
                    values: Some(w.clone()),
                    handles: Vec::new(),
                    tiled_crops: None,
                    leftovers: Vec::new(),
                }),
                default: Some("Accept".into()),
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
    }

    // MUST 1: Check if build produced 0 elements.
    *built_count = result.get("counts").and_then(Value::as_object).map_or(0, |c| c.len());
    if *built_count == 0 {
        job.add_finding(
            StageName::BimBuild,
            "BIM build produced 0 elements",
            "The build returned no geometry; the building spec may be empty or incorrect",
            5,
            vec!["Review the building spec".into(), "Check that rooms and levels were found".into()],
            None,
            false,
        );
    }

    // Plausibility check.
    if let Some(counts) = result.get("counts").and_then(Value::as_object) {
        for (key, val) in counts {
            if let Some(n) = val.as_f64()
                && n > 100_000.0
            {
                let qid = job.next_qid(StageName::BimBuild);
                let q = Question {
                    id: qid,
                    stage: StageName::BimBuild,
                    question: format!("{key}: {n:.0} is unusually high — accept, or re-run detection?"),
                    why: format!("{key} count exceeds plausible range"),
                    choices: vec!["Accept".into(), "Re-run detection".into()],
                    evidence: Some(QuestionEvidence {
                        crop_png_path: None,
                        sheet: None,
                        at: None,
                        values: Some(json!({key: n})),
                        handles: Vec::new(),
                        tiled_crops: None,
                        leftovers: Vec::new(),
                    }),
                    default: None,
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
        }
    }

    // Q5278: persist devices detected by the Devices stage into sp.tags, AFTER bspec.draft
    // stored the spec (which would overwrite earlier tag inserts). Only when the stage placed no
    // devices of its own (`job.devices`, put in the model above): counting both doubled them.
    if job.devices.is_empty()
        && let Some(dev_stage) = job.stage(StageName::Devices)
        && let Some(devices) = dev_stage.result.as_ref().and_then(|r| r.get("devices"))
        && let Some(items) = devices.get("items").and_then(Value::as_array)
    {
        let level_name = super::bspec::current(s, "guided").ok().and_then(|(sp, _)| sp.levels.first().map(|l| l.name.clone())).unwrap_or_default();
        let mut new_tags = Vec::new();
        for item in items.iter().take(50_000) {
            let tag = item.get("tag").and_then(Value::as_str).unwrap_or("unknown");
            let count = item.get("count").and_then(Value::as_u64).unwrap_or(0);
            for i in 0..count {
                let id = format!("device:{tag}:{i}");
                let kind =
                    if tag.to_ascii_lowercase().contains("light") || tag.to_ascii_lowercase().contains("lum") { "luminaire" } else { "receptacle" };
                new_tags.push(cadaddy_walk3d::tags::ElementTag {
                    id,
                    kind: kind.into(),
                    level: level_name.clone(),
                    at_ft: [0.0, 0.0],
                    fields: {
                        let mut f = std::collections::BTreeMap::new();
                        f.insert("device_type".into(), cadaddy_walk3d::tags::Field { value: tag.to_string(), source: "plan".into() });
                        f
                    },
                    ..Default::default()
                });
            }
        }
        if !new_tags.is_empty()
            && let Ok((mut sp, _)) = super::bspec::current(s, "guided")
        {
            sp.tags.extend(new_tags);
            if let Ok(spec_val) = serde_json::to_value(&sp) {
                let _ = s.execute("bspec.set", &json!({"replace": true, "spec": spec_val}));
            }
        }
    }

    // The levels the user named or confirmed keep their answers in the new model.
    let level_changes = apply_level_answers(s, job);
    if !level_changes.is_empty()
        && let Some(o) = result.as_object_mut()
    {
        o.insert("level_answers".into(), json!(level_changes));
    }

    // Every mark on the sheets read, and what became of it.
    let t = web_time::Instant::now();
    inventory_step(s, job, result);
    bim_step(s, job, "print inventory", t);
    Ok(())
}

fn step_object_forms(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Every kind's object form, and how much of each the model knows (Q6173).
    let t = web_time::Instant::now();
    forms_step(s, result);
    bim_step(s, job, "object forms", t);
    Ok(())
}

fn step_buildings(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, built_count, .. } = cx;
    job.audit("stage_run", "pipeline", None, Some(StageName::BimBuild), Some(json!({"built_count": built_count})));
    // One set of plans for several buildings (Q6292): each building gets the model, after every
    // step that adds to it, so the copies hold all of it.
    let t = web_time::Instant::now();
    if let Err(e) = buildings_step(s, job, result) {
        result["buildings_error"] = json!(e.to_string());
    }
    bim_step(s, job, "buildings", t);
    Ok(())
}

fn step_provenance(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, sp_now, .. } = cx;
    // The counts are the model's as the stage ends (B4-022: tag identity merges a wall or door
    // read off several sheets into one after the build; the summary kept the build's 2,977
    // walls of 2,848).
    // Every element the stage made after the build (documented objects, gear, breakers…) says
    // what it is by the documents too, and what is connected per trade (Q6216).
    let t = web_time::Instant::now();
    let stamped = super::provenance::stamp(s.doc_mut()?);
    result["provenance"] = stamped.to_json();
    *sp_now = super::bspec::current(s, "bim_build").ok().map(|x| x.0);
    let connected = super::fillin::connections(s.doc()?, sp_now.as_ref());
    progress_line(&format!("  provenance: {}; connected: {connected}", result["provenance"]));
    result["connections"] = connected;
    result["conflicts"] = job.conflicts();
    bim_step(s, job, "provenance", t);
    Ok(())
}

fn step_requirements(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Every object completed by its requirements, or carrying the open one as an RFI (Q6619).
    let t = web_time::Instant::now();
    requirements_step(s, job, result);
    bim_step(s, job, "requirements", t);
    Ok(())
}

fn step_cross_documents(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The documents checked against each other (Q6648): each conflict an RFI with its correction.
    let t = web_time::Instant::now();
    documents_step(s, job, result);
    bim_step(s, job, "documents against each other", t);
    Ok(())
}

fn step_wall_plausibility(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, sp_now, .. } = cx;
    super::bspec::recount_built(s.doc()?, result);
    progress_line(&format!("  the model as built: {} walls, {} doors, {} windows", result["walls"], result["doors"], result["windows"]));
    // Every door schedule row is one door (Q6874): the rows the documents gave against the
    // doors built, the missing ones never dropped silently.
    if let Some(sp) = sp_now.as_ref() {
        let built: Vec<Option<String>> =
            s.doc()?.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("door")).map(|e| door_mark(e)).collect();
        let tally = door_schedule_tally(&sp.schedule.rows, &sp.schedule.tags, &built);
        progress_line(&format!("  {}", tally.line()));
        result["doorSchedule"] = tally.to_json();
        // A drawn door the schedule has no row for, where a schedule was read: unsure (a door
        // the schedule left out, or a cabinet's or equipment's leaf), asked, never priced as a
        // scheduled door without a look.
        if tally.rows > 0 && tally.unscheduled > 0 {
            job.add_finding(
                StageName::BimBuild,
                &format!(
                    "{} built door(s) no door schedule row names: {}",
                    tally.unscheduled,
                    tally.unscheduled_list.iter().take(MAX_DOOR_ROWS_LISTED).cloned().collect::<Vec<_>>().join(", ")
                ),
                "Every row of the door schedule is one door; a drawn door with no tag and no row of its size is unsure: a door the schedule leaves out, or a cabinet's, counter's or equipment's leaf. It is built as drawn and kept for review.",
                2,
                vec!["Check the door on the plan: give it a schedule row (its mark) or remove it if it is no door".into()],
                None,
                false,
            );
        }
    }
    // A level whose walls total a few feet inside a few square feet is a plan at the wrong
    // scale, not a building (Q6360): a high finding, always asked before the takeoff.
    let t = web_time::Instant::now();
    short_walls_check(s, job, result)?;
    // A storey with more walls than it can hold is reading casework, equipment or repeated
    // linework as walls (Q6583): a high finding, always asked before the takeoff prices them.
    overbuilt_walls_check(s, job, result)?;
    // A storey whose rooms cover far less than its floor: rooms built to their casework, or left
    // out (Q6487).
    under_roomed_check(s, job, result)?;
    // Every room on its storey's floor, and each storey's floor beside the area its code sheet
    // prints (Q6879).
    floor_check(s, job, result)?;
    bim_step(s, job, "wall plausibility", t);
    Ok(())
}

/// A built door's mark: its door schedule mark, else its number.
fn door_mark(e: &cadaddy_doc::Entity) -> Option<String> {
    super::bimlook::made_tag(e, "mark")
        .map(str::to_string)
        .or_else(|| cadaddy_doc::props::read(&e.common.xdata).get("number").map(cadaddy_doc::props::Prop::text))
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
}

/// Door schedule rows listed in a report, at most.
const MAX_DOOR_ROWS_LISTED: usize = 60;

/// The door schedule against the model (Q6874): its rows (one door each, a pair one opening),
/// those a built door carries the mark of, the missing ones (whether the plans tag them), and
/// the built doors no row names.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DoorTally {
    pub rows: usize,
    pub built: usize,
    /// Each missing row's mark, and whether a plan prints its tag.
    pub missing: Vec<(String, bool)>,
    /// Built doors whose mark no row has, or with no mark at all; and their marks (`unnumbered`
    /// for none).
    pub unscheduled: usize,
    pub unscheduled_list: Vec<String>,
}

impl DoorTally {
    pub(crate) fn line(&self) -> String {
        if self.rows == 0 {
            return format!("door schedule rows: 0 (no door schedule read), built doors no row names: {}", self.unscheduled);
        }
        let missing: Vec<String> = self
            .missing
            .iter()
            .take(MAX_DOOR_ROWS_LISTED)
            .map(|(m, tagged)| if *tagged { m.clone() } else { format!("{m} (no tag on the plans)") })
            .collect();
        format!(
            "door schedule rows: {}, built {}, missing [{}]; built doors no row names: {}",
            self.rows,
            self.built,
            missing.join(", "),
            self.unscheduled
        )
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "rows": self.rows,
            "built": self.built,
            "missing": self.missing.iter().take(MAX_DOOR_ROWS_LISTED).map(|(m, tagged)| json!({"mark": m, "tagged": tagged})).collect::<Vec<_>>(),
            "missing_count": self.missing.len(),
            "unscheduled": self.unscheduled,
        })
    }
}

/// [`DoorTally`] of the spec's schedule `rows` and `tags` against the marks of the doors built
/// (`None`: a door with no mark or number).
pub(crate) fn door_schedule_tally(rows: &[cadaddy_walk3d::ScheduleRow], tags: &[cadaddy_walk3d::OpeningTag], built: &[Option<String>]) -> DoorTally {
    let key = |m: &str| m.trim().to_ascii_uppercase();
    let mut marks: Vec<String> = Vec::new();
    for r in rows.iter().filter(|r| r.kind == cadaddy_walk3d::FamilyKind::Door) {
        let m = r.mark.trim().to_string();
        if !m.is_empty() && !marks.iter().any(|x| key(x) == key(&m)) {
            marks.push(m);
        }
    }
    let built_keys: BTreeSet<String> = built.iter().flatten().map(|m| key(m)).collect();
    let row_keys: BTreeSet<String> = marks.iter().map(|m| key(m)).collect();
    let tagged: BTreeSet<String> = tags.iter().map(|t| key(&t.mark)).collect();
    let missing: Vec<(String, bool)> =
        marks.iter().filter(|m| !built_keys.contains(&key(m))).map(|m| (m.clone(), tagged.contains(&key(m)))).collect();
    let unscheduled_list: Vec<String> = built
        .iter()
        .filter(|m| m.as_ref().is_none_or(|m| !row_keys.contains(&key(m))))
        .map(|m| m.as_ref().map_or_else(|| "unnumbered".to_string(), |m| m.trim().to_string()))
        .collect();
    DoorTally { rows: marks.len(), built: marks.len() - missing.len(), missing, unscheduled: unscheduled_list.len(), unscheduled_list }
}

/// The storeys whose built rooms cover far less than their floor
/// ([`super::wallcheck::under_roomed_levels`]): each a finding, with the numbers.
pub(super) fn under_roomed_check(s: &Session, job: &mut GuidedJob, result: &mut Value) -> Result<()> {
    use super::wallcheck as wc;
    let d = s.doc()?;
    let upf = super::elemprops::units_per_foot(d);
    let rooms: Vec<(String, f64)> = super::bspec::room_elements(d).into_iter().map(|r| (r.level, r.area_sf)).collect();
    let floors = built_floors(d, &super::bimwork::elements(d));
    let mut said = Vec::new();
    for u in wc::under_roomed_levels(&rooms, &floors, upf).iter().take(MAX_QUESTIONS_PER_STAGE) {
        let what = format!(
            "{}: its rooms cover {:.0} sq ft of its {:.0} sq ft floor ({:.0}%)",
            u.level,
            u.rooms_sq_ft,
            u.floor_sq_ft,
            100.0 * u.rooms_sq_ft / u.floor_sq_ft
        );
        progress_line(&format!("  rooms far short of their floor: {what}"));
        job.add_finding(
            StageName::BimBuild,
            &format!("Rooms far short of the floor: {what}"),
            "A building's rooms are most of its floor (rules data wallcheck.json min_room_share): rooms this much smaller were traced to casework or equipment read as walls, or rooms on the plan were not built",
            3,
            vec!["Check the level's walls (wallgen.plan) and room tags (rooms.list)".into()],
            None,
            false,
        );
        said.push(json!({"level": u.level, "rooms_sq_ft": u.rooms_sq_ft.round(), "floor_sq_ft": u.floor_sq_ft.round()}));
    }
    if !said.is_empty() {
        result["levels_under_roomed"] = json!(said);
    }
    // A room traced far off the area its plan prints in it: its walls read or closed wrong (or
    // the figure is), one finding with each room's two figures (Q6708).
    let rooms: Vec<(String, String, f64, Option<f64>)> = super::bspec::room_elements(d)
        .into_iter()
        .map(|r| {
            let label = r.number.as_deref().map_or_else(|| r.name.clone(), |n| format!("{} {n}", r.name));
            (r.level, label, r.area_sf, r.printed_sf)
        })
        .collect();
    let off = wc::off_printed_area(&rooms);
    if !off.is_empty() {
        let each: Vec<String> = off
            .iter()
            .take(MAX_QUESTIONS_PER_STAGE)
            .map(|o| format!("{} {}: traced {:.0} sq ft, printed {:.0} sq ft", o.level, o.room, o.traced_sq_ft, o.printed_sq_ft))
            .collect();
        progress_line(&format!("  rooms off their printed area: {}", each.join("; ")));
        job.add_finding(
            StageName::BimBuild,
            &format!("{} room(s) traced more than {:.0}% off the area printed in them", off.len(), 100.0 * wc::rules().printed_area_gap),
            &format!(
                "A room's traced floor should match the area its plan prints in it (rules data wallcheck.json printed_area_gap): its walls were read or closed wrong, or the printed figure is; each room keeps both figures (area_sf, printed_area_sf): {}",
                each.join("; ")
            ),
            3,
            vec!["Check each room's walls and openings against the plan (rooms.list, wallgen.plan)".into()],
            None,
            false,
        );
        result["rooms_off_printed_area"] = json!(
            off.iter()
                .take(MAX_QUESTIONS_PER_STAGE)
                .map(|o| json!({"level": o.level, "room": o.room, "traced_sq_ft": o.traced_sq_ft.round(), "printed_sq_ft": o.printed_sq_ft.round()}))
                .collect::<Vec<_>>()
        );
    }
    Ok(())
}

/// Each storey's floor against its rooms and the area its documents print (Q6879): the rooms with
/// no floor under most of them ([`super::floorcheck::off_floor`]) a finding, each level's floor
/// area beside the cover or code sheet's figure ([`super::floorcheck::printed_level_areas`]).
pub(super) fn floor_check(s: &Session, job: &mut GuidedJob, result: &mut Value) -> Result<()> {
    use super::floorcheck as fc;
    let d = s.doc()?;
    let upf = super::elemprops::units_per_foot(d);
    if !(upf.is_finite() && upf > 0.0) {
        return Ok(());
    }
    // Each level's floor: its area and its up-facing triangles in plan.
    let mut floors: std::collections::BTreeMap<String, (f64, Vec<[cadaddy_geom::Vec2; 3]>)> = std::collections::BTreeMap::new();
    for e in super::bimwork::elements(d).iter().filter(|e| e.category == "floor") {
        let Some(x) = d.entity(e.handle) else { continue };
        let cadaddy_doc::EntityKind::Mesh(m) = &x.kind else { continue };
        let entry = floors.entry(e.level.clone()).or_default();
        // An outdoor room's slab of its own is under its room, not the storey's floor.
        if !x.common.xdata.iter().any(|t| t.code == 1000 && t.value.starts_with("outdoor:")) {
            entry.0 += super::bimlook::plan_area(m) / (upf * upf);
        }
        for t in m.triangles().into_iter().take(400_000) {
            let n = (t[1] - t[0]).cross(t[2] - t[0]);
            if n.is_finite() && n.len() > 0.0 && n.z / n.len() > 0.7 {
                entry.1.push([t[0].xy(), t[1].xy(), t[2].xy()]);
            }
        }
    }
    if floors.is_empty() {
        return Ok(());
    }
    // The rooms off their floor.
    let mut off: Vec<String> = Vec::new();
    for r in super::bspec::room_elements(d) {
        let Some((_, tris)) = floors.get(&r.level) else { continue };
        if let Some(share) = fc::share_on_floor(&r.outline, tris, upf)
            && fc::off_floor(share)
        {
            let label = r.number.as_deref().map_or_else(|| r.name.clone(), |n| format!("{} {n}", r.name));
            off.push(format!("{} {label} ({:.0}% on the floor)", r.level, 100.0 * share));
        }
    }
    if !off.is_empty() {
        let each: Vec<String> = off.iter().take(MAX_QUESTIONS_PER_STAGE).cloned().collect();
        progress_line(&format!("  rooms not over their floor: {}", each.join("; ")));
        job.add_finding(
            StageName::BimBuild,
            &format!("{} room(s) with no floor under most of them", off.len()),
            &format!(
                "Every room of a storey stands on its floor: the floor's outline left these out (an outside wall the plan's linework leaves open, a room traced outdoors): {}",
                each.join("; ")
            ),
            3,
            vec!["Check the level's outside walls (wallgen.plan) and the room's outline (rooms.list)".into()],
            None,
            false,
        );
        result["rooms_off_floor"] = json!(each);
    }
    // Each storey's floor beside the area its documents print.
    let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = d
        .model
        .iter()
        .filter(|e| super::wallgen::made_as(e).is_none() && matches!(e.kind, cadaddy_doc::EntityKind::Text(_) | cadaddy_doc::EntityKind::MText(_)))
        .collect();
    let texts: Vec<(String, cadaddy_geom::Vec2, f64)> = super::perceive::texts(&ents).into_iter().map(|(_, t, at, h)| (t, at, h)).collect();
    let printed = fc::printed_level_areas(&texts);
    let mut each = Vec::new();
    let mut said = Vec::new();
    for (level, (sq_ft, _)) in &floors {
        let key = cadaddy_walk3d::levels::canonical_level(level).map(|(c, _)| c);
        let p = key.as_ref().and_then(|k| printed.iter().find(|p| p.level == *k));
        match p {
            Some(p) => {
                each.push(format!(
                    "{level} {sq_ft:.0} sq ft (printed {:.0} sq ft, {}: {:+.0}%)",
                    p.sq_ft,
                    p.label,
                    100.0 * (sq_ft - p.sq_ft) / p.sq_ft
                ));
                said.push(json!({"level": level, "floor_sq_ft": sq_ft.round(), "printed_sq_ft": p.sq_ft.round(), "printed_as": p.label}));
            }
            None => {
                each.push(format!("{level} {sq_ft:.0} sq ft"));
                said.push(json!({"level": level, "floor_sq_ft": sq_ft.round()}));
            }
        }
    }
    progress_line(&format!("  floors by level: {}", each.join("; ")));
    result["floors_by_level"] = json!(said);
    Ok(())
}

/// The model's floors as the wall plausibility rules weigh them: each its level, plan box and its
/// own plan area (a slab's top, not its box: Q6670).
pub(super) fn built_floors(d: &cadaddy_doc::Drawing, els: &[super::bimwork::El]) -> Vec<super::wallcheck::Floor> {
    els.iter()
        .filter(|e| e.category == "floor")
        .map(|e| {
            let area = match d.entity(e.handle).map(|x| &x.kind) {
                Some(cadaddy_doc::EntityKind::Mesh(m)) => super::bimlook::plan_area(m),
                _ => 0.0,
            };
            (e.level.clone(), [e.lo.x, e.lo.y, e.hi.x, e.hi.y], area)
        })
        .collect()
}

/// The storeys whose built walls total more than they can hold ([`super::wallcheck::overbuilt_levels`]):
/// each a high finding and an always-asked question before the takeoff, never priced on silently.
pub(super) fn overbuilt_walls_check(s: &Session, job: &mut GuidedJob, result: &mut Value) -> Result<()> {
    use super::wallcheck as wc;
    let d = s.doc()?;
    let upf = super::elemprops::units_per_foot(d);
    let els = super::bimwork::elements(d);
    let walls: Vec<(String, f64, wc::PlanBox)> = els
        .iter()
        .filter(|e| e.category == "wall")
        .map(|e| (e.level.clone(), (e.hi.x - e.lo.x).hypot(e.hi.y - e.lo.y), [e.lo.x, e.lo.y, e.hi.x, e.hi.y]))
        .collect();
    let floors = built_floors(d, &els);
    let over = wc::overbuilt_levels(&walls, &floors, upf);
    let side = wc::rules().min_room_side_ft;
    let mut said = Vec::new();
    for o in over.iter().take(MAX_QUESTIONS_PER_STAGE) {
        let sheet = job
            .sheet_regions
            .iter()
            .find(|r| {
                r.kind == "plan" && r.discipline.eq_ignore_ascii_case("A") && r.all_levels().iter().any(|l| level_key(l) == level_key(&o.level))
            })
            .map(|r| r.number.clone())
            .unwrap_or_default();
        let what = format!(
            "{} {}: its walls total {:.0} ft, where {:.0} sq ft inside {:.0} ft of outline holds at most {:.0} ft (all of it in {side} ft rooms)",
            wc::OVERBUILT_QUESTION,
            o.level,
            o.walls_ft,
            o.area_sq_ft,
            o.perimeter_ft,
            o.can_hold_ft
        );
        job.add_finding(
            StageName::BimBuild,
            &what,
            "More walls than the storey can hold are counters, equipment, service windows or repeated linework read as walls: the takeoff would price their board, tape and paint",
            4,
            vec![wc::RECHECK.into(), wc::KEEP.into()],
            None,
            false,
        );
        super::planscale::ask_always(
            job,
            StageName::BimBuild,
            format!("{what}: are they all walls?"),
            "Checked after the build against the rules data (wallcheck.json): the most walls a storey's outline and floor can hold".into(),
            &sheet,
            vec![wc::KEEP.into(), wc::RECHECK.into()],
            json!({"level": o.level, "walls_ft": o.walls_ft.round(), "can_hold_ft": o.can_hold_ft.round(), "perimeter_ft": o.perimeter_ft.round(), "area_sq_ft": o.area_sq_ft.round()}),
        );
        said.push(json!({"level": o.level, "walls_ft": o.walls_ft.round(), "can_hold_ft": o.can_hold_ft.round(), "sheet": sheet}));
    }
    if !said.is_empty() {
        result["levels_overbuilt"] = json!(said);
    }
    Ok(())
}

/// The levels whose built walls are too short to be a building ([`super::planscale::short_wall_levels`]):
/// each a high finding and an always-asked question for its floor plan's scale (or that it is
/// that small).
pub(super) fn short_walls_check(s: &Session, job: &mut GuidedJob, result: &mut Value) -> Result<()> {
    use super::planscale as ps;
    let d = s.doc()?;
    let upf = super::elemprops::units_per_foot(d);
    let walls: Vec<ps::BuiltWall> = super::bimwork::elements(d)
        .into_iter()
        .filter(|e| e.category == "wall")
        .map(|e| (e.level.clone(), (e.hi.x - e.lo.x).hypot(e.hi.y - e.lo.y), [e.lo.x, e.lo.y, e.hi.x, e.hi.y]))
        .collect();
    let short = ps::short_wall_levels(&walls, upf);
    let (min_ft, min_sq_ft) = (ps::rules().min_level_walls_ft, ps::rules().min_level_footprint_sq_ft);
    let printed = ps::printed_scale_choices(&job.sheet_scales);
    let mut said = Vec::new();
    for (level, ft) in short.iter().take(MAX_QUESTIONS_PER_STAGE) {
        let sheet = job
            .sheet_regions
            .iter()
            .find(|r| r.kind == "plan" && r.discipline.eq_ignore_ascii_case("A") && r.all_levels().iter().any(|l| level_key(l) == level_key(level)))
            .map(|r| r.number.clone())
            .unwrap_or_default();
        let what = format!(
            "{} {level}: its walls total {ft:.2} ft inside under {min_sq_ft} sq ft (under the {min_ft} ft of the smallest building)",
            ps::SMALL_LEVEL_QUESTION
        );
        job.add_finding(
            StageName::BimBuild,
            &what,
            "Walls that short are a plan built at the wrong scale (paper size, or a note misread), not a building: the takeoff would price a building a fraction of its size",
            4,
            vec!["Give the floor plan's scale as printed".into(), ps::KEEP.into()],
            None,
            false,
        );
        let mut choices = printed.clone();
        choices.push(ps::KEEP.into());
        let on = if sheet.is_empty() { "its floor plan".to_string() } else { sheet.clone() };
        ps::ask_always(
            job,
            StageName::BimBuild,
            format!("{what}: what scale is {on} drawn at?"),
            "Checked after the build against the rules data's smallest building: give the floor plan's scale as printed, or keep it if the building really is that small".into(),
            &sheet,
            choices,
            json!({"level": level, "walls_ft": (ft * 100.0).round() / 100.0, "min_walls_ft": min_ft, "printed_in_set": printed}),
        );
        said.push(json!({"level": level, "walls_ft": (ft * 100.0).round() / 100.0, "sheet": sheet}));
    }
    if !said.is_empty() {
        result["levels_too_small"] = json!(said);
    }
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
    if dv.kind.is_empty() { super::readers::device_kind(&dv.tag) } else { &dv.kind }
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
            format!("{sheet} for {}: {} {what}, {}-{} ft out", v["level"].as_str().unwrap_or("?"), v[what], v["nearest_ft"], v["farthest_ft"])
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
            json!({"sheet": sheet, "level": level, "elements": n, "parts": parts, "nearest_ft": (near * 10.0).round() / 10.0, "farthest_ft": (far_ft * 10.0).round() / 10.0})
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
                store.set("misplaced", cadaddy_doc::props::Prop::new(why.clone(), cadaddy_doc::props::Source::computed()));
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
    result["misplaced"] = json!({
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
        v.get("dimming").map(Value::to_string).unwrap_or_default()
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
            report_progress(s, json!({"step": "dimming", "mixed": dv.get("mixed")}), &line);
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
            result["dimming"] = dv;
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
        let kind = f.get("kind").and_then(Value::as_str).unwrap_or("");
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
        lines.push(cd::line(o, &objs, &rooms, rules, &es));
        let Some(mut rfi) = cd::to_rfi(o, &objs, &rooms, rules, &es, upf) else { continue };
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
            let p = cd::proposal(o, &objs, rule, upf).unwrap_or_default();
            let needs = rule.requires.join(", ");
            for &i in &o.architect {
                // (A device read off the architect's sheet is built already.)
                let (Some(x), Some(Some(_))) = (objs.get(i), origin.get(i)) else { continue };
                let mut notes = vec![
                    ("confidence".to_string(), "unsure".to_string()),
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
                    kind: build.kind.clone(),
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

/// Open groups the job's report lists, at most.
pub(super) const MAX_COORDINATION_LISTED: usize = 40;

/// The pipe and duct of `sp` (the step's spec, which it stores) through the dedicated space of
/// the gear `tags` names, laid out or moved after the build: offset past it
/// ([`super::gearspace::clear_built_of`]), the drawn route kept, their old pieces taken out and
/// the runs built again; the job's finding says so.
pub(super) fn gear_space_after_layout(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    tags: &BTreeSet<String>,
) -> Result<()> {
    if tags.is_empty() {
        return Ok(());
    }
    let c = super::gearspace::clear_built_of(s.doc()?, sp, Some(tags));
    if !c.changed.is_empty() {
        let olds: Vec<String> = c.changed.iter().map(|(_, b)| format!("{b}/")).collect();
        let d = s.doc_mut()?;
        let stale: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| super::bimlook::made_tag(e, "mepid").is_some_and(|id| olds.iter().any(|b| id.starts_with(b.as_str()))))
            .map(|e| e.handle)
            .collect();
        for h in &stale {
            d.model.remove(*h);
        }
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        let runs: Vec<cadaddy_walk3d::MepRun> = c.changed.iter().filter_map(|(i, _)| sp.mep.runs.get(*i).cloned()).collect();
        build_runs(s, sp, runs, &BTreeSet::new())?;
    }
    gear_space_finding(job, &c.json(), " (gear laid out or moved after the build)");
    Ok(())
}

/// The job's finding of what the build ran through electrical gear's dedicated space (its
/// `gearSpace` report, [`super::gearspace::Cleared::json`]): how many runs, how many offset.
/// A level's open holes (its `window_tags` row's `open_holes`, Q6435): the gaps in its outside
/// walls with no door or window drawn in them, built open. One finding a level, for review: a
/// window drawn where the build couldn't read it, or a real opening.
pub(super) fn open_hole_finding(job: &mut GuidedJob, level: &str, row: &Value) {
    let n = row["open_hole_count"].as_u64().unwrap_or(0);
    if n == 0 {
        return;
    }
    let listed: Vec<String> = row["open_holes"]
        .as_array()
        .into_iter()
        .flatten()
        .take(5)
        .map(|h| {
            format!(
                "{:.0},{:.0} to {:.0},{:.0}",
                h["from"][0].as_f64().unwrap_or(0.0),
                h["from"][1].as_f64().unwrap_or(0.0),
                h["to"][0].as_f64().unwrap_or(0.0),
                h["to"][1].as_f64().unwrap_or(0.0)
            )
        })
        .collect();
    job.add_finding(
        StageName::BimBuild,
        &format!("{n} gaps in outside walls on {level} are built as open holes"),
        &format!(
            "No door swing, glazing or window tag was found in these gaps in the outside walls, so each is built open, not closed silently: {}",
            listed.join("; ")
        ),
        2,
        vec!["Check each against the plans: a window or door drawn there the build could not read, or a real opening".into()],
        None,
        false,
    );
}

/// The build's window tags against its windows (`window_tags`, one row a level, Q6311): a tag no
/// window was built for is a finding a level, and the window types the plans tag that no window
/// schedule row gives one finding (their sizes are the plan's openings, their sill and head the
/// building's defaults).
pub(super) fn window_tag_findings(job: &mut GuidedJob, rows: &Value) {
    let Some(rows) = rows.as_array() else { return };
    let mut unscheduled: BTreeSet<String> = BTreeSet::new();
    for r in rows.iter().take(MAX_LEVELS_REPORTED) {
        let level = r["level"].as_str().unwrap_or("?");
        unscheduled.extend(r["marks_without_schedule_row"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
        open_hole_finding(job, level, r);
        let n = r["no_host_count"].as_u64().unwrap_or(0);
        if n == 0 {
            continue;
        }
        let listed: Vec<String> = r["no_host"]
            .as_array()
            .into_iter()
            .flatten()
            .take(5)
            .map(|t| {
                format!(
                    "{} at {:.0},{:.0} ({})",
                    t["mark"].as_str().unwrap_or("?"),
                    t["at"][0].as_f64().unwrap_or(0.0),
                    t["at"][1].as_f64().unwrap_or(0.0),
                    t["why"].as_str().unwrap_or("")
                )
            })
            .collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("{n} window tags on {level} have no window built"),
            &format!("Every window tag on a plan is a window in the outside wall that holds it; these found none: {}", listed.join("; ")),
            2,
            vec!["Check the tags against the plan's outside walls and the window schedule".into()],
            None,
            false,
        );
    }
    if !unscheduled.is_empty() {
        let marks: Vec<&str> = unscheduled.iter().map(String::as_str).take(20).collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("Window types {} have no window schedule row", marks.join(", ")),
            "The plans tag these window types but no window schedule read gives their size, sill or head: the windows take the plan's opening widths and the building's default sill and head, marked as defaults",
            2,
            vec!["Read the window types from the window schedule or legend (elevations), or ask the architect (RFI)".into()],
            None,
            false,
        );
    }
}

/// Most levels' window rows turned into findings.
pub(super) const MAX_LEVELS_REPORTED: usize = 200;

pub(super) fn gear_space_finding(job: &mut GuidedJob, g: &Value, when: &str) {
    let n = |k: &str| g[k].as_u64().map_or(0, |v| usize::try_from(v).unwrap_or(usize::MAX));
    let (found, corrected) = (n("found"), n("corrected"));
    if found == 0 {
        return;
    }
    let list = |k: &str| g[k].as_array().map(|a| a.iter().filter_map(Value::as_str).take(20).collect::<Vec<_>>().join("; ")).unwrap_or_default();
    let (moved, left) = (list("moved"), list("left"));
    progress_line(&format!(
        "  pipe and duct through gear's dedicated space{when}: {corrected} of {found} runs offset past the gear ({} ft longer, {} joined runs moved with them); left: {left}",
        g["extra_ft"], g["joined_moved"]
    ));
    let ru = super::gearspace::rules();
    job.add_conflict(
        StageName::BimBuild,
        &format!(
            "{found} pipe or duct runs drawn through electrical gear's dedicated space{when} ({}): {corrected} offset past the gear, the drawn route kept beside",
            ru.rule
        ),
        &format!(
            "{}. Offset: {}.{}",
            ru.basis,
            if moved.is_empty() { "none" } else { moved.as_str() },
            if left.is_empty() { String::new() } else { format!(" Still open: {left}") }
        ),
        2,
        vec!["Check each offset against the plans; a crossing left open needs the run moved off the gear".into()],
        found,
        corrected,
    );
}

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

pub(super) fn few_openings_findings(job: &mut GuidedJob, built: &Value) {
    let Some(levels) = built.get("openings_by_level").and_then(Value::as_array) else { return };
    let unidentified = job
        .sheets
        .as_ref()
        .and_then(|v| v.get("sheets"))
        .and_then(Value::as_array)
        .map_or(0, |a| a.iter().filter(|sh| sh.get("type").or_else(|| sh.get("sheet_type")).and_then(Value::as_str) == Some("unknown")).count());
    let mut found: Vec<(String, u64, u64, u64, bool)> = Vec::new();
    for l in levels.iter().take(MAX_QUESTIONS_PER_STAGE) {
        let name = l.get("level").and_then(Value::as_str).unwrap_or("?").to_string();
        let n = |k: &str| l.get(k).and_then(Value::as_u64).unwrap_or(0);
        let (walls, doors, windows) = (n("walls"), n("doors"), n("windows"));
        if walls < FEW_OPENINGS_MIN_WALLS || (doors + windows).saturating_mul(WALLS_PER_OPENING) >= walls {
            continue;
        }
        let arch = job
            .sheet_regions
            .iter()
            .any(|r| r.kind == "plan" && r.not_built.is_empty() && r.discipline.eq_ignore_ascii_case("A") && same_level_name(&r.level, &name));
        found.push((name, walls, doors, windows, arch));
    }
    for (name, walls, doors, windows, arch) in found {
        let why = if arch {
            "Its architectural floor plan was read, but few door swings or window marks were found in its walls (swings drawn in a way the reader doesn't take, or openings shown only by tags)".to_string()
        } else {
            format!(
                "No architectural floor plan of this level was identified in the set, so its walls come from another plan (a trade plan's background or a framing plan) that draws few openings; {unidentified} page(s) of the set could not be identified (no readable sheet number or title) and may hold it"
            )
        };
        job.add_finding(
            StageName::BimBuild,
            &format!("{name}: {walls} walls but {doors} doors and {windows} windows"),
            &why,
            3,
            vec![
                "Check which plan the level was built from (bspec parts: levels)".into(),
                "Name the level's architectural floor plan (printset.classify, or answer its sheet's level)".into(),
                "Count the doors and windows on the plans against the model".into(),
            ],
            None,
            false,
        );
    }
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
