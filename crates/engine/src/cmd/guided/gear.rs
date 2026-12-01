//! BIM build: the electrical gear step: the gear the documents give, built with its pads and feeders, and its findings.

use super::*;
use cadaddy_mepfix::key;

/// The utility's transformer a one-line among `pages` names ([`super::utilityxfmr`]): placed, on
/// its pad, with its service feeder, into `sp`. `Err(None)`: no one-line names it; `Err(Some)`:
/// named, and why it couldn't be placed (a finding).
pub(super) fn utility_service(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    pages: &[(String, cadaddy_doc::Drawing)],
    types: &[super::gearbuild::FeederType],
) -> std::result::Result<super::utilityxfmr::Proposed, Option<String>> {
    let type_tags: Vec<String> = types.iter().map(|t| t.tag.clone()).collect();
    let gear_tag = super::ugplan::slab_level(sp).and_then(|l| super::ugplan::service_gear(sp, &l).map(|g| g.tag.clone())).unwrap_or_default();
    let mut called = None;
    let mut cover = None;
    let mut pad_notes = Vec::new();
    for (number, d) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(d);
        if called.is_none() {
            called = super::utilityxfmr::read(&texts, number, &gear_tag, &type_tags);
        }
        if cover.is_none() {
            cover = super::ugplan::callouts(number, &texts)
                .into_iter()
                .find(|c| c.what == "service_secondary")
                .and_then(|c| c.cover_in.map(|v| (v, format!("{}: {}", c.cite(), c.text.chars().take(120).collect::<String>()))));
        }
        if pad_notes.len() < 3 {
            pad_notes.extend(super::utilityxfmr::pad_notes(number, &texts));
        }
    }
    let called = called.ok_or(None)?;
    let p = super::utilityxfmr::propose(sp, &called, types, cover, &pad_notes).map_err(Some)?;
    sp.mep.equipment.push(p.equipment.clone());
    sp.concrete.pads.push(p.pad.clone());
    if let Some(f) = &p.feeder {
        sp.mep.feeders.push(f.clone());
    }
    Ok(p)
}

/// What [`drawn_gear_onto_plans`] did: the gear it placed (tag, where it was read), the tags whose
/// lettered or proposed place it replaced (built again), and the tags a plan draws but whose sheet
/// lines up with no level's plan.
#[derive(Default)]
pub(super) struct DrawnGearPlaced {
    pub(super) placed: Vec<String>,
    pub(super) tags: BTreeSet<String>,
    pub(super) replaced: BTreeSet<String>,
    pub(super) not_placeable: Vec<String>,
}

/// Gear the electrical plans draw (Q6437): each scheduled panel or switchboard whose label sits on
/// or beside a rectangle of a gear's proportions ([`super::gearbuild::drawn_gear`]) goes there,
/// the rectangle its footprint and the wall it touches the one its back is on, put onto its
/// level's plan by its sheet's registration as the rest of the sheet's reading was. It replaces
/// the place its lettering or its schedule's location gave (and this step's own of a run
/// before); gear placed any other way stays. A schedule's LOCATION then places only the gear no
/// plan draws.
pub(super) fn drawn_gear_onto_plans(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    rooms: &[super::gearbuild::RoomBox],
    gear: &BTreeMap<String, super::gearbuild::SubmittedGear>,
) -> DrawnGearPlaced {
    let mut out = DrawnGearPlaced::default();
    let Some(place) = place else { return out };
    // A place this step may replace: lettering, the layout of an earlier step (in the room the
    // prints call, or proposed), its own of a run before.
    let replaceable = |e: &cadaddy_walk3d::MepEquipment| {
        e.sources.get("position").map(String::as_str) == Some(super::printcond::ROOM_PANEL_POSITION)
            || super::gearbuild::laid_out(e)
            || e.sources.get("footprint").is_some_and(|f| f.starts_with(super::gearbuild::DRAWN_FOOTPRINT))
    };
    let mut todo: Vec<String> = sp
        .mep
        .panel_schedules
        .iter()
        .filter(|p| p.typical_of.is_none() && !super::panelsched::is_alternate(p))
        .map(|p| p.panel.trim().to_string())
        .filter(|t| !t.is_empty() && !sp.mep.equipment.iter().any(|e| e.tag.trim().eq_ignore_ascii_case(t) && !replaceable(e)))
        .collect();
    todo.dedup();
    if todo.is_empty() {
        return out;
    }
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let rule = super::gearbuild::DrawnRule::from_data();
    let mount_top = super::coderules::rules().into_iter().find(|r| r.id == "E-WORKSPACE").and_then(|r| r.mount_top_in).unwrap_or(78.0);
    let refs: Vec<super::printmep::SheetRef> =
        job_sheet_refs(job).into_iter().filter(|r| r.discipline.eq_ignore_ascii_case("E") && r.builds()).take(MAX_STAMP_SHEETS).collect();
    let mut made: Vec<cadaddy_walk3d::MepEquipment> = Vec::new();
    for r in &refs {
        if todo.is_empty() {
            break;
        }
        let sub = super::printmep::sheet_drawing(d, r);
        let su = super::printmep::paper_units_per_foot(&sub, r).unwrap_or(upf);
        let [x0, y0, x1, y1] = r.view.unwrap_or(r.rect);
        let inside = |p: cadaddy_geom::Vec2| p.x >= x0.min(x1) && p.x <= x0.max(x1) && p.y >= y0.min(y1) && p.y <= y0.max(y1);
        let sheet = super::gearbuild::GearSheet {
            number: r.number.clone(),
            texts: cadaddy_mepfix::sheet_facts::texts_with_tags(&sub).into_iter().filter(|t| inside(t.at)).collect(),
            outlines: super::schedequip::plan_outlines(&sub),
            segments: super::gridtable::segments(&sub),
            upf: su,
        };
        // A sheet left at paper size: its reading scaled to the job's units about its corner.
        let k = upf / su;
        let to_drawing = |p: [f64; 2]| [x0 + (p[0] - x0) * k, y0 + (p[1] - y0) * k];
        let mut levels = vec![r.level.clone()];
        for l in &r.levels {
            if !levels.iter().any(|x| x.eq_ignore_ascii_case(l)) {
                levels.push(l.clone());
            }
        }
        for dg in super::gearbuild::drawn_gear(&todo, &sheet, &rule) {
            let (a, b) = (to_drawing(dg.min), to_drawing(dg.max));
            let onto = levels.iter().find_map(|code| {
                let level = super::printmep::level_name(code);
                let sim = place(a, &level)?;
                let (p, q) = (sim.apply(a), sim.apply(b));
                let (min, max) = ([p[0].min(q[0]), p[1].min(q[1])], [p[0].max(q[0]), p[1].max(q[1])]);
                let mid = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
                // The level whose plan it lands on, else the sheet's.
                let by_region = sp.levels.iter().find(|l| {
                    l.region
                        .is_some_and(|g| mid[0] >= g[0].min(g[2]) && mid[0] <= g[0].max(g[2]) && mid[1] >= g[1].min(g[3]) && mid[1] <= g[1].max(g[3]))
                });
                let name =
                    by_region.or_else(|| sp.levels.iter().find(|l| same_level_name(&l.name, &level))).map_or(level.clone(), |l| l.name.clone());
                Some((name, min, max))
            });
            let Some((level, min, max)) = onto else {
                out.not_placeable.push(format!("{} ({})", dg.tag, dg.sheet));
                continue;
            };
            let mid = cadaddy_geom::Vec2::new((min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0);
            let back = super::gearbuild::room_outline_on_plan(rooms, &level, None, mid)
                .and_then(|o| super::gearbuild::back_against(min, max, &o, (max[0] - min[0]).max(max[1] - min[1]).max(upf)));
            let schedule = sp.mep.panel_schedules.iter().find(|p| p.panel.trim().eq_ignore_ascii_case(&dg.tag));
            let g = gear.get(&dg.tag).or_else(|| gear.iter().find(|(k, _)| k.eq_ignore_ascii_case(&dg.tag)).map(|(_, v)| v));
            let e = super::gearbuild::drawn_equipment(&dg, &level, min, max, back, schedule, g, &rule, mount_top);
            out.placed.push(format!("{} ({})", e.tag, e.sources.get("position").cloned().unwrap_or_default()));
            todo.retain(|t| !t.eq_ignore_ascii_case(&dg.tag));
            out.not_placeable.retain(|t| !t.starts_with(&format!("{} (", dg.tag)));
            made.push(e);
        }
    }
    out.tags = made.iter().map(|e| e.tag.trim().to_ascii_uppercase()).collect();
    sp.mep.equipment.retain(|e| {
        let gone = out.tags.contains(&e.tag.trim().to_ascii_uppercase()) && replaceable(e);
        if gone {
            out.replaced.insert(e.tag.trim().to_ascii_uppercase());
        }
        !gone
    });
    sp.mep.equipment.extend(made);
    out
}

/// Where the electrical sheets (`pages`: riser and one-line labels, plan and sheet notes) call
/// each panel the schedules list and the plans don't draw: upper case tag → the calls, in page
/// order ([`super::gearbuild::called_in_texts`]).
pub(super) fn called_gear_locations(
    sp: &cadaddy_walk3d::BuildingSpec,
    pages: &[(String, cadaddy_doc::Drawing)],
) -> BTreeMap<String, Vec<super::gearbuild::CalledAt>> {
    let tags: Vec<String> = sp
        .mep
        .panel_schedules
        .iter()
        .filter(|p| p.typical_of.is_none() && !sp.mep.equipment.iter().any(|e| e.tag.eq_ignore_ascii_case(&p.panel)))
        .map(|p| p.panel.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();
    let mut out: BTreeMap<String, Vec<super::gearbuild::CalledAt>> = BTreeMap::new();
    if tags.is_empty() {
        return out;
    }
    for (number, page) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(page);
        let what = if super::onelinegear::is_diagram(&texts) { "riser or one-line label" } else { "sheet note" };
        for (k, c) in super::gearbuild::called_in_texts(&texts, number, what, &tags) {
            out.entry(k).or_default().push(c);
        }
    }
    out
}

pub(super) fn gear_step(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    result: &mut Value,
) -> crate::Result<()> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    // No panel schedule and no one-line: no gear to build (a one-line alone still has its service).
    if sp.mep.panel_schedules.is_empty() && !pages.iter().any(|(_, d)| super::onelinegear::is_diagram(&cadaddy_mepfix::sheet_facts::texts(d))) {
        return Ok(());
    }
    let (tags, types, unsized_rows, type_tags, incoming, gear, inferred_boxes, rooms) = gear_gear_read(s, job, pages, &mut sp)?;
    let mut rooms = rooms;
    rooms.extend(building_outlines(s.doc()?, &sp));
    // The schedules' breakers left to the one-line (`OL`): the one-line's breaker and feeder.
    let mut feeds: Vec<super::equipsub::OnelineLoad> = Vec::new();
    for (_, d) in pages {
        for f in super::equipsub::oneline_loads(&cadaddy_mepfix::sheet_facts::texts(d), &[], &type_tags) {
            if !feeds.iter().any(|x| x.tag.eq_ignore_ascii_case(&f.tag)) {
                feeds.push(f);
            }
        }
    }
    let from_oneline = super::panelsched::fill_from_oneline(&mut sp, &feeds, &types);
    // Gear the plans draw goes where they draw it (its lettering's or schedule's place replaced).
    let drawn = drawn_gear_onto_plans(s.doc()?, job, &mut sp, place, &rooms, &gear);
    if !drawn.placed.is_empty() || !drawn.not_placeable.is_empty() {
        result["gear_drawn"] = json!({"placed": drawn.placed, "replaced": drawn.replaced, "not_placeable": drawn.not_placeable});
    }
    // Gear the plans already locate takes its box from its submittal.
    let mut resized: BTreeSet<String> = BTreeSet::new();
    {
        let work = super::coderules::rules().into_iter().find(|r| r.id == "E-WORKSPACE").unwrap_or_default();
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        for e in sp.mep.equipment.iter_mut() {
            if let Some(g) = gear.get(&e.tag)
                && super::gearbuild::take_submitted_size(e, g, &work, upf)
            {
                resized.insert(e.tag.to_ascii_uppercase());
            }
        }
    }
    // A panel its lettering put in a crossing wall stands clear of it.
    let mut slid: BTreeSet<String> = drawn.replaced.clone();
    {
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        let (walls, wall_types) = (sp.walls.clone(), sp.wall_types.clone());
        for e in sp.mep.equipment.iter_mut() {
            if super::gearbuild::clear_of_crossing_walls(e, &walls, &wall_types, upf) {
                slid.insert(e.tag.to_ascii_uppercase());
            }
        }
    }
    // Where the electrical sheets call the panels the plans don't draw (riser and one-line
    // labels, notes), after each schedule's own location (Q6513).
    let called = called_gear_locations(&sp, pages);
    let planned = super::gearbuild::plan(&sp, &types, &incoming, &gear, &rooms, &called);
    let mut new_tags: BTreeSet<String> = planned.equipment.iter().map(|e| e.tag.to_ascii_uppercase()).collect();
    new_tags.extend(drawn.tags.iter().cloned());
    new_tags.extend(resized.iter().cloned());
    new_tags.extend(slid.iter().cloned());
    let zones = planned.zones.clone();
    let placed: Vec<String> =
        planned.equipment.iter().map(|e| format!("{} ({})", e.tag, e.sources.get("position").cloned().unwrap_or_default())).collect();
    // Laid out in the room the prints call (the documents' room), and proposed (no print locates it).
    let by_status = |st: &str| -> Vec<String> {
        planned.equipment.iter().filter(|e| e.sources.get("status").is_some_and(|x| x.eq_ignore_ascii_case(st))).map(|e| e.tag.clone()).collect()
    };
    let (located, proposed) = (by_status(super::gearbuild::LOCATED), by_status(super::gearbuild::PROPOSED));
    sp.mep.equipment.extend(planned.equipment);
    // Its gear submittal's catalog parts are each panel's product (Q6591), laid out here or
    // drawn; a typical schedule's on each panel of its type.
    let catalogued = super::gearbuild::take_catalog(&mut sp, &gear);
    if catalogued > 0 {
        result["gear_catalogued"] = json!(catalogued);
    }
    // A panel only lettered or proposed, with no working space where that puts it, takes a face
    // in its room that has it.
    let (refaced, legs_moved) = panels_onto_clear_faces(s.doc()?, &mut sp, &rooms);
    if !refaced.is_empty() {
        let tags: Vec<String> = refaced.iter().take(12).cloned().collect();
        s.echo(format!("  panels moved to a wall face with their working space: {} ({})", refaced.len(), tags.join(", ")));
    }
    if legs_moved > 0 {
        s.echo(format!("  inferred fixture legs moved out of the equipment boxes they stood in: {legs_moved}"));
        result["fixture_legs_moved_off_gear"] = json!(legs_moved);
    }
    slid.extend(refaced.iter().cloned());
    new_tags.extend(refaced);
    // The one-line's feeders replace those read the same way before (a rerun).
    sp.mep.feeders.retain(|f| !f.source.contains("one-line tag"));
    let feeders = planned.feeders.len();
    sp.mep.feeders.extend(planned.feeders);
    // The one-line's own gear (Q6359): meter sockets, disconnects, gutters, transformers,
    // controls and the grounding electrodes, beside the gear they feed, and the feeders between
    // them by their tags. A rerun replaces what an earlier one laid out.
    let old_oneline: BTreeSet<String> =
        sp.mep.equipment.iter().filter(|e| super::onelinegear::is_oneline(e)).map(|e| e.tag.to_ascii_uppercase()).collect();
    sp.mep.equipment.retain(|e| !super::onelinegear::is_oneline(e));
    if let Some(g) = sp.mep.grounding.as_mut() {
        g.electrodes.retain(|e| !super::onelinegear::is_oneline_electrode(e));
    }
    let oneline = super::onelinegear::build_into(&mut sp, pages, &types, &unsized_rows);
    let oneline_tags: BTreeSet<String> = oneline.gear.iter().map(|t| t.to_ascii_uppercase()).collect();
    new_tags.extend(oneline_tags.iter().cloned());
    let feeders = feeders + oneline.feeders;
    // The utility's transformer the one-line names, on its pad outside the building, and its
    // service feeder to the service gear (Q6307); a rerun replaces the earlier one.
    let old_site: BTreeSet<String> = sp.mep.equipment.iter().filter(|e| super::utilityxfmr::is_site(e)).map(|e| e.tag.to_ascii_uppercase()).collect();
    sp.mep.equipment.retain(|e| !super::utilityxfmr::is_site(e));
    sp.concrete.pads.retain(|p| !old_site.contains(&p.equipment.trim().to_ascii_uppercase()));
    let service = utility_service(&mut sp, pages, &types);
    // The utility's service conductors land on the first piece of the service the one-line
    // draws (a CT cabinet, a meter ahead of the service gear), not past it to the gear (Q6359):
    // from there the one-line's own pieces carry the line on.
    if let Some(f) = service.as_ref().ok().and_then(|p| p.feeder.as_ref())
        && let Some((piece, _)) = oneline.entries.iter().find(|(_, t)| t.eq_ignore_ascii_case(&f.tag))
        && let Some(x) = sp.mep.feeders.iter_mut().rev().find(|x| x.tag == f.tag && x.from == f.from && x.to == f.to)
    {
        x.source = format!("{}; lands on {piece}, the first piece of the service the one-line draws (it carries the line on to {})", x.source, x.to);
        x.to = piece.clone();
        x.to_point = "line".into();
    }
    let site_tags: BTreeSet<String> =
        sp.mep.equipment.iter().filter(|e| super::utilityxfmr::is_site(e)).map(|e| e.tag.to_ascii_uppercase()).collect();
    new_tags.extend(site_tags.iter().cloned());
    let feeders = feeders + usize::from(service.as_ref().is_ok_and(|p| p.feeder.is_some()));
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    // The new gear built, then moved as the build moved its level to stack it. What took its
    // submittal's box is built again.
    let (site_pads, review) = gear_built(
        s,
        job,
        &mut sp,
        &drawn,
        feeders,
        from_oneline,
        &gear,
        &incoming,
        &inferred_boxes,
        &located,
        &new_tags,
        &old_oneline,
        &old_site,
        &oneline,
        &placed,
        &planned.unplaced,
        &proposed,
        &resized,
        &rooms,
        &site_tags,
        &slid,
        &type_tags,
        &types,
    )?;
    gear_findings(
        s,
        job,
        result,
        &mut sp,
        &service,
        feeders,
        &inferred_boxes,
        &located,
        &oneline,
        &placed,
        &planned.unplaced,
        &planned.room_issues,
        &proposed,
        &resized,
        &review,
        &rooms,
        &site_pads,
        &slid,
        &zones,
    )?;
    equipment_step(s, job, pages, &types, &tags, result)
}

/// The gear the documents give: the feeder types and their unsized rows, the incoming feeds, the
/// submitted gear, the gear wanted and its boxes inferred, the rooms gear goes in (a step of
/// [`gear_step`]).
pub(super) fn gear_gear_read(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    sp: &mut cadaddy_walk3d::BuildingSpec,
) -> Result<(
    Vec<String>,
    Vec<super::gearbuild::FeederType>,
    Vec<String>,
    Vec<String>,
    BTreeMap<String, String>,
    BTreeMap<String, super::gearbuild::SubmittedGear>,
    Vec<String>,
    Vec<super::gearbuild::RoomBox>,
)> {
    let tags: Vec<String> = sp.mep.panel_schedules.iter().map(|p| p.panel.clone()).collect();
    let mut types: Vec<super::gearbuild::FeederType> = Vec::new();
    // Rows the feeder schedule prints unsized (`XX`): a feeder tagged so is a review question.
    let mut unsized_rows: Vec<String> = Vec::new();
    // A symbol's tag (a feeder tag the PDF import kept as its attribute) is read as printed.
    for (number, d) in pages {
        let (rows, no_size) = super::gearbuild::feeder_rows(&cadaddy_mepfix::sheet_facts::texts_with_tags(d), number);
        for f in rows {
            if !types.iter().any(|t| t.tag.eq_ignore_ascii_case(&f.tag)) {
                types.push(f);
            }
        }
        for u in no_size {
            if !unsized_rows.iter().any(|x| x.eq_ignore_ascii_case(&u)) {
                unsized_rows.push(u);
            }
        }
    }
    let type_tags: Vec<String> = types.iter().map(|t| t.tag.clone()).collect();
    let mut incoming: BTreeMap<String, String> = BTreeMap::new();
    for (_, d) in pages {
        for (k, v) in super::gearbuild::oneline_incoming(&cadaddy_mepfix::sheet_facts::texts_with_tags(d), &tags, &type_tags) {
            incoming.entry(k).or_insert(v);
        }
    }
    let mut gear: BTreeMap<String, super::gearbuild::SubmittedGear> = BTreeMap::new();
    // The gear submittals read (file, name, text): their drawing pages are read again by position.
    let mut read_files: Vec<(String, String, String)> = Vec::new();
    for f in super::submittals::pdf_files(&job.submittals).into_iter().take(MAX_GEAR_SUBMITTALS) {
        let name = std::path::Path::new(&f).file_stem().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string());
        let up = name.to_ascii_uppercase();
        if !cadaddy_mepfix::wordrules::words("equipment.gear_submittal_words").iter().any(|w| up.contains(w)) {
            continue;
        }
        let Ok(text) =
            crate::readfile::read(&f).map_err(|e| e.to_string()).and_then(|b| super::spec_import::pdf_text(&b, &f).map_err(|e| e.to_string()))
        else {
            continue;
        };
        super::gearbuild::merge_submitted(&mut gear, super::gearbuild::submittal_gear(&text, &tags, &name));
        read_files.push((f.clone(), name, text));
    }
    // Gear the text gives no size for: its elevation drawing (a page naming it and its sections),
    // read by position; else an agent's answer; else a question for the agent.
    let wanted: Vec<String> = sp
        .mep
        .panel_schedules
        .iter()
        .filter(|p| {
            p.typical_of.is_none() && !super::panelsched::is_alternate(p) && !sp.mep.equipment.iter().any(|e| e.tag.eq_ignore_ascii_case(&p.panel))
        })
        .map(|p| p.panel.clone())
        .filter(|t| gear.get(t).is_none_or(|g| g.size_in == [0.0; 3]))
        .collect();
    let read_pdf = super::file::io().and_then(|h| h.read_pdf);
    let mut looked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for tag in &wanted {
        let up = tag.to_ascii_uppercase();
        'files: for (f, name, text) in &read_files {
            for page in text.split("--- page ").skip(1) {
                let n: u32 = page.split_whitespace().next().and_then(|n| n.parse().ok()).unwrap_or(0);
                let words: Vec<String> = page.split(|c: char| !(c.is_ascii_alphanumeric() || c == '#')).map(str::to_ascii_uppercase).collect();
                if n == 0 || !words.iter().any(|w| w == "SECTION#") || !words.contains(&up) {
                    continue;
                }
                looked.entry(tag.clone()).or_default().push(format!("{name} p.{n}"));
                let Some(read) = read_pdf else { continue };
                let Ok(bytes) = crate::readfile::read(f) else { continue };
                let Ok((d, _)) = read(&bytes, &json!({"page": n, "text": true, "images": false})) else { continue };
                if let Some(e) = super::gearbuild::elevation_at(&cadaddy_mepfix::sheet_facts::texts(&d)) {
                    let g = gear.entry(tag.clone()).or_default();
                    g.size_in = e.size_in;
                    g.top_plate_in = e.top_plate_in;
                    g.bottom_plate_in = e.bottom_plate_in;
                    if g.kind.is_empty() {
                        g.kind = e.kind;
                    }
                    g.source = format!("{name} p.{n} (elevation drawing)");
                    break 'files;
                }
            }
        }
    }
    for tag in &wanted {
        if gear.get(tag).is_some_and(|g| g.size_in != [0.0; 3]) {
            continue;
        }
        // An agent's answer to an earlier question.
        if let Some(a) = job
            .rules
            .iter()
            .find(|r| r.key == format!("gear:{}", tag.to_ascii_uppercase()))
            .and_then(|r| serde_json::from_str::<Value>(&r.value).ok())
        {
            let n = |k: &str| a.get(k).and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0);
            let pair = |k: &str| a.get(k).and_then(Value::as_array).and_then(|v| Some([v.first()?.as_f64()?, v.get(1)?.as_f64()?]));
            if let (Some(h), Some(w), Some(dp)) = (n("height_in"), n("width_in"), n("depth_in")) {
                let g = gear.entry(tag.clone()).or_default();
                g.size_in = [h, w, dp];
                g.top_plate_in = pair("top_entry_in").or(g.top_plate_in);
                g.bottom_plate_in = pair("bottom_entry_in").or(g.bottom_plate_in);
                if let Some(feed) = a.get("feed").and_then(Value::as_str) {
                    g.feed = feed.to_ascii_lowercase();
                }
                g.source = "an agent's reading of the submittal (job answer)".into();
                continue;
            }
        }
        // A gear submittal the job has may still hold it: asked (the inferred box stands meanwhile).
        if !read_files.is_empty() {
            gear_question(job, tag, looked.get(tag).cloned().unwrap_or_default(), &read_files.iter().map(|(_, n, _)| n.clone()).collect::<Vec<_>>());
        }
    }
    // A panel no submittal sizes is still built (Q6359): its schedule's rating and circuits give
    // the typical enclosure (rules data, inferred); a submittal replaces it.
    let mut inferred_boxes: Vec<String> = Vec::new();
    for tag in &wanted {
        if gear.get(tag).is_some_and(|g| g.size_in.iter().all(|v| *v > 0.0)) {
            continue;
        }
        let Some(b) = sp.mep.panel_schedules.iter().find(|p| p.panel.eq_ignore_ascii_case(tag)).and_then(super::onelinegear::panel_box) else {
            continue;
        };
        let g = gear.entry(tag.clone()).or_default();
        g.size_in = b.size_in;
        if g.kind.is_empty() {
            g.kind = b.kind;
        }
        g.source = b.source;
        inferred_boxes.push(tag.clone());
    }
    let rooms: Vec<super::gearbuild::RoomBox> = {
        let d = s.doc()?;
        let offsets: BTreeMap<cadaddy_doc::Handle, cadaddy_geom::Vec2> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .map(|e| (e.handle, super::bspec::stacked_by(e)))
            .collect();
        let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
        let doors: Vec<(String, cadaddy_geom::Vec2, f64)> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("door"))
            .filter_map(|e| {
                let (lo, hi) = super::fieldview::mesh_box(e)?;
                let at = cadaddy_geom::Vec2::new((lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0);
                Some((super::bspec::made_level(e).unwrap_or_default(), at, (hi[0] - lo[0]).max(hi[1] - lo[1])))
            })
            .take(MAX_DOORS_FOR_GEAR)
            .collect();
        super::bspec::room_elements(d)
            .into_iter()
            .map(|r| super::gearbuild::RoomBox {
                offset: offsets.get(&r.handle).copied().unwrap_or(cadaddy_geom::Vec2::ZERO),
                doors: doors
                    .iter()
                    .filter(|(l, at, _)| l.eq_ignore_ascii_case(&r.level) && super::gearbuild::on_walls(&r.outline, *at, upf))
                    .map(|(_, at, w)| (*at, *w))
                    .collect(),
                level: r.level,
                number: r.number.unwrap_or_default(),
                name: r.name,
                outline: r.outline,
                building: false,
            })
            .collect::<Vec<_>>()
    };
    Ok((tags, types, unsized_rows, type_tags, incoming, gear, inferred_boxes, rooms))
}

/// The gear built into the model: what the step made before taken out, the gear, pads and
/// feeders laid, the progress line and the one-line's findings (a step of [`gear_step`]).
pub(super) fn gear_built(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    drawn: &DrawnGearPlaced,
    feeders: usize,
    from_oneline: usize,
    gear: &BTreeMap<String, super::gearbuild::SubmittedGear>,
    incoming: &BTreeMap<String, String>,
    inferred_boxes: &[String],
    located: &[String],
    new_tags: &BTreeSet<String>,
    old_oneline: &BTreeSet<String>,
    old_site: &BTreeSet<String>,
    oneline: &super::onelinegear::Outcome,
    placed: &[String],
    planned_unplaced: &[(String, String)],
    proposed: &[String],
    resized: &BTreeSet<String>,
    rooms: &[super::gearbuild::RoomBox],
    site_tags: &BTreeSet<String>,
    slid: &BTreeSet<String>,
    type_tags: &[String],
    types: &[super::gearbuild::FeederType],
) -> Result<(Value, Value)> {
    let d = s.doc_mut()?;
    let stale: Vec<cadaddy_doc::Handle> = d
        .model
        .iter()
        .filter(|e| super::bimlook::made_tag(e, key::KIND) == Some("equipment"))
        .filter(|e| {
            super::bimlook::made_tag(e, "tag").is_some_and(|t| {
                let t = t.trim().to_ascii_uppercase();
                resized.contains(&t) || slid.contains(&t) || old_site.contains(&t) || site_tags.contains(&t) || old_oneline.contains(&t)
            })
        })
        .map(|e| e.handle)
        .collect();
    for h in &stale {
        d.model.remove(*h);
    }
    super::tradeatoms::drop_hosted(d, &stale);
    // The site gear's pads: the earlier ones go, the new ones are built (the build made the
    // others with the model).
    let pad_ids: BTreeSet<String> = old_site.iter().chain(site_tags).map(|t| format!("PAD-{t}")).collect();
    let old_pads: Vec<cadaddy_doc::Handle> = d
        .model
        .iter()
        .filter(|e| super::bimlook::made_tag(e, "tag").is_some_and(|t| pad_ids.contains(&t.trim().to_ascii_uppercase())))
        .map(|e| e.handle)
        .collect();
    for h in old_pads {
        d.model.remove(h);
    }
    let mut pads_only =
        cadaddy_walk3d::BuildingSpec { units_per_foot: sp.units_per_foot, levels: sp.levels.clone(), ..cadaddy_walk3d::BuildingSpec::default() };
    pads_only.mep.equipment = sp.mep.equipment.iter().filter(|e| super::utilityxfmr::is_site(e)).cloned().collect();
    pads_only.mep.feeders = sp.mep.feeders.iter().filter(|f| site_tags.contains(&f.from.trim().to_ascii_uppercase())).cloned().collect();
    pads_only.concrete.pads = sp.concrete.pads.iter().filter(|p| site_tags.contains(&p.equipment.trim().to_ascii_uppercase())).cloned().collect();
    let top = d.model.iter().map(|e| e.handle.0).max().unwrap_or(0);
    let site_pads = if pads_only.concrete.pads.is_empty() { Value::Null } else { super::concrete::build(d, &pads_only) };
    let pad_parts: Vec<cadaddy_doc::Handle> = d.model.iter().filter(|e| e.handle.0 > top).map(|e| e.handle).collect();
    let mut built = super::mep::build_equipment(d, sp, Some(new_tags));
    built.extend(pad_parts);
    for h in built {
        let level = d.model.iter().find(|e| e.handle == h).and_then(|e| super::bspec::made_level(e));
        let off = level.and_then(|l| rooms.iter().find(|r| r.level.eq_ignore_ascii_case(&l)).map(|r| r.offset)).unwrap_or(cadaddy_geom::Vec2::ZERO);
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            let _ = d.modify_entity(h, |e| {
                e.kind.transform(&m);
                e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
            });
        }
    }
    s.touch();
    // Pipe and duct through the dedicated space of the gear laid out or moved here: offset past
    // it as the build does for the rest, those runs built again.
    gear_space_after_layout(s, job, sp, new_tags)?;
    // The gear checked against what lands on it; each failure an RFI.
    let review = s.execute("gear.review", &json!({})).unwrap_or_else(|e| json!({"error": e.to_string()}));
    let findings: Vec<&Value> = review.get("findings").and_then(Value::as_array).into_iter().flatten().collect();
    let line = format!(
        "  electrical gear: feeder types {} ({}); one-line feeds {}; schedule circuits given the one-line's breaker/feeder {from_oneline}; gear submittals give {} panels; at their plan symbols {}: {}; laid out {} ({} where the prints call them, {} proposed): {}; feeders {feeders}; unplaced {:?}; gear review: {} findings",
        types.len(),
        type_tags.join(", "),
        incoming.len(),
        gear.len(),
        drawn.placed.len(),
        drawn.placed.join("; "),
        placed.len(),
        located.len(),
        proposed.len(),
        placed.join("; "),
        planned_unplaced,
        findings.len()
    );
    report_progress(s, json!({"step": "electrical gear"}), &line);
    s.echo(line);
    if !inferred_boxes.is_empty() || !oneline.sheets.is_empty() {
        let kinds: Vec<String> = oneline.by_kind.iter().map(|(k, n)| format!("{k} {n}")).collect();
        let l = format!(
            "  gear without a submittal: {} panels boxed by their rating and circuits (inferred: {}); one-line gear ({}): {} pieces ({}), {} feeders ({} carrying the conductors coming in), {} connections unsized ({} built by code for their gear's rating), {} for review; labels on no line of the one-line, not built: {:?}",
            inferred_boxes.len(),
            inferred_boxes.join(", "),
            oneline.sheets.join(", "),
            oneline.gear.len() + oneline.electrodes.len(),
            kinds.join(", "),
            oneline.feeders,
            oneline.continued,
            oneline.no_size.len(),
            oneline.code_sized.len(),
            oneline.review.len(),
            oneline.skipped
        );
        report_progress(s, json!({"step": "electrical gear"}), &l);
        s.echo(l);
    }
    if !oneline.no_size.is_empty() {
        let list: Vec<String> = oneline
            .no_size
            .iter()
            .take(12)
            .map(|(f, t, tag)| {
                let printed = if tag.is_empty() { format!("{f} to {t} (no tag)") } else { format!("{f} to {t} (tagged {tag})") };
                match oneline.code_sized.iter().find(|c| c.0 == *f && c.1 == *t) {
                    Some(c) => format!("{printed}, built by code as {} (inferred)", c.3),
                    None => format!("{printed}, not built: no rating to size it by, or more than one set of the code tables carries (the engineer sizes parallel sets)"),
                }
            })
            .collect();
        let r = super::onelinegear::rules();
        let basis = if oneline.code_sized.is_empty() { r.unsized_source.clone() } else { format!("{}; {}", r.unsized_source, r.code_size_source) };
        job.add_finding(
            StageName::BimBuild,
            &format!("{} feeders on the one-line are unsized: {}", oneline.no_size.len(), list.join("; ")),
            &basis,
            2,
            vec!["Confirm each one built by code, or give its conductors, ground and conduit (a feeder schedule row for its tag)".into()],
            None,
            false,
        );
    }
    if !oneline.review.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("One-line gear not placed: {}", oneline.review.iter().take(8).cloned().collect::<Vec<_>>().join("; ")),
            "the one-line calls for it but no plan draws it and the model has no gear to set it beside: it is listed, not built at a stand-in place (fix-unplaced-equipment-parked-outside)",
            2,
            vec!["Locate it on the plans (or add the gear it stands beside), then build again".into()],
            None,
            false,
        );
    }
    Ok((site_pads, review))
}

/// The utility service and the gear's findings: resized and slid gear, the review's entry and
/// working-space checks, the zones, the electrodes, and the step's result (a step of
/// [`gear_step`]).
pub(super) fn gear_findings(
    s: &mut Session,
    job: &mut GuidedJob,
    result: &mut Value,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    service: &std::result::Result<super::utilityxfmr::Proposed, Option<String>>,
    feeders: usize,
    inferred_boxes: &[String],
    located: &[String],
    oneline: &super::onelinegear::Outcome,
    placed: &[String],
    planned_unplaced: &[(String, String)],
    planned_room_issues: &[String],
    proposed: &[String],
    resized: &BTreeSet<String>,
    review: &Value,
    rooms: &[super::gearbuild::RoomBox],
    site_pads: &Value,
    slid: &BTreeSet<String>,
    zones: &[super::gearbuild::Zone],
) -> Result<()> {
    // The review's findings (read again from the review the build made).
    let findings: Vec<&Value> = review.get("findings").and_then(Value::as_array).into_iter().flatten().collect();
    match &service {
        Ok(p) => {
            let e = &p.equipment;
            let feeder = p.feeder.as_ref().map_or_else(
                || format!("no service feeder: {}", p.no_feeder.clone().unwrap_or_default()),
                |f| {
                    format!(
                        "service feeder {} {}→{}: ({}) {}\" with {} x {} {} each",
                        f.tag,
                        f.from,
                        f.to,
                        f.conduits,
                        f.conduit_in,
                        f.phases + f.neutrals,
                        f.size,
                        f.material
                    )
                },
            );
            s.echo(format!(
                "  utility transformer: {} on {} (proposed outside the building, {}), {}; pad {}; {feeder}",
                e.tag,
                e.level,
                e.properties.get("SERVICE LENGTH").cloned().unwrap_or_default(),
                e.properties.get("KVA").map(|k| k.split(" (").next().unwrap_or_default().to_string()).unwrap_or_default(),
                if site_pads.is_null() {
                    "not built".to_string()
                } else {
                    format!("built ({} element)", site_pads.get("concrete").cloned().unwrap_or(Value::Null))
                }
            ));
            result["utility_transformer"] = json!({
                "tag": e.tag, key::LEVEL: e.level, "kva": e.properties.get("KVA"), "service_ft": p.service_ft,
                "feeder": p.feeder.as_ref().map(|f| json!({"tag": f.tag, "conduits": f.conduits, "conduit_in": f.conduit_in, "size": f.size, "material": f.material})),
                "no_feeder": p.no_feeder,
            });
            if let Some(why) = &p.no_feeder {
                job.add_finding(
                    StageName::BimBuild,
                    &format!(
                        "Service from {} to {}: conduits and conductors not read",
                        e.tag,
                        e.properties.get("FEEDS").cloned().unwrap_or_default()
                    ),
                    why,
                    2,
                    vec!["Give the service entrance conductors and conduits (the feeder schedule's row for the one-line's tag)".into()],
                    None,
                    false,
                );
            }
        }
        Err(Some(why)) => {
            s.echo(format!("  utility transformer: called by the one-line but not placed: {why}"));
            job.add_finding(
                StageName::BimBuild,
                "The utility transformer the one-line calls is not in the model",
                why,
                2,
                vec!["Place the service gear on the slab level (or locate the transformer) and run the job again".into()],
                None,
                false,
            );
        }
        Err(None) => {}
    }
    if !resized.is_empty() {
        s.echo(format!("  gear the plans locate, its box from its submittal: {}", resized.iter().cloned().collect::<Vec<_>>().join(", ")));
    }
    if !slid.is_empty() {
        s.echo(format!("  panels slid clear of a crossing wall: {} ({})", slid.len(), slid.iter().take(12).cloned().collect::<Vec<_>>().join(", ")));
    }
    if !planned_room_issues.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Electrical rooms the proposed gear layout can't satisfy",
            &planned_room_issues.join("; "),
            2,
            vec!["Change the room or the gear: the layout is proposed".into()],
            None,
            false,
        );
    }
    for f in findings.iter().take(MAX_QUESTIONS_PER_STAGE) {
        let msg = f.get("message").and_then(Value::as_str).unwrap_or_default();
        let fix = f.get("fix").and_then(Value::as_str).unwrap_or_default();
        job.add_finding(
            StageName::BimBuild,
            &format!("Gear {}: {msg}", f.get("gear").and_then(Value::as_str).unwrap_or_default()),
            "gear.check against the feeders that land on it",
            2,
            vec![fix.to_string()],
            None,
            false,
        );
    }
    // Raceways a can's plate can't take: a wireway built over it (proposed), its basis on it.
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let space_rule = super::coderules::rules().into_iter().find(|r| r.sets == "working_space").unwrap_or_default();
    let mut wireways = Vec::new();
    for f in findings.iter().filter(|f| f.get("check").and_then(Value::as_str) == Some("entry")) {
        let gear_tag = f.get("gear").and_then(Value::as_str).unwrap_or_default();
        let sq_in =
            |v: Option<&str>| v.and_then(|t| t.split(',').next_back()).and_then(|t| t.trim().trim_end_matches("sq in").trim().parse::<f64>().ok());
        let message = f.get("message").and_then(Value::as_str).unwrap_or_default();
        let need = sq_in(f.get("needed").and_then(Value::as_str));
        let usable = message.split("sq in usable").next().and_then(|t| t.rsplit(',').next()).and_then(|t| t.trim().parse::<f64>().ok());
        let g = sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(gear_tag));
        if let (Some(g), Some(need), Some(usable)) = (g, need, usable)
            && let Some(mut w) = super::gearbuild::wireway_for(g, need, usable, upf, &space_rule)
        {
            super::gearbuild::wireway_clear_of_walls(&mut w, g, &sp.walls, &sp.wall_types, upf);
            job.add_finding(
                StageName::BimBuild,
                &format!("Gear {gear_tag}: {} built above it (proposed)", w.properties.get("CORRECTED_VALUE").cloned().unwrap_or_default()),
                &format!("{} [{}]", w.properties.get("CORRECTION_REASON").cloned().unwrap_or_default(), space_rule.wireway_cite),
                2,
                vec!["Or a larger enclosure, a pull section, or splitting the feed: the design value is on the object".into()],
                None,
                false,
            );
            wireways.push(w);
        }
    }
    // The working spaces and wireways drawn, moved as the build moved their level.
    let wireway_tags: BTreeSet<String> = wireways.iter().map(|w| w.tag.to_ascii_uppercase()).collect();
    sp.mep.equipment.retain(|e| !wireway_tags.contains(&e.tag.to_ascii_uppercase()));
    sp.mep.equipment.extend(wireways);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    let d = s.doc_mut()?;
    let offset_of = |l: &str| rooms.iter().find(|r| r.level.eq_ignore_ascii_case(l)).map_or(cadaddy_geom::Vec2::ZERO, |r| r.offset);
    for h in super::mep::build_equipment(d, sp, Some(&wireway_tags)) {
        let off =
            d.model.iter().find(|e| e.handle == h).and_then(|e| super::bspec::made_level(e)).map_or(cadaddy_geom::Vec2::ZERO, |l| offset_of(&l));
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            let _ = d.modify_entity(h, |e| {
                e.kind.transform(&m);
                e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
            });
        }
    }
    const ZONE_LAYER: &str = "3D-Working-Space";
    if !zones.is_empty() {
        super::mep::ensure_layer(d, ZONE_LAYER, 4);
    }
    for z in zones {
        let Some(level) = sp.level(&z.level) else { continue };
        let off = offset_of(&z.level);
        let (z0, z1) = (level.elevation_ft * upf, (level.elevation_ft + z.height_ft) * upf);
        let mid = (z.min[1] + z.max[1]) / 2.0 + off.y;
        let (a, b) = (cadaddy_geom::Vec2::new(z.min[0] + off.x, mid), cadaddy_geom::Vec2::new(z.max[0] + off.x, mid));
        let mut m = super::wallgen::empty_mesh();
        super::wallgen::add_box(&mut m, a, b, z.max[1] - z.min[1], z0, z1);
        if !m.faces.is_empty() {
            let common = cadaddy_doc::Common { layer: ZONE_LAYER.into(), ..cadaddy_doc::Common::default() };
            d.add(&cadaddy_doc::Space::Model, common, cadaddy_doc::EntityKind::Mesh(m))?;
        }
    }
    s.touch();
    // The one-line's electrodes' conductors routed from the service gear.
    if !oneline.electrodes.is_empty() {
        match s.execute("grounding.route", &json!({})) {
            Ok(v) => result["gear_grounding"] = v,
            Err(e) => result["gear_grounding_error"] = json!(e.to_string()),
        }
    }
    result["gear"] = json!({
        "placed": placed, "located": located, "proposed": proposed, "feeders": feeders, "unplaced": planned_unplaced, "review": review,
        "inferred_boxes": inferred_boxes,
        "oneline": {
            "sheets": oneline.sheets, "gear": oneline.gear, "electrodes": oneline.electrodes, "by_kind": oneline.by_kind,
            "feeders": oneline.feeders, "continued": oneline.continued,
            "unsized": oneline.no_size.iter().map(|(f, t, tag)| json!({"from": f, "to": t, "tag": tag})).collect::<Vec<_>>(),
            "sized_by_code": oneline.code_sized.iter().map(|(f, t, tag, m)| json!({"from": f, "to": t, "tag": tag, "makeup": m, "provenance": "inferred"})).collect::<Vec<_>>(),
            "review": oneline.review, "skipped": oneline.skipped,
        },
    });
    Ok(())
}
