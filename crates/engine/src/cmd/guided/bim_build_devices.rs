//! BIM build: the devices step's parts (the plumbing fixtures from the schedule, the symbol table, the devices onto the plans and into the model).

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;

/// Every plan searched for the set's symbol table (Q6484), its devices added to the job's (a step
/// of [`step_devices_placed`]).
pub(super) fn symbol_table_step(
    s: &mut Session,
    job: &mut GuidedJob,
    symbol_report: &mut Value,
    legend_pages: &[(String, cadaddy_doc::Drawing)],
    typical: &TypicalMarks,
) -> Result<()> {
    {
        let symbols_clock = web_time::Instant::now();
        let lib = super::symtable::library(None);
        let folder = crate::control_auth::config_dir().map(|d| d.join("symbols"));
        let found = plan_symbols(s, job, legend_pages, typical, &lib, folder.as_deref())?;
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
    Ok(())
}

/// Most built equipment looked at for a fixture schedule's equipment rows (hostile input).
const MAX_BUILT_EQUIPMENT: usize = 200_000;

/// The plumbing fixture schedule's rows that name equipment (`equipment.kind_by_row_words`: a
/// booster pump, a water heater, an in-line valve or meter; [`cadaddy_mepfix::equip_reader::row_named_equipment`])
/// whose every tag the building spec's equipment holds by now (the scheduled equipment the plans
/// tag): each row's tag and the kind it names (Q6983). A row whose equipment no plan placed is
/// none: its fixture is all the model has of it.
pub(super) fn equipment_rows_built(s: &Session, sch: &cadaddy_mepfix::fixture_schedule::FixtureSchedule) -> BTreeMap<String, &'static str> {
    let named: Vec<(&cadaddy_mepfix::fixture_schedule::ScheduledFixture, &'static str)> =
        sch.rows.iter().filter_map(|r| cadaddy_mepfix::equip_reader::row_named_equipment(&r.fixture, &r.description).map(|k| (r, k))).collect();
    if named.is_empty() {
        return BTreeMap::new();
    }
    let Ok((sp, _)) = super::bspec::current(s, "bim_build") else { return BTreeMap::new() };
    let built: BTreeSet<String> =
        sp.mep.equipment.iter().take(MAX_BUILT_EQUIPMENT).map(|e| super::schedequip::tag_key(&e.tag)).filter(|t| !t.is_empty()).collect();
    named
        .into_iter()
        .filter(|(r, _)| {
            let tags = cadaddy_mepfix::fixture_schedule::tags_of(&r.tag);
            !tags.is_empty() && tags.iter().all(|t| built.contains(&super::schedequip::tag_key(t)))
        })
        .map(|(r, k)| (r.tag.clone(), k))
        .collect()
}

/// The plumbing fixtures the schedule lists and the plans tag among the devices, with their fits;
/// a schedule not found or printed as a picture said; the plumbing plans' lettered stacks (a step
/// of [`step_devices_placed`]).
pub(super) fn plumbing_fixtures_from_schedule(
    s: &mut Session,
    job: &mut GuidedJob,
    schedule: &mut Option<cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    all_devices: &mut Vec<super::readers::ReadDevice>,
    tags_by_mark: &mut BTreeMap<String, usize>,
    fixtures_read: &mut String,
    schedule_read: bool,
    sheet_views: &SheetViews,
    fixture_tag: &Option<super::fixturetags::LegendTag>,
    prefix_rows: &super::plumbing_fixtures::TagPrefixRows,
    schedule_pages: usize,
) -> Result<()> {
    if let Some(sch) = &schedule {
        // A row naming equipment the scheduled equipment built by its tags is that equipment, set
        // where the plans tag it (an in-line valve or meter in its pipe): no plumbing fixture
        // besides it, hung on a wall with a fixture's waste and vent (Q6983).
        let equipment_rows = equipment_rows_built(s, sch);
        if !equipment_rows.is_empty() {
            progress_line(&format!(
                "  plumbing fixture schedule rows naming equipment the scheduled equipment built, no fixtures: {} {:?}",
                equipment_rows.len(),
                equipment_rows
            ));
        }
        // The schedule's own rows: the plan tags' fixtures are the devices stage's already (Q6916).
        let read_rows = cadaddy_mepfix::fixture_schedule::FixtureSchedule {
            rows: sch.rows.iter().filter(|r| !prefix_rows.basis.contains_key(&r.tag) && !equipment_rows.contains_key(&r.tag)).cloned().collect(),
            ..sch.clone()
        };
        let (fixtures, left) = if read_rows.rows.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            plumbing_fixtures_in(s.doc()?, job, &read_rows, sheet_views, fixture_tag.as_ref())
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
            !dv.kind.as_str().starts_with("plumbing")
                && !dv.kind.as_str().contains("equipment")
                && (fixture_handles.contains(&dv.handle.to_ascii_uppercase())
                    || (plain_rows.contains(dv.tag.trim()) && on_plumbing.contains(&sheet_key(&dv.sheet))))
        };
        let taken: Vec<(String, String, String)> =
            all_devices.iter().filter(|dv| others_mark(dv)).map(|dv| (dv.handle.clone(), dv.tag.clone(), dv.kind.to_string())).collect();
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
    Ok(())
}

/// The devices onto the plans like the MEP (a device that can't be placed is left out), the typical
/// rooms' stamped in, reviewed, the stacks and drains taken out, and placed into the model (a
/// step of [`step_devices_placed`]).
pub(super) fn devices_onto_plans(
    s: &mut Session,
    job: &mut GuidedJob,
    cx: &mut BuildCtx,
    all_devices: Vec<super::readers::ReadDevice>,
    typical: &TypicalMarks,
    legend_pages: &[(String, cadaddy_doc::Drawing)],
    fixture_fits: &mut Vec<super::fixturefit::Fit>,
    tags_by_mark: &BTreeMap<String, usize>,
    rough_in: &[cadaddy_mepfix::fixture_schedule::ConnectionRow],
    fixture_tag: &Option<super::fixturetags::LegendTag>,
    prefix_rows: &super::plumbing_fixtures::TagPrefixRows,
    devices_clock: web_time::Instant,
) -> Result<()> {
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
        schedule,
        architect_report,
        exclusions_report,
        unit_panels,
        ..
    } = cx;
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
                let (out, upf_dev, schedules, unplaced) = devices_placed_by_registration(
                    s,
                    job,
                    &sp,
                    &reference,
                    placer,
                    placer_log,
                    sheet_views,
                    shells,
                    circulation,
                    loop_corners,
                    left_out,
                    &all_devices,
                    typical,
                    &mut feeder_marks,
                )?;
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
                let connected = stamped_devices_connected(
                    job,
                    &sp,
                    &mut out,
                    &mut stamped,
                    &schedules,
                    upf_dev,
                    panels,
                    rooms,
                    derived,
                    &footprints,
                    guest,
                    duplicates,
                    &mut merged,
                    &mut room_panels,
                    &mut panel_rooms,
                    &mut derived_panels,
                    &mut unit_footprints,
                    &mut sleeping,
                    e_pages,
                )?;
                devices_once_each(s, job, &mut out, stamped, &all_devices, &mut counts, upf_dev, &report, &authority, connected, schedule)?;
                fixtures_onto_drawn_fixtures(s, job, &mut out, schedule, upf_dev, fixture_fits, fixture_tag)?;
                out
            }
            _ => all_devices.clone(),
        };
        let devices = placed_devices_reviewed(
            s,
            job,
            devices,
            tags_by_mark,
            &panel_rooms,
            &room_panels,
            &derived_panels,
            unit_panels,
            &feeder_marks,
            &unit_footprints,
            devices_clock,
            legend_pages,
            placer,
            shells,
            fa_shop_inputs,
        )?;
        let mut devices =
            devices_stacks_and_drains(s, job, devices, fixture_fits, shells, circulation, no_water_levels, fed_water, schedule, rough_in)?;
        let (unit_table, plumbing_sets, plumbing_off, placed_now, stack_fittings) = devices_placed_in_model(
            s,
            job,
            typical,
            &mut devices,
            &merged,
            devices_clock,
            schedule,
            architect_report,
            exclusions_report,
            shells,
            &reference,
            sheet_views,
            placer,
        )?;
        devices_placement_result(
            s,
            job,
            placed_now,
            stack_fittings,
            counts,
            typical,
            &unit_table,
            &plumbing_sets,
            &plumbing_off,
            placed,
            panel_top,
            schedule,
            prefix_rows,
            fixture_fits,
            &sleeping,
        )?;
    }
    Ok(())
}

/// The placed devices reviewed: the plumbing plans' tags per mark, the units' panels, equipment
/// boxes, the legend's symbols, unresolved marks, the fire alarm shop drawings and the designations
/// (a step of [`devices_onto_plans`]).
pub(super) fn placed_devices_reviewed(
    s: &mut Session,
    job: &mut GuidedJob,
    devices: Vec<super::readers::ReadDevice>,
    tags_by_mark: &BTreeMap<String, usize>,
    panel_rooms: &BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)>,
    room_panels: &BTreeMap<String, Vec<(String, [f64; 2])>>,
    derived_panels: &BTreeMap<String, String>,
    unit_panels: &mut Value,
    feeder_marks: &[super::gearbuild::PlanLabel],
    unit_footprints: &BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>)>,
    devices_clock: web_time::Instant,
    legend_pages: &[(String, cadaddy_doc::Drawing)],
    placer: &Option<SheetPlacer>,
    shells: &Option<Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>>,
    fa_shop_inputs: &mut SprinklerFa,
) -> Result<Vec<super::readers::ReadDevice>> {
    // Per mark: the tags the plumbing plans print, and the fixtures that came of them (Q6893).
    if !tags_by_mark.is_empty() {
        let mut placed: BTreeMap<String, usize> = BTreeMap::new();
        for dv in devices.iter().filter(|dv| dv.kind == Kind::PlumbingFixtureWords) {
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
        let (mut gear, room_panels) = super::printcond::room_panel_equipment(room_panels, panel_rooms, sp.units_per_foot);
        mark_derived_panels(&mut gear, derived_panels);
        if !derived_panels.is_empty() {
            progress_line(&format!(
                "  guest rooms of a type no typical plan is drawn for: {} took the unit panel of the type they vary",
                derived_panels.len()
            ));
        }
        *unit_panels = unit_panel_check(job, &gear, panel_rooms);
        // Each copy of a typical panel takes the breaker label lettered in its room (Q6436).
        if !feeder_marks.is_empty() {
            let rep = super::gearbuild::label_typical_copies(&mut gear, feeder_marks, panel_rooms, unit_footprints, sp.units_per_foot);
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
        progress_line(&format!("  circuit names by a keynote's box (its number in it), not receptacles: {} left out", before_boxes - devices.len()));
    }
    // What each device is, by the legend row its symbol is.
    let legend = legend_symbols_on(legend_pages);
    if !legend.is_empty() {
        let n = kinds_from_legend(s.doc()?, &legend, &mut devices);
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for dv in &devices {
            *kinds.entry(if dv.kind.is_empty() { super::readers::device_kind(&dv.tag).to_string() } else { dv.kind.to_string() }).or_default() += 1;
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
    Ok(devices)
}

/// The waste and vent stacks out of the devices into the spec, the fixtures' drains, the floor's
/// footprint, the drain slopes and the plumbing laid by the fixtures (a step of [`devices_onto_plans`]).
pub(super) fn devices_stacks_and_drains(
    s: &mut Session,
    job: &mut GuidedJob,
    devices: Vec<super::readers::ReadDevice>,
    fixture_fits: &mut [super::fixturefit::Fit],
    shells: &Option<Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>>,
    circulation: &[cadaddy_walk3d::Circulation],
    no_water_levels: &[String],
    fed_water: &BTreeMap<String, (String, String)>,
    schedule: &Option<cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    rough_in: &[cadaddy_mepfix::fixture_schedule::ConnectionRow],
) -> Result<Vec<super::readers::ReadDevice>> {
    // The stacks are pipes through the storey, not devices.
    let (stacks, devices): (Vec<super::readers::ReadDevice>, Vec<super::readers::ReadDevice>) =
        devices.into_iter().partition(|dv| dv.kind == Kind::PlumbingStackWords);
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
        let settled =
            super::fixturefit::settle_drain_ends(fixture_fits, &sp.mep.runs, &drains, &|a, b| storey_key(a) == storey_key(b), upf, fit_rules);
        let mut by: BTreeMap<(String, &str), usize> = BTreeMap::new();
        for f in fixture_fits.iter() {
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
                Some(sh) => (sh.clone(), circulation.to_vec()),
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
        let inferred = infer_missing_water(job, &mut sp, &footprint, no_water_levels, fed_water, &devices, fixture_fits, schedule.as_ref(), rough_in);
        if inferred.as_object().is_some_and(|o| !o.is_empty()) {
            s.doc_mut()?.building_spec = Some(sp.to_json()).into();
        }
    }
    // The rest of the fill-in pass (Q6216): each fixture's waste and vent no drain or vent
    // line of its floor reaches, each air terminal no duct of its system reaches.
    if let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") {
        let filled = fill_in_rest(job, &mut sp, &footprint, &devices, fixture_fits, schedule.as_ref(), rough_in);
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
        let legs = fixture_legs_step(job, s.doc().ok(), &mut sp, &footprint, &devices, fixture_fits, schedule.as_ref(), rough_in, &slopes);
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
                    inferred["vertical_by_system"],
                    inferred["vertical_by_reason"],
                    inferred["horizontal_by_system"],
                    inferred["horizontal_by_reason"]
                ),
                1,
                vec![
                    "Check the inferred horizontal pipe against the plumbing plans: a line they draw is inferred only as the fixtures' legs and arms"
                        .into(),
                ],
                None,
                false,
            );
        }
        let check = super::plumbing::slope_check(&sp, &slopes);
        progress_line(&format!("  gravity pipe falls checked: {check}"));
        slope_findings(job, &falls, &check);
    }
    Ok(devices)
}

/// The unit types' table and plumbing check, the architect's objects completed, the devices
/// placed into the model with their stacks' fittings (a step of [`devices_onto_plans`]).
pub(super) fn devices_placed_in_model(
    s: &mut Session,
    job: &mut GuidedJob,
    typical: &TypicalMarks,
    devices: &mut Vec<super::readers::ReadDevice>,
    merged: &[super::readers::ReadDevice],
    devices_clock: web_time::Instant,
    schedule: &Option<cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    architect_report: &mut Value,
    exclusions_report: &mut Value,
    shells: &Option<Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>>,
    reference: &Option<String>,
    sheet_views: &SheetViews,
    placer: &Option<SheetPlacer>,
) -> Result<(
    Vec<super::unitmarks::TypeLine>,
    Vec<super::plumbing_runs::UnitPlumbingSet>,
    Vec<super::plumbing_runs::UnitPlumbingOff>,
    Result<Value>,
    Value,
)> {
    // Each unit type: what its views show by kind against what each of its rooms holds.
    let unit_table = unit_type_table(job, typical, devices, merged);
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
    let (plumbing_sets, plumbing_off) = unit_plumbing_check(job, devices, &fixture_names);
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
        devices,
        shells.as_deref().unwrap_or(&[]),
        reference.as_deref().unwrap_or("A"),
        &typical.views,
        sheet_views,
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
        let ex = keynote_exclusions(&e_pages, job, &rooms, &place, devices);
        *exclusions_report = exclusions_record(job, &ex);
    }
    let placed_now = super::readers::place_devices(s, devices, "guided job");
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
    Ok((unit_table, plumbing_sets, plumbing_off, placed_now, stack_fittings))
}

/// What placing the devices gave: the result's devices, the counts and findings, or the reason none
/// were placed (a step of [`devices_onto_plans`]).
pub(super) fn devices_placement_result(
    s: &mut Session,
    job: &mut GuidedJob,
    placed_now: Result<Value>,
    stack_fittings: Value,
    counts: (usize, usize),
    typical: &TypicalMarks,
    unit_table: &[super::unitmarks::TypeLine],
    plumbing_sets: &[super::plumbing_runs::UnitPlumbingSet],
    plumbing_off: &[super::plumbing_runs::UnitPlumbingOff],
    placed: &mut Option<Value>,
    panel_top: &mut Option<(f64, String)>,
    schedule: &Option<cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    prefix_rows: &super::plumbing_fixtures::TagPrefixRows,
    fixture_fits: &mut [super::fixturefit::Fit],
    sleeping: &[(String, Vec<cadaddy_geom::Vec2>)],
) -> Result<()> {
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
                            let code = inst[key::LEVEL].as_str().unwrap_or_default().to_string();
                            let name = sp
                                .level(&code)
                                .or_else(|| sp.levels.iter().find(|l| !digits(&code).is_empty() && digits(&l.name) == digits(&code)))
                                .map(|l| l.name.clone());
                            if let Some(n) = name {
                                inst[key::LEVEL] = json!(n);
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
                    && let Some(id) = prefix_rows_rfi(&mut sp, prefix_rows)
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
                let n = super::fixturefit::record(&mut sp, fixture_fits);
                if n > 0 {
                    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
                }
            }
            // The code's devices the plans don't mark: a guest room's receptacles are
            // tamper-resistant.
            if !sleeping.is_empty()
                && let Ok((mut sp, true)) = super::bspec::current(s, "bim_build")
            {
                let (n, rooms) = super::readers::tamper_resistant_in_rooms(&mut sp, sleeping);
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
    Ok(())
}

/// The devices onto their levels' plans by their sheets' registrations (the placer made here when
/// the MEP made none), a typical room's or view's left to be stamped into its rooms, photometric
/// copies and what lies outside the storey left out, why each device no registration places is
/// left out (a step of [`devices_onto_plans`]).
pub(super) fn devices_placed_by_registration<'d>(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &cadaddy_walk3d::BuildingSpec,
    reference: &Option<String>,
    placer: &mut Option<SheetPlacer>,
    placer_log: &mut Option<PlacerLog>,
    sheet_views: &SheetViews,
    shells: &mut Option<Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>>,
    circulation: &mut Vec<cadaddy_walk3d::Circulation>,
    loop_corners: &mut Vec<(String, cadaddy_geom::Vec2)>,
    left_out: &mut Vec<Value>,
    all_devices: &'d [super::readers::ReadDevice],
    typical: &TypicalMarks,
    feeder_marks: &mut Vec<super::gearbuild::PlanLabel>,
) -> Result<(Vec<super::readers::ReadDevice>, f64, Vec<cadaddy_walk3d::PanelSchedule>, Vec<&'d super::readers::ReadDevice>)> {
    if placer.is_none() {
        let shell = shells
            .get_or_insert_with(|| {
                let (shells, found, corners) = building_shells(s, sp, job);
                *circulation = found;
                *loop_corners = corners;
                shells
            })
            .clone();
        let (place, log) = arch_placer(
            s.doc()?,
            sp,
            &shell,
            enlarged_fits(job),
            &sheet_import_scales(job),
            reference.as_deref().unwrap_or("A"),
            sheet_views,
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
    for dv in all_devices {
        let _ = placeable(dv);
    }
    let placer_said: Vec<Value> = placer_log.as_ref().and_then(|l| l.lock().ok().map(|l| l.clone())).unwrap_or_default();
    let sheet_boxes = super::identity::sheets_of(Some(sp));
    let titled: std::cell::RefCell<BTreeMap<String, TitledViews>> = Default::default();
    let doc_now = s.doc()?;
    let unplaced_said = |dv: &super::readers::ReadDevice| -> String {
        let sheet = if dv.sheet.is_empty() { "?" } else { dv.sheet.as_str() };
        let mut titled = titled.borrow_mut();
        let views = titled.entry(sheet_key(&dv.sheet)).or_insert_with(|| {
            sheet_boxes
                .iter()
                .find(|b| sheet_key(&b.number) == sheet_key(&dv.sheet))
                .map_or_else(TitledViews::default, |b| own_views_titled(sheet_views, doc_now, &b.rect))
        });
        unplaced_why(&placer_said, sheet, if dv.level.is_empty() { "?" } else { &dv.level }, &view_said(sheet, dv.at, views))
    };
    // Each sheet's registration as the devices go through it: what Validate's overlay
    // maps the sheets' symbols through (Q6645).
    job.device_placement = Some(device_placement(all_devices.get(..job.devices.len()).unwrap_or(all_devices), |dv| {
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
                .map_or_else(TitledViews::default, |b| own_views_titled(sheet_views, doc_now, &b.rect))
        });
        let inside =
            |r: &[f64; 4]| dv.at[0] >= r[0].min(r[2]) && dv.at[0] <= r[0].max(r[2]) && dv.at[1] >= r[1].min(r[3]) && dv.at[1] <= r[1].max(r[3]);
        let area = |r: &[f64; 4]| ((r[2] - r[0]) * (r[3] - r[1])).abs();
        views
            .0
            .iter()
            .filter(|(r, _)| inside(r))
            .min_by(|a, b| area(&a.0).total_cmp(&area(&b.0)))
            .is_some_and(|(_, t)| crate::cmd::sitework::photometric_title(t))
    };
    // The plan view of its sheet a plumbing fixture's tag is read in (Q6927): two tags
    // of one view are two fixtures, however near.
    let plan_view_of =
        |dv: &super::readers::ReadDevice| -> String {
            let mut titled = titled.borrow_mut();
            let views = titled.entry(sheet_key(&dv.sheet)).or_insert_with(|| {
                sheet_boxes
                    .iter()
                    .find(|b| sheet_key(&b.number) == sheet_key(&dv.sheet))
                    .map_or_else(TitledViews::default, |b| own_views_titled(sheet_views, doc_now, &b.rect))
            });
            let inside =
                |r: &[f64; 4]| dv.at[0] >= r[0].min(r[2]) && dv.at[0] <= r[0].max(r[2]) && dv.at[1] >= r[1].min(r[3]) && dv.at[1] <= r[1].max(r[3]);
            let area = |r: &[f64; 4]| ((r[2] - r[0]) * (r[3] - r[1])).abs();
            views.0.iter().filter(|(r, _)| inside(r)).min_by(|a, b| area(&a.0).total_cmp(&area(&b.0))).map_or_else(String::new, |(r, t)| {
                format!("{} {} [{:.0}, {:.0}, {:.0}, {:.0}]", sheet_key(&dv.sheet), t.trim(), r[0], r[1], r[2], r[3])
            })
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
            if dv.kind == Kind::PlumbingFixtureWords || dv.kind == Kind::PlumbingStackWords {
                dv.read_in = plan_view_of(&dv);
            }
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
    let plan_regions = level_plan_regions(sp);
    let out: Vec<_> = out
        .into_iter()
        .filter(|dv| {
            let outside = off_the_floor(shells.as_deref().unwrap_or(&[]), &plan_regions, &dv.level, dv.at, upf_dev);
            if outside {
                let why = format!("lands more than {OUTSIDE_SHELL_FT} ft outside its storey's walls (site work, or its sheet placed wrong)");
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
            if dv.kind != Kind::PlumbingFixtureWords || !outside_shell(shells.as_deref().unwrap_or(&[]), &dv.level, dv.at, upf_dev) {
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
    let schedules = if sp.mep.panel_schedules.is_empty() { panel_schedules(&panel_pages(s.doc()?, job)) } else { sp.mep.panel_schedules.clone() };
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
        progress_line(&format!("  feeder breaker labels on the plans (typical panels' feeders): {n} read, {} placed", feeder_marks.len()));
    }
    let unplaced = devices_left_out(job, all_devices, &placeable, &unplaced_said, left_out);
    Ok((out, upf_dev, schedules, unplaced))
}

/// The devices no registration places, each with why, told and left out (a step of
/// [`devices_placed_by_registration`]).
pub(super) fn devices_left_out<'d>(
    job: &mut GuidedJob,
    all_devices: &'d [super::readers::ReadDevice],
    placeable: &dyn Fn(&super::readers::ReadDevice) -> Option<cadaddy_mepfix::tagid::Sim>,
    unplaced_said: &dyn Fn(&super::readers::ReadDevice) -> String,
    left_out: &mut Vec<Value>,
) -> Vec<&'d super::readers::ReadDevice> {
    let mut why: BTreeMap<String, usize> = BTreeMap::new();
    // By sheet on level and why (a sheet can have both: marks in a view no registration
    // places, and marks its registration puts off the plan).
    let mut why_said: BTreeMap<(String, String), usize> = BTreeMap::new();
    let unplaced: Vec<&super::readers::ReadDevice> = all_devices.iter().filter(|dv| placeable(dv).is_none()).collect();
    let mut fates: Vec<(String, String, String)> = Vec::new();
    for dv in &unplaced {
        let at = format!("{} on {}", if dv.sheet.is_empty() { "?" } else { &dv.sheet }, if dv.level.is_empty() { "?" } else { &dv.level });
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
    unplaced
}

/// The stamped and placed devices connected to the equipment they serve, the equipment marks and
/// floor-limited devices dropped, the trades' marks merged, each unit's panel and footprint kept,
/// the devices booked into their units and each connection once (a step of [`devices_onto_plans`]).
pub(super) fn stamped_devices_connected(
    job: &mut GuidedJob,
    sp: &cadaddy_walk3d::BuildingSpec,
    out: &mut Vec<super::readers::ReadDevice>,
    stamped: &mut Vec<super::readers::ReadDevice>,
    schedules: &[cadaddy_walk3d::PanelSchedule],
    upf_dev: f64,
    panels: BTreeMap<String, Vec<(String, [f64; 2])>>,
    rooms: BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)>,
    derived: BTreeMap<String, String>,
    footprints: &[Footprint],
    guest: Vec<(String, Vec<cadaddy_geom::Vec2>)>,
    duplicates: BTreeMap<usize, (String, String)>,
    merged: &mut Vec<super::readers::ReadDevice>,
    room_panels: &mut BTreeMap<String, Vec<(String, [f64; 2])>>,
    panel_rooms: &mut BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)>,
    derived_panels: &mut BTreeMap<String, String>,
    unit_footprints: &mut BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>)>,
    sleeping: &mut Vec<(String, Vec<cadaddy_geom::Vec2>)>,
    e_pages: Vec<(String, cadaddy_doc::Drawing)>,
) -> Result<usize> {
    // An electrical tag naming mechanical equipment (EF, PTAC) is its connection: at
    // the equipment the room's mechanical plan puts there, not a device of its own.
    let reach = CONNECT_REACH_FT * upf_dev;
    // Equipment in a unit room no plan connects (its feed only a keynote): its
    // connection on the circuit the room's panel schedule names it on.
    // (The panel schedules, read above.)
    drop(e_pages);
    let scheduled = scheduled_connections(schedules, &sp.mep.equipment, stamped);
    if !scheduled.is_empty() {
        progress_line(&format!("  equipment connections from the unit panel's schedule: {}", scheduled.len()));
        stamped.extend(scheduled);
    }
    let mut connected = connect_to_equipment(&sp.mep.equipment, stamped, reach);
    // A mechanical plan's mark of a typical room's fan or unit is that equipment (built
    // from the mechanical plans with the room), no electrical device of its own.
    let marks = drop_equipment_marks(stamped);
    if marks > 0 {
        progress_line(&format!("  typical rooms: mechanical plans' equipment marks (the equipment itself), not devices: {marks}"));
    }
    // A typical room's device its circuit's line in the room's panel schedule limits to
    // one floor (`WET BAR (THIRD FLOOR ONLY)`) goes only into that floor's rooms.
    let limited = floor_limited(schedules, stamped);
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
    *merged = super::unitmarks::merge_across_trades(stamped, TRADES_MERGE_FT * upf_dev);
    if !merged.is_empty() {
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for k in merged.iter().map(super::unitmarks::kind_of) {
            *by.entry(k).or_default() += 1;
        }
        progress_line(&format!("  typical rooms: devices two trades' plans show at one place, one kept: {} ({by:?})", merged.len()));
    }
    *room_panels = panels;
    *panel_rooms = rooms;
    *derived_panels = derived;
    *unit_footprints = footprints.iter().map(|(l, r, c, _)| (r.clone(), (l.clone(), c.clone()))).collect();
    *sleeping = guest;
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
    let (by_row, asked) = template_label_review(stamped, out, schedules);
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
    for dv in stamped.iter() {
        own.entry(dv.room.clone()).or_default().insert(format!("{}@{}", dv.tag.trim().to_ascii_uppercase(), units_trade(&dv.sheet)));
        if let Some(p) = super::propfill::panel_of(&dv.circuit) {
            fed.entry(dv.room.clone()).or_default().insert(p.to_ascii_uppercase());
        }
    }
    // Each unit's type (the words of its name: SINGLE Q), for the fixtures its type has.
    let unit_types: BTreeMap<String, BTreeSet<String>> =
        job_rooms(job).iter().enumerate().map(|(i, (name, _, _, number))| (stamped_room(name, number, i), type_words(name, None))).collect();
    let booked = book_into_units(out, footprints, &own, &fed, &unit_types, NEIGHBOUR_FIXTURE_FT * upf_dev);
    if booked > 0 {
        progress_line(&format!("  devices booked to their unit by its plan's footprint (bath, entry): {booked}"));
    }
    connected += connect_to_equipment(&sp.mep.equipment, out, reach);
    // A mark naming a unit a schedule row built (a roof heat pump's `HP` over `3`) is
    // its connection: at that unit, on its level, never in the room under it (Q6313).
    let followed = super::schedequip::follow_units(&sp.mep.equipment, out);
    if followed > 0 {
        progress_line(&format!("  equipment connections moved to the scheduled unit their mark names: {followed}"));
    }
    // One connection per piece of equipment: the electrical plan's and the mechanical
    // plan's tags of one fan, both put at it, are one.
    let doubled = one_connection_each(stamped, out, upf_dev);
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
    let across = one_connection_across_sheets(out, SAME_CONNECTION_ACROSS_SHEETS_FT * upf_dev, &electrical_sheet);
    if !across.is_empty() {
        progress_line(&format!("  equipment connections two sheets tag at one place, one kept: {}", across.len()));
        for (gone, kept, sheet) in &across {
            let why = format!("one equipment connection tagged on two sheets: {sheet}'s copy kept");
            fate(job, gone, MarkFate::duplicate("equipment connection", kept, &why));
        }
    }
    Ok(connected)
}

/// A fixture or device two sheets read once, the typical rooms' fixtures copied to the rooms
/// their plans don't draw, the devices the plans show for other trades left out, the stamped
/// devices joined to the placed (a step of [`devices_onto_plans`]).
pub(super) fn devices_once_each(
    s: &mut Session,
    job: &mut GuidedJob,
    out: &mut Vec<super::readers::ReadDevice>,
    mut stamped: Vec<super::readers::ReadDevice>,
    all_devices: &[super::readers::ReadDevice],
    counts: &mut (usize, usize),
    upf_dev: f64,
    report: &BTreeMap<String, usize>,
    authority: &[(String, Vec<cadaddy_geom::Vec2>, String)],
    connected: usize,
    schedule: &Option<cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
) -> Result<()> {
    // A fixture its plans tag more than once is one fixture (Q6927,
    // [`crate::cmd::fixturecopies`]): an enlarged plumbing plan's and the floor plan's
    // tags (within [`DUPLICATE_FIXTURE_FT`]); two sheets' (the sanitary plan's and the
    // water plan's) within [`CROSS_SHEET_FIXTURE_FT`], or in one unit however far apart
    // their registrations put them, or a few feet apart with nothing else of their tag
    // near; never two tags one plan view draws. Of two copies in two units, the one in
    // a unit that has no other of its tag stays (the neighbour's water closet across
    // the wall they share is not this unit's second).
    let before_dupes = out.len();
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    // Read on its trade's own floor plan: a plumbing sheet's plan view, not an enlarged plan's
    // (`sheets.enlarged_view_words`); that copy is the one kept, at its place (Q6984).
    let enlarged = cadaddy_mepfix::wordrules::words("sheets.enlarged_view_words");
    let own_plan = |dv: &super::readers::ReadDevice| {
        let number = dv.sheet.split('/').next().unwrap_or(&dv.sheet);
        job.sheet_regions
            .iter()
            .find(|r| r.number.eq_ignore_ascii_case(number))
            .map_or_else(|| cadaddy_mepfix::sheet_facts::discipline_of(number).eq_ignore_ascii_case("P"), |r| r.discipline.eq_ignore_ascii_case("P"))
            && !cadaddy_mepfix::sheet_reader::title_names(&dv.read_in, enlarged)
    };
    let copies: Vec<Option<crate::cmd::fixturecopies::FixtureCopy>> = out
        .iter()
        .map(|dv| {
            (dv.kind == Kind::PlumbingFixtureWords || dv.kind == Kind::PlumbingStackWords).then(|| crate::cmd::fixturecopies::FixtureCopy {
                tag: dv.tag.clone(),
                level: digits(&dv.level),
                at: dv.at,
                sheet: dv.sheet.clone(),
                view: dv.read_in.clone(),
                room: dv.room.clone(),
                own: own_plan(dv),
            })
        })
        .collect();
    let fixture_reach = crate::cmd::fixturecopies::Reach {
        same_spot: crate::cmd::fixturecopies::SAME_SPOT_FT * upf_dev,
        near: DUPLICATE_FIXTURE_FT * upf_dev,
        across: CROSS_SHEET_FIXTURE_FT * upf_dev,
        wide: crate::cmd::fixturecopies::WIDE_CROSS_SHEET_FIXTURE_FT * upf_dev,
    };
    // Each fixture left out, by the one kept for it.
    let gone = crate::cmd::fixturecopies::one_per_fixture(&copies, fixture_reach);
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
    let (fixture_copies, fixture_report) = copy_room_fixtures(s.doc()?, job, out, &stamped, &fixture_kinds);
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
        let Some((level, outline, _)) = room_plan_over(authority, dv) else {
            return true;
        };
        // The room plan's own copy: the stamped device of its mark nearest it in the room.
        let gap = |o: &super::readers::ReadDevice| (o.at[0] - dv.at[0]).hypot(o.at[1] - dv.at[1]);
        let kept = stamped
            .iter()
            .filter(|o| o.level == *level && o.tag == dv.tag && cadaddy_geom::point_in_polygon(outline, cadaddy_geom::Vec2::new(o.at[0], o.at[1])))
            .min_by(|a, b| gap(a).total_cmp(&gap(b)));
        let f = match kept {
            Some(k) => {
                MarkFate::duplicate(device_kind_of(dv), &k.handle, "an enlarged plan of its room shows it: the overall plan's copy is left out")
            }
            None => MarkFate::left_out(
                device_kind_of(dv),
                super::inventory::NOT_BUILT,
                &format!("an enlarged plan of its room is the authority there but shows no {} in it: the overall plan's is left out", dv.tag),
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
    *counts = (not_placed, stamped.len());
    out.extend(stamped);
    Ok(())
}

/// Each plumbing fixture the schedule names onto the fixture the architectural plan draws, not
/// its tag balloon (a step of [`devices_onto_plans`]).
pub(super) fn fixtures_onto_drawn_fixtures(
    s: &mut Session,
    job: &mut GuidedJob,
    out: &mut Vec<super::readers::ReadDevice>,
    schedule: &Option<cadaddy_mepfix::fixture_schedule::FixtureSchedule>,
    upf_dev: f64,
    fixture_fits: &mut Vec<super::fixturefit::Fit>,
    fixture_tag: &Option<super::fixturetags::LegendTag>,
) -> Result<()> {
    // A plumbing plan's tag is set beside its fixture, clear of it: each fixture goes
    // onto the fixture the architectural plan draws (Q6240), not its tag balloon.
    if let Some(sch) = &schedule {
        let names: BTreeMap<String, String> = sch.rows.iter().map(|r| (r.tag.trim().to_string(), r.fixture.clone())).collect();
        let rules = super::fixturefit::rules();
        let rep = super::fixturefit::fit_fixtures(s.doc()?, &arch_plan_spans(job), &names, out, upf_dev, rules);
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
        *fixture_fits = rep.fits;
        // A bare number with no fixture drawn beside it, where its level's plans draw
        // them, is a note's number (Q6705): unless it is drawn in the fixture tag the
        // legend shows, which says it is a fixture's whether or not the architectural
        // plan draws one there (Q6893: a sink the architect left off is still tagged).
        let notes = if fixture_tag.is_some() { Vec::new() } else { numbered_marks_off_fixtures(out, fixture_fits, rules.reach_ft) };
        if !notes.is_empty() {
            let gone: BTreeSet<usize> = notes.iter().map(|(i, _)| *i).collect();
            for (i, why) in &notes {
                if let Some(dv) = out.get(*i) {
                    let handle = dv.handle.clone();
                    fate(job, &handle, MarkFate::not_object(why));
                }
            }
            progress_line(&format!("  bare numbers with no fixture drawn beside them (notes' numbers, not fixture tags): {} left out", gone.len()));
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
        let inside = super::fixturefit::receptacles_inside(fixture_fits, out, upf_dev, rules);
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
    Ok(())
}
