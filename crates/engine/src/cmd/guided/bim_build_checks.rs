//! BIM build: the checks of the model as built (doors against the schedule, rooms and floors, walls over- and under-built, openings and window tags, gear space).

use super::*;
use cadaddy_mepfix::key;

/// A built door's mark: its door schedule mark, else its number.
pub(super) fn door_mark(e: &cadaddy_doc::Entity) -> Option<String> {
    super::bimlook::made_tag(e, "mark")
        .map(str::to_string)
        .or_else(|| cadaddy_doc::props::read(&e.common.xdata).get("number").map(cadaddy_doc::props::Prop::text))
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
}

/// Door schedule rows listed in a report, at most.
pub(super) const MAX_DOOR_ROWS_LISTED: usize = 60;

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
        said.push(json!({key::LEVEL: u.level, "rooms_sq_ft": u.rooms_sq_ft.round(), "floor_sq_ft": u.floor_sq_ft.round()}));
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
                .map(|o| json!({key::LEVEL: o.level, key::ROOM: o.room, "traced_sq_ft": o.traced_sq_ft.round(), "printed_sq_ft": o.printed_sq_ft.round()}))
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
                said.push(json!({key::LEVEL: level, "floor_sq_ft": sq_ft.round(), "printed_sq_ft": p.sq_ft.round(), "printed_as": p.label}));
            }
            None => {
                each.push(format!("{level} {sq_ft:.0} sq ft"));
                said.push(json!({key::LEVEL: level, "floor_sq_ft": sq_ft.round()}));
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
            json!({key::LEVEL: o.level, "walls_ft": o.walls_ft.round(), "can_hold_ft": o.can_hold_ft.round(), "perimeter_ft": o.perimeter_ft.round(), "area_sq_ft": o.area_sq_ft.round()}),
        );
        said.push(json!({key::LEVEL: o.level, "walls_ft": o.walls_ft.round(), "can_hold_ft": o.can_hold_ft.round(), "sheet": sheet}));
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
            json!({key::LEVEL: level, "walls_ft": (ft * 100.0).round() / 100.0, "min_walls_ft": min_ft, "printed_in_set": printed}),
        );
        said.push(json!({key::LEVEL: level, "walls_ft": (ft * 100.0).round() / 100.0, "sheet": sheet}));
    }
    if !said.is_empty() {
        result["levels_too_small"] = json!(said);
    }
    Ok(())
}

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
            .filter(|e| super::bimlook::made_tag(e, key::MEPID).is_some_and(|id| olds.iter().any(|b| id.starts_with(b.as_str()))))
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
        let level = r[key::LEVEL].as_str().unwrap_or("?");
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

/// The window types the schedule gives that the build made fewer windows of (`window_types_short`,
/// Q6911): listed on the job's log and as one finding (each type looked for on the plans by its
/// tag, its glazing or unit and its width found too few).
pub(super) fn window_types_short_finding(job: &mut GuidedJob, rows: &Value) {
    let Some(rows) = rows.as_array().filter(|r| !r.is_empty()) else { return };
    let listed: Vec<String> = rows
        .iter()
        .take(20)
        .map(|r| format!("{}: {} of {}", r["mark"].as_str().unwrap_or("?"), r["built"].as_u64().unwrap_or(0), r["scheduled"].as_u64().unwrap_or(0)))
        .collect();
    let line = format!("window types short of the schedule: {} {{{}}}", rows.len(), listed.join(", "));
    progress_line(&format!("  {line}"));
    job.add_finding(
        StageName::BimBuild,
        &format!("{} window types have fewer windows built than the schedule gives", rows.len()),
        &format!(
            "Each scheduled window type is a window at least once; the plans' tags, glazing and window units and the types' widths placed fewer: {line}. A type drawn only on the exterior elevations (above the plan's cut, a clerestory) is built from them where its facade's wall takes it; these were not"
        ),
        2,
        vec!["Check the exterior elevations and the window schedule for where these types go".into()],
        None,
        false,
    );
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
        let name = l.get(key::LEVEL).and_then(Value::as_str).unwrap_or("?").to_string();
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
