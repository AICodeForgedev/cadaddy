//! BIM build: the stage's driver (run_bim_build), its build context and its steps, one per progress line.

use super::*;
use cadaddy_mepfix::key;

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

pub(super) fn step_spec_drafted(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { levels, room_view_circuits, no_water_levels, fed_water, prev_trades, .. } = cx;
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
            spec_guesses(job, spec);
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
            spec_mep_and_openings(s, job)?;
            spec_rooms_and_regions(s, job)?;
            mep_onto_plans(s, job, cx)?;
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

pub(super) fn step_devices_placed(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<Kept<Vec<(String, cadaddy_doc::Drawing)>>> {
    let BuildCtx {
        sheet_views,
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
    let (found_schedule, schedule_pages, listed_now) = super::plumbing_fixtures::find_plumbing_schedule_added(s.doc()?, job);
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
    symbol_table_step(s, job, symbol_report, &legend_pages, &typical)?;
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
    plumbing_fixtures_from_schedule(
        s,
        job,
        schedule,
        &mut all_devices,
        &mut tags_by_mark,
        fixtures_read,
        schedule_read,
        sheet_views,
        &fixture_tag,
        &prefix_rows,
        schedule_pages,
    )?;
    // Each guest unit's own panel against the units the rooms stage read (Q6351).
    *unit_panels = Value::Null;
    // How the devices go onto the plans (set below when a registration places them).
    job.device_placement = None;
    devices_onto_plans(
        s,
        job,
        cx,
        all_devices,
        &typical,
        &legend_pages,
        &mut fixture_fits,
        &tags_by_mark,
        &rough_in,
        &fixture_tag,
        &prefix_rows,
        devices_clock,
    )?;

    // Use model.build directly — it returns walls/doors/rooms/levels counts.
    // (bim.build wraps model.build but constructs its own result without those counts.)
    // Q6029 MUST 3: pass a configurable time budget (default 20 min).
    bim_step(s, job, "devices placed", t);
    Ok(legend_pages)
}

pub(super) fn step_model_built(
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
    spec_before_model(s, job, placer, shells, loop_corners, circulation)?;
    // The branch circuits (their runs went in with the MEP parts): one tag each, for the takeoff;
    // not the typical-room views' (each room's own circuits are those). In the spec before the
    // build, so each piece of a run knows its circuit, panel and conductors (Q6157).
    *circuits = job.circuits.iter().filter(|c| !room_view_circuits.contains(&c.id)).cloned().collect();
    if !circuits.is_empty()
        && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
    {
        super::printcond::store_circuits(&mut sp, circuits);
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
    // The windows the exterior elevations draw (Q6929): the build places a scheduled window type
    // no plan places (above the plans' cut) where an elevation draws it.
    elevation_windows_step(s, job)?;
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
    route_methods_step(s, job, scope_docs);
    // The specifications' insulation schedules and hanger tables (Q6868): what the build lays
    // on every pipe and duct.
    crate::cmd::pipeaccess::job_step(s, &job_specs(job));
    // Flexible connectors at the units' duct joints (Q6938): what the documents call (a
    // mechanical sheet's detail or note, else the duct accessories section just read), then every
    // duct joint to a fan-driven unit gets its connector and the duct stops at it.
    duct_flex_step(s, job);
    // The documents' low-voltage pathways (Q6203): what the build routes each outlet's by.
    lv_pathways_step(s, job, scope_docs);
    documents_before_model(s, job, drain_slope)?;
    let inline_devices = inline_devices_step(s);
    *result = s.execute("model.build", &json!({"budget_s": budget_s, "echo": false}))?;
    result["inline_devices"] = inline_devices;
    result["scheduled_specialties"] = scheduled_specialties;
    result["unit_codes"] = unit_codes;
    few_openings_findings(job, result);
    result["scope"] = scope_summary;
    // Foreign pipe and duct out of electrical gear's dedicated space (NEC 110.26(E)(1)): what the
    // plans run through it the build offset past the gear's side as the field installs it, the
    // drawn route kept on the run beside the corrected one.
    gear_space_finding(job, &result["gearSpace"], "");
    window_tag_findings(job, &result["window_tags"]);
    window_types_short_finding(job, &result["window_types_short"]);
    bim_step(s, job, "model built", t);
    Ok(schedule_no_subs)
}

/// Flexible duct connectors (Q6938, a step of [`step_model_built`]): the documents' call, then a
/// connector at every duct joint to a fan-driven unit ([`super::ductflex`]); what is inferred, left
/// unbuilt or left to the documents are findings.
fn duct_flex_step(s: &mut Session, job: &mut GuidedJob) {
    use super::ductflex;
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return };
    let t = web_time::Instant::now();
    let mut call: Option<ductflex::Call> = None;
    let mut looked = 0usize;
    if let Ok(d) = s.doc() {
        // The details and schedules before the plans: a typical unit detail labels them.
        let mut refs: Vec<super::printmep::SheetRef> =
            job_sheet_refs(job).into_iter().filter(|x| ductflex::sheet_discipline(&x.discipline)).collect();
        refs.sort_by_key(super::printmep::SheetRef::is_plan);
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for x in &refs {
            if seen.len() >= ductflex::rules().max_sheets.max(1) {
                break;
            }
            if !seen.insert(x.number.trim().to_ascii_uppercase()) {
                continue;
            }
            looked += 1;
            let whole = super::printmep::SheetRef { view: None, ..x.clone() };
            let sub = super::printmep::sheet_drawing(d, &whole);
            if let Some(c) = ductflex::sheet_call(&x.number, &cadaddy_mepfix::sheet_facts::texts(&sub)) {
                call = Some(c);
                break;
            }
        }
        if call.is_none() {
            call = crate::cmd::pipeaccess::DocRules::load(d).map(|doc| doc.flex_connectors).filter(|c| !c.trim().is_empty()).map(|c| {
                let (source, text) = c.split_once(": ").map_or(("specifications", c.as_str()), |(a, b)| (a, b));
                ductflex::Call { source: source.to_string(), text: text.to_string() }
            });
        }
    }
    ductflex::store_call(&mut sp, call.as_ref());
    let v = ductflex::connect(&mut sp);
    if let Ok(d) = s.doc_mut() {
        d.building_spec = Some(sp.to_json()).into();
    }
    progress_line(&format!("  flexible duct connectors ({looked} mechanical sheet(s) looked at, {:.1} s): {v}", t.elapsed().as_secs_f64()));
    let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
    let list = |k: &str| -> Vec<String> {
        v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
    };
    if n("inferred") > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("Flexible duct connectors inferred: {} of {} duct joint(s) to fan-driven units", n("inferred"), n("joints")),
            "No document read calls flexible connectors at the equipment's duct connections; the units the trade always isolates (air handlers, rooftop and outdoor-air units, supply, return and relief fans) get one at each duct joint, the duct's size, marked inferred with its basis",
            1,
            vec!["Check the typical equipment details and the duct accessories section for flexible connectors".into()],
            None,
            false,
        );
    }
    let silent = list("units_documents_silent");
    if !silent.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} fan-driven unit(s) joined to ducts with no flexible connector: the documents call none", silent.len()),
            &format!(
                "{}. The usual alternative is a flexible connector at each duct joint (to keep the fan's vibration out of the ductwork)",
                silent.join(", ")
            ),
            2,
            vec![
                "Confirm whether these units' duct connections take flexible connectors (typical unit details, the duct accessories section)".into(),
            ],
            None,
            false,
        );
    }
    let not_built = list("not_built");
    if !not_built.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} duct joint(s) to units left without a flexible connector", not_built.len()),
            &not_built.join("; "),
            2,
            vec!["Check where each duct meets its unit on the mechanical plans".into()],
            None,
            false,
        );
    }
}

/// The spec completed before the model is built: circulation and shells, the storeys stacked, the
/// plans' walls and the legend's wall types, the wall buildups and the walls' heights (a step of
/// [`step_model_built`]).
pub(super) fn spec_before_model(
    s: &mut Session,
    job: &mut GuidedJob,
    placer: &Option<SheetPlacer>,
    shells: &Option<Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>>,
    loop_corners: &[(String, cadaddy_geom::Vec2)],
    circulation: &mut Vec<cadaddy_walk3d::Circulation>,
) -> Result<()> {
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
        stack_storeys(s, job, sh, loop_corners)?;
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
    Ok(())
}

/// The slab level's drains under its floor, and the trades' documents read into the spec (kept from
/// a resumed job's earlier read, or read now), before the model is built (a step of
/// [`step_model_built`]).
/// The in-line devices (pumps, valves, strainers, backflow preventers, meters) set in their
/// pipes before the build (Q6967): centred on the pipe's axis, along it, at its height, the
/// drawn place kept beside the corrected one; one in no pipe reported.
pub(super) fn inline_devices_step(s: &mut Session) -> Value {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Value::Null };
    let rep = super::inline::host_all(&mut sp, None);
    if rep["on_pipe"].as_u64().unwrap_or(0) + rep["in_no_pipe"].as_u64().unwrap_or(0) == 0 {
        return rep;
    }
    progress_line(&format!("  in-line devices in their pipes: {} set ({} moved), {} in no pipe", rep["on_pipe"], rep["moved"], rep["in_no_pipe"]));
    match s.doc_mut() {
        Ok(d) => d.building_spec = Some(sp.to_json()).into(),
        Err(e) => return json!({"error": e.to_string()}),
    }
    rep
}

pub(super) fn documents_before_model(s: &mut Session, job: &mut GuidedJob, drain_slope: &mut Value) -> Result<()> {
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
    Ok(())
}

pub(super) fn step_circuits_and_model_rooms(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    schedule_no_subs: crate::Result<bool>,
) -> Result<()> {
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
    let furnishings = furnishings_summary(result);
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
        unit_panel_findings(job, unit_panels);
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
            db[key::MISPLACED]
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
    model_rooms_tidied(s, job, shells, result)?;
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
        super::printcond::store_circuits(&mut sp, circuits);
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

/// The built model's rooms tidied: numbered scraps dropped, rooms kept to the shell and numbered
/// by storey, the kept rooms traced, tags read against built, finishes stamped, unnumbered rooms
/// asked (a step of [`step_circuits_and_model_rooms`]).
pub(super) fn model_rooms_tidied(
    s: &mut Session,
    job: &mut GuidedJob,
    shells: &Option<Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>>,
    result: &mut Value,
) -> Result<()> {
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
    Ok(())
}

pub(super) fn step_room_volumes(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_panel_schedules(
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
            result["alternate_panels"] = json!({"scheduled": scheduled, "noted": noted.iter().map(|(t, (sh, note))| json!({key::PANEL: t, "sheet": sh, "note": note})).collect::<Vec<_>>()});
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

pub(super) fn step_electrical_gear(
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
    match equipment_keynotes(s, job, pages) {
        Ok(n) if n > 0 => {
            progress_line(&format!("  equipment keynotes saying the unit brings its own disconnect: {n}"));
            result["equipment_integral_disconnects"] = json!(n);
        }
        Ok(_) => {}
        Err(e) => result["equipment_keynotes_error"] = json!(e.to_string()),
    }
    if let Err(e) = gear_step(s, job, pages, placer.as_deref(), result) {
        result["gear_error"] = json!(e.to_string());
    }
    bim_step(s, job, "electrical gear", t);
    Ok(())
}

pub(super) fn step_rcp_lights(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_fire_alarm_panels(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { scope_docs, result, .. } = cx;
    // The fire alarm panels where the documents put them (proposed, in their rooms).
    let t = web_time::Instant::now();
    fa_panels_step(s, job, scope_docs, result);
    bim_step(s, job, "fire alarm panels", t);
    Ok(())
}

pub(super) fn step_keynotes(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>,
) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // What the electrical keynotes ask built (a BDA system's boxes and conduit).
    let t = web_time::Instant::now();
    if let Err(e) = keynote_step(s, job, pages, result) {
        result["keynotes_error"] = json!(e.to_string());
    }
    bim_step(s, job, "keynotes", t);
    Ok(())
}

pub(super) fn step_dampers(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx, pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>) -> Result<()> {
    let BuildCtx { placer, result, .. } = cx;
    // The dampers the mechanical plans tag, in their ducts, with their power and fire alarm
    // modules (Q6182).
    let t = web_time::Instant::now();
    if let Err(e) = dampers_step(s, job, pages, placer.as_deref(), result) {
        result["dampers_error"] = json!(e.to_string());
    }
    bim_step(s, job, "dampers", t);
    Ok(())
}

pub(super) fn step_fire_alarm_outputs(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>,
) -> Result<()> {
    let BuildCtx { placer, result, .. } = cx;
    site_then_documented_objects(s, job, pages, placer.as_deref(), result);
    // What the fire alarm's sequence calls for, completed where the drawings show no relay (Q6647).
    let t = web_time::Instant::now();
    if let Err(e) = fa_outputs_step(s, result) {
        result["fa_outputs_error"] = json!(e.to_string());
    }
    bim_step(s, job, "fire alarm outputs", t);
    Ok(())
}

pub(super) fn step_sprinkler_switches(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { fa_shop_inputs, result, .. } = cx;
    // The sprinkler valves' tamper and waterflow switches, each on its fire alarm input (Q6811).
    let t = web_time::Instant::now();
    if let Err(e) = fa_supervisory_step(s, job, fa_shop_inputs, result) {
        result["fa_supervisory_error"] = json!(e.to_string());
    }
    bim_step(s, job, "sprinkler supervisory switches", t);
    Ok(())
}

pub(super) fn step_feeder_routes(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_conduit_routes(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_underground(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>,
) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Buried work the set issues no plan for: its underground sheets generated.
    let t = web_time::Instant::now();
    if let Err(e) = underground_step(s, job, pages, result) {
        result["underground_error"] = json!(e.to_string());
    }
    bim_step(s, job, "underground", t);
    Ok(())
}

pub(super) fn step_finished_grade(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_properties_filled(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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
                        schedule_sheet,
                    );
                    progress_line(&format!("  plumbing fixtures typed by the schedule read off a picture, marked so: {n}"));
                }
                fixtureless_finding(job, &c, fixtures_read);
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
                    let furnishings = furnishings_summary(result);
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

pub(super) fn step_tag_identity(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    let t = web_time::Instant::now();
    identity_step(s, job, result);
    bim_step(s, job, "tag identity", t);
    Ok(())
}

pub(super) fn step_submittals_applied(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_room_wide_keynotes(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>,
) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The keynotes over a kind of device in some rooms (`ALL … RECEPTACLES SHALL BE …`), onto
    // every such device there, before the code rules read what the documents say of them.
    let t = web_time::Instant::now();
    if let Err(e) = scoped_keynotes_step(s, pages, result) {
        result["keynote_scopes_error"] = json!(e.to_string());
    }
    bim_step(s, job, "room-wide keynotes", t);
    Ok(())
}

pub(super) fn step_code_rules(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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
                v.get(key::GFCI).map(Value::to_string).unwrap_or_default(),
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

pub(super) fn step_product_data(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_lighting(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    pages: &Kept<Vec<(String, cadaddy_doc::Drawing)>>,
) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The light fixture schedule on each luminaire, and the lighting documents checked against
    // each other (plans, schedule, submittal).
    let t = web_time::Instant::now();
    if let Err(e) = lighting_step(s, job, pages, result) {
        result["lighting_error"] = json!(e.to_string());
    }
    bim_step(s, job, "lighting", t);
    Ok(())
}

pub(super) fn step_devices_on_wall_faces(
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

pub(super) fn step_outside_floors(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Nothing outside the building unsaid: every element outside its level's footprint flagged and
    // listed with why.
    let t = web_time::Instant::now();
    misplaced_step(s, job, result);
    bim_step(s, job, "elements outside the floors flagged", t);
    Ok(())
}

pub(super) fn step_conduit_routes_final(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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
                        c.get(key::GFCI).map(Value::to_string).unwrap_or_default()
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

pub(super) fn step_breakers(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_value_engineering(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_load_calculation(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The load calculation from the model, checked against the documents.
    let t = web_time::Instant::now();
    if let Err(e) = load_step(s, job, result) {
        result["load_calc_error"] = json!(e.to_string());
    }
    bim_step(s, job, "load calculation", t);
    Ok(())
}

pub(super) fn step_print_inventory(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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
                        f.insert(key::DEVICE_TYPE.into(), cadaddy_walk3d::tags::Field { value: tag.to_string(), source: "plan".into() });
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

pub(super) fn step_object_forms(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Every kind's object form, and how much of each the model knows (Q6173).
    let t = web_time::Instant::now();
    forms_step(s, result);
    bim_step(s, job, "object forms", t);
    Ok(())
}

pub(super) fn step_buildings(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_provenance(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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

pub(super) fn step_requirements(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // Every object completed by its requirements, or carrying the open one as an RFI (Q6619).
    let t = web_time::Instant::now();
    requirements_step(s, job, result);
    bim_step(s, job, "requirements", t);
    Ok(())
}

pub(super) fn step_cross_documents(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
    let BuildCtx { result, .. } = cx;
    // The documents checked against each other (Q6648): each conflict an RFI with its correction.
    let t = web_time::Instant::now();
    documents_step(s, job, result);
    bim_step(s, job, "documents against each other", t);
    Ok(())
}

pub(super) fn step_wall_plausibility(s: &mut Session, job: &mut GuidedJob, cx: &mut BuildCtx) -> Result<()> {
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
