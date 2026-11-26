//! Typical rooms and units: stamping a typical view's contents into every room it applies to.

use super::*;

/// The devices of the typical-room plans (UNIT ELECTRICAL PLAN - DOUBLE QUEEN, ENLARGED ACC.
/// QUEEN) that no plan registration placed: each put into every room of the type its view's
/// title names, at the same place in the room. A room the floor's own plans already put devices
/// in is left alone (they show its devices: no second count). With the stamped count per view.
pub(super) fn stamp_typical_rooms(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    placed: &[super::readers::ReadDevice],
    unplaced: &[&super::readers::ReadDevice],
) -> StampedRooms {
    let mut out = Vec::new();
    let mut report: BTreeMap<String, usize> = BTreeMap::new();
    // The rooms a one-room plan is the authority in (its level, outline and room).
    let mut authority: Vec<(String, Vec<cadaddy_geom::Vec2>, String)> = Vec::new();
    // Each stamped room's panels, where its plan letters them ("PNLBD 'G'"), by the room.
    let mut panels: BTreeMap<String, Vec<(String, [f64; 2])>> = BTreeMap::new();
    let mut panel_rooms: BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)> = BTreeMap::new();
    let mut sleeping: BTreeMap<usize, (String, Vec<cadaddy_geom::Vec2>)> = BTreeMap::new();
    // The panels a guest room of a type no typical plan is drawn for would take from the typical
    // plan of the type it varies (by the room: the type's word count, level, outline, the panels
    // laid in, the view).
    #[allow(clippy::type_complexity)]
    let mut variants: BTreeMap<String, (usize, String, Vec<cadaddy_geom::Vec2>, Vec<(String, [f64; 2])>, String)> = BTreeMap::new();
    if unplaced.is_empty() {
        return StampedRooms {
            devices: out,
            report,
            authority,
            panels,
            rooms: panel_rooms,
            sleeping: sleeping.into_values().collect(),
            footprints: Vec::new(),
            differs: Vec::new(),
            duplicates: BTreeMap::new(),
            derived_panels: BTreeMap::new(),
            fits: Vec::new(),
        };
    }
    // The rooms stage's rooms with outlines; a name several rooms carry is a unit type.
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    // A room the floor's plans already put devices in: two or more.
    // (Not the devices the symbol search found by their drawings (Q6484): a typical room's view
    // is the authority for the rooms of its type, and the floor plan's copies there go.)
    let furnished = |level: &str, o: &[cadaddy_geom::Vec2]| {
        placed
            .iter()
            .filter(|dv| dv.symbol.is_none() && dv.level == level && cadaddy_geom::point_in_polygon(o, cadaddy_geom::Vec2::new(dv.at[0], dv.at[1])))
            .take(2)
            .count()
            >= 2
    };
    // The typical plans' copies stamped into each room (their place in `out`, the room, the
    // view's report key): the floor's plans may show some of a room's devices already (and leave
    // the rest to the typical plan), each such device the copy of its tag and kind nearest it.
    let mut copies: Vec<(usize, usize, String)> = Vec::new();
    // How each view was laid into each room it went into.
    let mut fits: Vec<ViewFit> = Vec::new();
    // A device of a tag the floor's plans already put where a typical plan's copy lands (within
    // [`STAND_IN_FT`]) is that device: the typical plan's copy is the unit's (its room, its
    // circuit), and the floor plan's is left out as its duplicate (one each, so two units'
    // devices back to back on their shared wall keep one each whichever is stamped first).
    let stand_in_reach = STAND_IN_FT * 12.0 * super::perceive::units_per_inch(d);
    // Not one on another panel's circuit (a corridor's receptacle on a house panel by the unit's
    // entry receptacle).
    let panel = |c: &str| super::propfill::panel_of(c).map(|p| p.to_ascii_uppercase());
    let mut footprints: Vec<Footprint> = Vec::new();
    let refs = job_sheet_refs(job);
    // The floor plans' door swings and linework round the rooms, to lay each typical view into
    // each room the way it faces.
    let floor_hinges = plan_hinges(d);
    let k_in = super::perceive::units_per_inch(d);
    let near = ROOM_SWING_FT * 12.0 * k_in;
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let floor_lines = FloorLines::closely(d, &room_boxes, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 12.0 * k_in);
    let mut by_sheet: BTreeMap<String, Vec<&super::readers::ReadDevice>> = BTreeMap::new();
    for dv in unplaced {
        by_sheet.entry(sheet_key(&dv.sheet)).or_default().push(dv);
    }
    for (sheet, devices) in by_sheet.into_iter().filter(|(_, v)| v.len() >= 3).take(MAX_STAMP_SHEETS) {
        stamp_sheet_views(
            &refs,
            &sheet,
            d,
            &devices,
            k_in,
            &bbox,
            &floor_lines,
            &floor_hinges,
            near,
            &types,
            &vocabulary,
            &rooms,
            &mut out,
            job,
            &mut fits,
            &mut authority,
            &mut panels,
            &mut panel_rooms,
            &mut report,
            &mut footprints,
            &mut sleeping,
            &mut copies,
            &mut variants,
            &furnished,
        );
    }
    let mut derived_panels: BTreeMap<String, String> = BTreeMap::new();
    for (room, (_, level, outline, at, view)) in variants {
        if panels.contains_key(&room) {
            continue;
        }
        derived_panels.insert(
            room.clone(),
            format!("derived: no typical-room plan is drawn for its type; the panel the typical plan of the type it varies letters ({view}), one in every guest room"),
        );
        panel_rooms.insert(room.clone(), (level, outline, true));
        panels.insert(room, at);
    }
    // A device the floor's plans show in a room is the typical plan's copy of its tag and kind
    // nearest it there (a smoke detector a fire alarm plan marks S is no switch S): the copy is
    // the unit's (its room, its circuit) and stays; the floor plan's device is its duplicate, left
    // out. A keynote's box read as a receptacle is none.
    // The copies a floor plan's device was found to be (each one device at most).
    let mut taken: BTreeSet<usize> = BTreeSet::new();
    let mut duplicates: BTreeMap<usize, (String, String)> = BTreeMap::new();
    let mut differs: Vec<super::lighting::PlanDiff> = Vec::new();
    // A floor plan's fixture this near the enlarged plan's copy of its kind is that copy, tagged
    // otherwise.
    let diff_reach = PLAN_DIFF_REACH_FT * 12.0 * k_in;
    let mut shapes: BTreeMap<String, bool> = BTreeMap::new();
    let floor: Vec<(usize, &super::readers::ReadDevice)> =
        placed.iter().enumerate().filter(|(_, dv)| !keynote_receptacle(d, dv, &mut shapes)).collect();
    // Each floor plan's device stands for one copy at most (a device by a wall between two rooms).
    let mut stood: BTreeSet<usize> = BTreeSet::new();
    for (ri, (_, level, outline, _)) in rooms.iter().enumerate() {
        let mine: Vec<&(usize, usize, String)> = copies.iter().filter(|c| c.1 == ri).collect();
        if mine.is_empty() {
            continue;
        }
        for &(fi, f) in &floor {
            if stood.contains(&fi) || f.level != *level {
                continue;
            }
            let gap = |i: usize| out.get(i).map_or(f64::INFINITY, |c| (c.at[0] - f.at[0]).hypot(c.at[1] - f.at[1]));
            let in_room = cadaddy_geom::point_in_polygon(outline, cadaddy_geom::Vec2::new(f.at[0], f.at[1]));
            if !in_room && !mine.iter().any(|(i, _, _)| gap(*i) <= stand_in_reach) {
                continue;
            }
            let fk = super::unitmarks::kind_of(f);
            let theirs = panel(&f.circuit);
            let same = |i: &usize| {
                !taken.contains(i) && out.get(*i).is_some_and(|c| c.tag.eq_ignore_ascii_case(&f.tag) && super::unitmarks::kind_of(c) == fk)
            };
            // (One in the room is the room's own whatever panel it is on: its floor's plan tags the
            // room's devices, and the typical view's labels give way to it.)
            let nearest = mine
                .iter()
                .filter(|(i, _, _)| same(i) && gap(*i) <= stand_in_reach)
                .filter(|(i, _, _)| match (out.get(*i).and_then(|c| panel(&c.circuit)), &theirs) {
                    (Some(a), Some(b)) => in_room || a == *b,
                    _ => true,
                })
                .min_by(|a, b| gap(a.0).total_cmp(&gap(b.0)));
            if let Some((i, _, _)) = nearest {
                taken.insert(*i);
                stood.insert(fi);
                if let Some(c) = out.get_mut(*i) {
                    if in_room {
                        own_floor_labels(c, f);
                    }
                    duplicates.insert(fi, (c.handle.clone(), c.room.clone()));
                }
            } else if in_room && !mine.iter().any(|(i, _, _)| same(i)) && super::lighting::lighting_kind(&fk) && differs.len() < MAX_STAMPED {
                // A fixture or switch the floor plan shows that the enlarged plan of the room's
                // type doesn't: tagged otherwise there (its nearest copy of the kind), or not there.
                let other = mine
                    .iter()
                    .filter(|(i, _, _)| out.get(*i).is_some_and(|c| super::unitmarks::kind_of(c) == fk))
                    .min_by(|a, b| gap(a.0).total_cmp(&gap(b.0)))
                    .filter(|(i, _, _)| gap(*i) <= diff_reach);
                let view = other.or(mine.first()).map(|(_, _, k)| k.clone()).unwrap_or_default();
                let room = mine.first().and_then(|(i, _, _)| out.get(*i)).map(|c| c.room.clone()).unwrap_or_default();
                differs.push(super::lighting::PlanDiff {
                    room,
                    level: level.clone(),
                    view,
                    kind: fk.clone(),
                    floor_tag: f.tag.clone(),
                    floor_sheet: f.sheet.clone(),
                    enlarged_tag: other.and_then(|(i, _, _)| out.get(*i)).map(|c| c.tag.clone()),
                    at: f.at,
                });
            }
        }
    }
    StampedRooms {
        devices: out,
        report,
        authority,
        panels,
        rooms: panel_rooms,
        sleeping: sleeping.into_values().collect(),
        footprints,
        differs,
        duplicates,
        derived_panels,
        fits,
    }
}

/// One sheet's typical-room views stamped: each view's devices fitted onto every room of its type, its panels, footprints and differences from the floor plans (a step of [`stamp_typical_rooms`]).
fn stamp_sheet_views(
    refs: &[crate::cmd::printmep::SheetRef],
    sheet: &str,
    d: &cadaddy_doc::Drawing,
    devices: &[&crate::cmd::readers::ReadDevice],
    k_in: f64,
    bbox: &dyn Fn(&[cadaddy_geom::Vec2]) -> [f64; 4],
    floor_lines: &crate::cmd::guided::registration::FloorLines,
    floor_hinges: &[cadaddy_geom::Vec2],
    near: f64,
    types: &BTreeSet<BTreeSet<String>>,
    vocabulary: &BTreeSet<String>,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>, String)],
    out: &mut Vec<crate::cmd::readers::ReadDevice>,
    job: &GuidedJob,
    fits: &mut Vec<ViewFit>,
    authority: &mut Vec<(String, Vec<cadaddy_geom::Vec2>, String)>,
    panels: &mut BTreeMap<String, Vec<(String, [f64; 2])>>,
    panel_rooms: &mut BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)>,
    report: &mut BTreeMap<String, usize>,
    footprints: &mut Vec<Footprint>,
    sleeping: &mut BTreeMap<usize, (String, Vec<cadaddy_geom::Vec2>)>,
    copies: &mut Vec<(usize, usize, String)>,
    variants: &mut BTreeMap<String, (usize, String, Vec<cadaddy_geom::Vec2>, Vec<(String, [f64; 2])>, String)>,
    furnished: &dyn Fn(&str, &[cadaddy_geom::Vec2]) -> bool,
) {
    let Some(sh) = refs.iter().find(|r| sheet_key(&r.number) == sheet && r.view.is_none()) else { return };
    let sub = super::printmep::sheet_drawing(d, sh);
    let sheet_hinges = plan_hinges(&sub);
    let mut turns: BTreeMap<([u64; 4], usize), (RoomFit, String)> = BTreeMap::new();
    let mut told_fit: BTreeSet<([u64; 4], usize)> = BTreeSet::new();
    // The typical views' rooms devices were stamped into (not those a view only lent its
    // panel's lettering).
    let mut stamped_into: BTreeSet<([u64; 4], usize)> = BTreeSet::new();
    // A one-room plan's room laid round its tag where its trace leaked (by the view and room).
    let mut leaked: BTreeMap<([u64; 4], usize), Option<(RoomFit, Vec<cadaddy_geom::Vec2>)>> = BTreeMap::new();
    // The sheet's devices (where each view draws its own), and each view's linework.
    let drawn: Vec<[f64; 2]> = devices.iter().map(|dv| dv.at).collect();
    let reach = ROOM_WALL_FT * 12.0 * k_in;
    let sheet_objects = super::bspec::plan_objects(&sub);
    let mut view_lines: BTreeMap<[u64; 4], Vec<cadaddy_geom::Vec2>> = BTreeMap::new();
    // Each view's unit: its plan's linework, the stray few (a leader, a title's rule) left off.
    let mut unit_boxes: BTreeMap<[u64; 4], Option<[f64; 4]>> = BTreeMap::new();
    let mut unit_box = |view: &[f64; 4]| -> Option<[f64; 4]> {
        *unit_boxes.entry(view.map(f64::to_bits)).or_insert_with(|| {
            let mine: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = sheet_objects
                .iter()
                .filter(|e| super::bspec::centre(&sub, e).is_some_and(|c| c.x >= view[0] && c.x <= view[2] && c.y >= view[1] && c.y <= view[3]))
                .copied()
                .collect();
            let pts = super::grids::line_samples(&mine, 12.0 * k_in);
            if pts.len() < 8 {
                return None;
            }
            let cut = |mut v: Vec<f64>| {
                v.sort_by(f64::total_cmp);
                let k = v.len() / 40;
                (v.get(k).copied().unwrap_or(0.0), v.get(v.len().saturating_sub(1 + k)).copied().unwrap_or(0.0))
            };
            let (x0, x1) = cut(pts.iter().map(|p| p.x).collect());
            let (y0, y1) = cut(pts.iter().map(|p| p.y).collect());
            (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
        })
    };
    let mut turn_of = |view: &[f64; 4], ri: usize, outline: &[cadaddy_geom::Vec2]| -> (RoomFit, String) {
        turns
            .entry((view.map(f64::to_bits), ri))
            .or_insert_with(|| {
                let lines = view_lines.entry(view.map(f64::to_bits)).or_insert_with(|| {
                    let mine: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = sheet_objects
                        .iter()
                        .filter(|e| {
                            super::bspec::centre(&sub, e).is_some_and(|c| c.x >= view[0] && c.x <= view[2] && c.y >= view[1] && c.y <= view[3])
                        })
                        .copied()
                        .collect();
                    super::grids::line_samples(&mine, FIT_SAMPLE_IN * k_in)
                });
                let margin = ROOM_FIT_MARGIN_FT * 12.0 * k_in;
                if let Some((fit, _)) = rigid_room_fit(lines, *view, bbox(outline), &floor_lines, margin, 6.0 * k_in) {
                    // A symmetric room: the door swings choose the turn where they can.
                    let (tied, k0) = (fit.ties, fit.k);
                    let others: Vec<RoomFit> = tied_turns(tied)
                        .filter_map(|t| rigid_room_fit_turns(lines, *view, bbox(outline), &floor_lines, margin, 6.0 * k_in, &[t]).map(|f| f.0))
                        .collect();
                    let (fit, settled) = settle_tie(
                        fit,
                        &others,
                        *view,
                        bbox(outline),
                        &hinges_in(&sheet_hinges, *view, 0.0),
                        &hinges_in(&floor_hinges, bbox(outline), near),
                        SWING_MATCH_IN * k_in,
                    );
                    let lost = if settled { (tied | (1 << k0)) & !(1 << fit.k) } else { 0 };
                    return (fit, fit_note(&fit, lost));
                }
                let mine: Vec<[f64; 2]> =
                    drawn.iter().filter(|p| p[0] >= view[0] && p[0] <= view[2] && p[1] >= view[1] && p[1] <= view[3]).copied().collect();
                let k = room_turn_by(
                    *view,
                    bbox(outline),
                    &hinges_in(&sheet_hinges, *view, 0.0),
                    &hinges_in(&floor_hinges, bbox(outline), near),
                    &mine,
                    outline,
                    reach,
                );
                let fit =
                    RoomFit { k, from: cadaddy_geom::Vec2::new(0.0, 0.0), to: cadaddy_geom::Vec2::new(0.0, 0.0), rigid: false, fine: None, ties: 0 };
                (fit, fit_note(&fit, 0))
            })
            .clone()
    };
    // The typical-room views (a room type), and the views of one room (its number or its name
    // in the title: "ENLARGED BOH ROOM #237", "1ST FLOOR - MEP ROOM").
    let sheet_texts = cadaddy_mepfix::sheet_facts::texts(&sub);
    let lettered: Vec<(String, [f64; 2])> =
        sheet_texts.iter().filter_map(|t| Some((super::printcond::panel_lettering(&t.value)?, [t.at.x, t.at.y]))).take(MAX_STAMPED).collect();
    let panels_in = |view: &[f64; 4]| -> Vec<(String, [f64; 2])> {
        lettered.iter().filter(|(_, p)| p[0] >= view[0] && p[0] <= view[2] && p[1] >= view[1] && p[1] <= view[3]).cloned().collect()
    };
    let panel_into = |room: String,
                      typical: bool,
                      level: &str,
                      view: &[f64; 4],
                      outline: &[cadaddy_geom::Vec2],
                      turn: RoomFit,
                      panels: &mut BTreeMap<String, Vec<(String, [f64; 2])>>,
                      panel_rooms: &mut BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)>| {
        if panels.contains_key(&room) {
            return;
        }
        let at: Vec<(String, [f64; 2])> =
            panels_in(view).into_iter().filter_map(|(n, p)| Some((n, place_in_room(p, *view, bbox(outline), turn)?))).collect();
        if !at.is_empty() {
            panel_rooms.insert(room.clone(), (level.to_string(), outline.to_vec(), typical));
        }
        panels.insert(room, at);
    };
    let (views, one_room) = room_views(&sub, &sheet_texts, &types, &vocabulary, &rooms);
    let area = |r: &[f64; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    for dv in devices {
        let inside = |r: &[f64; 4]| dv.at[0] >= r[0] && dv.at[0] <= r[2] && dv.at[1] >= r[1] && dv.at[1] <= r[3];
        // A view of one room (the smallest holding it, unless a typical-room view is smaller):
        // into that room, and the authority there (the overall plan's copies there go). A view
        // whose title lists rooms: into each of them.
        let typical = views.iter().filter(|(_, r, _)| inside(r)).map(|(_, r, _)| area(r)).fold(f64::INFINITY, f64::min);
        if let Some(smallest) =
            one_room.iter().filter(|(_, r, _)| inside(r) && area(r) < typical).map(|(_, r, _)| *r).min_by(|a, b| area(a).total_cmp(&area(b)))
        {
            for (title, view, i) in one_room.iter().filter(|(_, r, _)| *r == smallest) {
                if let Some((name, level, traced, number)) = rooms.get(*i)
                    && out.len() < MAX_STAMPED
                    && let fixed = leaked
                        .entry((view.map(f64::to_bits), *i))
                        .or_insert_with(|| {
                            let unit = unit_box(view)?;
                            let tag = job_room_tag(job, level, number, name)?;
                            let mine: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = sheet_objects
                                .iter()
                                .filter(|e| {
                                    super::bspec::centre(&sub, e)
                                        .is_some_and(|c| c.x >= view[0] && c.x <= view[2] && c.y >= view[1] && c.y <= view[3])
                                })
                                .copied()
                                .collect();
                            let lines = super::grids::line_samples(&mine, 12.0 * k_in);
                            one_room_round_its_tag(d, &lines, *view, unit, bbox(traced), tag, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 6.0 * k_in)
                        })
                        .clone()
                    && let (outline, turn, note) = match fixed {
                        Some((fit, o)) => (o, fit, fit_note(&fit, 0)),
                        None => {
                            let (fit, note) = turn_of(view, *i, traced);
                            (traced.clone(), fit, note)
                        }
                    }
                    && let Some(at) = place_in_room(dv.at, *view, bbox(&outline), turn)
                {
                    if told_fit.insert((view.map(f64::to_bits), *i)) {
                        fits.push(ViewFit {
                            view: format!("{sheet} {title}"),
                            level: level.clone(),
                            room: stamped_room(name, number, *i),
                            fit: turn,
                            note: note.clone(),
                        });
                        let how = if &outline == traced { "its box" } else { "its trace leaked past the view, laid round its tag: its box" };
                        progress_line(&format!(
                            "  one-room plan {sheet} {title}: room {number} {level}, {how} {:?}, the view {view:?} laid by {turn:?}",
                            bbox(&outline)
                        ));
                    }
                    if furnished(level, &outline) && !authority.iter().any(|(l, o, _)| l == level && *o == outline) {
                        authority.push((level.clone(), outline.clone(), stamped_room(name, number, *i)));
                    }
                    let mut copy = (*dv).clone();
                    copy.at = at;
                    copy.level.clone_from(level);
                    copy.room = stamped_room(name, number, *i);
                    copy.registration = note;
                    panel_into(copy.room.clone(), false, level, view, &outline, turn, panels, panel_rooms);
                    out.push(copy);
                    *report.entry(format!("{sheet} {title}")).or_default() += 1;
                }
            }
            continue;
        }
        let Some((title, view, words)) = views
            .iter()
            .filter(|(_, r, _)| inside(r))
            .min_by(|a, b| ((a.1[2] - a.1[0]) * (a.1[3] - a.1[1])).total_cmp(&((b.1[2] - b.1[0]) * (b.1[3] - b.1[1]))))
        else {
            if !views.is_empty() || !one_room.is_empty() {
                *report.entry(format!("{sheet}: in no typical-room view")).or_default() += 1;
            }
            continue;
        };
        for (ri, (name, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == *words) {
            if out.len() >= MAX_STAMPED {
                continue;
            }
            let (turn, note) = turn_of(view, ri, outline);
            let Some(at) = place_in_room(dv.at, *view, bbox(outline), turn) else { continue };
            stamped_into.insert((view.map(f64::to_bits), ri));
            let room = stamped_room(name, number, ri);
            if !footprints.iter().any(|(l, r, _, _)| l == level && *r == room)
                && let Some(b) = unit_box(view)
            {
                let corners: Vec<cadaddy_geom::Vec2> = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]
                    .iter()
                    .filter_map(|c| place_in_room(*c, *view, bbox(outline), turn))
                    .map(|q| cadaddy_geom::Vec2::new(q[0], q[1]))
                    .collect();
                if corners.len() == 4 {
                    footprints.push((level.clone(), room.clone(), corners, outline.clone()));
                }
            }
            let mut copy = (*dv).clone();
            copy.at = at;
            copy.level.clone_from(level);
            copy.room = room;
            copy.template = format!("{sheet} {title}");
            copy.registration = note;
            panel_into(copy.room.clone(), true, level, view, outline, turn, panels, panel_rooms);
            if sleeping_room(words) {
                sleeping.entry(ri).or_insert_with(|| (level.clone(), outline.clone()));
            }
            copies.push((out.len(), ri, format!("{sheet} {title}")));
            out.push(copy);
            *report.entry(format!("{sheet} {title}")).or_default() += 1;
        }
    }
    // A guest room of a type no typical plan is drawn for, its name a typical type's words
    // and more (a wider or reversed unit of the type): the unit panel the type's plan letters,
    // laid into it as that plan lays into its rooms (taken below only where no plan of its own
    // gave it one).
    for (title, view, words) in &views {
        let lettering = panels_in(view);
        if lettering.is_empty() {
            continue;
        }
        for (ri, (name, level, outline, number)) in rooms.iter().enumerate().take(MAX_STAMPED) {
            if !variant_of(name, words) {
                continue;
            }
            let room = stamped_room(name, number, ri);
            if variants.get(&room).is_some_and(|v| v.0 >= words.len()) {
                continue;
            }
            let (turn, _) = turn_of(view, ri, outline);
            let at: Vec<(String, [f64; 2])> =
                lettering.iter().filter_map(|(n, p)| Some((n.clone(), place_in_room(*p, *view, bbox(outline), turn)?))).collect();
            if !at.is_empty() {
                variants.insert(room, (words.len(), level.clone(), outline.clone(), at, format!("{sheet} {title}")));
            }
        }
    }
    // How each typical view went into its rooms: on the floor's lines (rigid), or by
    // proportion of its box to the room's.
    let mut laid: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for ((vb, ri), (f, note)) in &turns {
        let Some((title, _, _)) = views.iter().find(|(_, r, _)| r.map(f64::to_bits) == *vb) else { continue };
        let name = rooms.get(*ri).map_or("", |r| r.0.as_str());
        if let Some((name, level, _, number)) = rooms.get(*ri)
            && stamped_into.contains(&(*vb, *ri))
        {
            fits.push(ViewFit {
                view: format!("{sheet} {title}"),
                level: level.clone(),
                room: stamped_room(name, number, *ri),
                fit: *f,
                note: note.clone(),
            });
        }
        let e = laid.entry(format!("{sheet} {title} into {name}")).or_default();
        if f.rigid {
            e.0 += 1;
        } else {
            e.1 += 1;
        }
    }
    if !laid.is_empty() {
        progress_line(&format!("  typical views into their rooms (rooms on the floor's lines, rooms by proportion): {laid:?}"));
    }
}

/// The views' fits for the job's log: per view, the rooms it went into, how many by the linework
/// (refined), the median and largest residual, the symmetric rooms the door swings settled and
/// those asked about.
pub(super) fn view_fit_lines(fits: &[ViewFit]) -> Vec<String> {
    let mut by: BTreeMap<&str, Vec<&ViewFit>> = BTreeMap::new();
    for f in fits {
        by.entry(f.view.as_str()).or_default().push(f);
    }
    by.into_iter()
        .map(|(view, fs)| {
            let mut res: Vec<f64> = fs.iter().filter_map(|f| f.fit.fine.map(|q| q.residual_in)).collect();
            res.sort_by(f64::total_cmp);
            let median = res.get(res.len() / 2).copied();
            let worst = res.last().copied();
            let settled = fs.iter().filter(|f| f.note.contains("the door swings chose")).count();
            let asked: Vec<&str> = fs.iter().filter(|f| f.asked()).map(|f| f.room.as_str()).take(MAX_ASKED_LISTED).collect();
            format!(
                "  view fit {view}: {} rooms, {} on the linework to a fraction of an inch (residual median {}, worst {}), {} by proportion; symmetric rooms the door swings settled {settled}; asked {} {asked:?}",
                fs.len(),
                res.len(),
                median.map_or("-".into(), |r| format!("{r:.2} in")),
                worst.map_or("-".into(), |r| format!("{r:.2} in")),
                fs.iter().filter(|f| !f.fit.rigid).count(),
                fs.iter().filter(|f| f.asked()).count(),
            )
        })
        .collect()
}

/// Rooms a view-fit line or question lists, at most.
pub(super) const MAX_ASKED_LISTED: usize = 40;

/// The question that asks how a view goes into rooms its fit can't settle.
pub(super) const VIEW_FIT_QUESTION: &str = "How the typical view ";

/// A question for each view with rooms its fit leaves open ([`ViewFit::asked`]): a symmetric room
/// the linework and the door swings read the same either way, or a laying lying more than
/// [`MAX_FIT_RESIDUAL_IN`] off the room's lines (a unit drawn otherwise). The devices are laid by
/// the best fit meanwhile, each noting its fit and the other turn (never a silent pick); the
/// default keeps them.
pub(super) fn ask_view_fits(job: &mut GuidedJob, fits: &[ViewFit]) {
    let mut by: BTreeMap<&str, Vec<&ViewFit>> = BTreeMap::new();
    for f in fits.iter().filter(|f| f.asked()) {
        by.entry(f.view.as_str()).or_default().push(f);
    }
    for (view, fs) in by {
        let text = format!("{VIEW_FIT_QUESTION}{view} goes into its rooms");
        if job.stages.iter().flat_map(|st| &st.questions).any(|q| q.question.starts_with(&text)) {
            continue;
        }
        let rooms: Vec<Value> = fs
            .iter()
            .take(MAX_ASKED_LISTED)
            .map(|f| {
                json!({
                    "room": f.room,
                    "level": f.level,
                    "turn": f.fit.k,
                    "other_turns": tied_turns(f.fit.ties).collect::<Vec<u8>>(),
                    "residual_in": f.fit.fine.map(|q| (q.residual_in * 100.0).round() / 100.0),
                    "fit": f.note,
                })
            })
            .collect();
        let qid = job.next_qid(StageName::BimBuild);
        let q = Question {
            id: qid,
            stage: StageName::BimBuild,
            question: format!(
                "{text}: in {} room(s) its linework either fits two ways as well (a symmetric room the door swings don't settle) or lies more than {MAX_FIT_RESIDUAL_IN} in off the room's lines. Each device is laid by the best fit and notes it and the other turn. Is the best fit right in these rooms?",
                fs.len()
            ),
            why: "a view's devices land where its laying puts them; the linework can't tell these rooms' laying for sure".into(),
            choices: vec![VIEW_FIT_KEEP.into(), VIEW_FIT_CHECK.into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: view.split_whitespace().next().map(str::to_string),
                at: None,
                values: Some(json!({"view": view, "rooms": rooms})),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some(VIEW_FIT_KEEP.into()),
            answer_schema: None,
            answer: None,
            answered_by: None,
            answered_at: None,
            kind: QuestionKind::Verify,
        };
        job.add_question_to_worklist(&q);
        if let Some(st) = job.stage_mut(StageName::BimBuild) {
            st.questions.push(q);
        }
    }
}

/// The answers [`ask_view_fits`] offers.
pub(super) const VIEW_FIT_KEEP: &str = "Keep the best fit in these rooms";
pub(super) const VIEW_FIT_CHECK: &str = "Check these rooms on the drawings (the devices stay where the best fit lays them, marked to check)";

/// How far a floor plan's fixture or switch may be from the enlarged plan's copy of its kind to be
/// that copy tagged otherwise, feet.
pub(super) const PLAN_DIFF_REACH_FT: f64 = 3.0;

/// A typical view's copy in a room (`copy`) whose floor plan tags the same device there (`floor`):
/// the circuit and switch leg are the floor plan's (the room's own floor, its own panel), the
/// view's labels kept in the basis. The view's labels stay where the floor plan prints none.
/// Whether they changed.
pub(super) fn own_floor_labels(copy: &mut super::readers::ReadDevice, floor: &super::readers::ReadDevice) -> bool {
    let circuit = !floor.circuit.trim().is_empty() && !floor.circuit.trim().eq_ignore_ascii_case(copy.circuit.trim());
    let leg = !floor.leg.trim().is_empty() && floor.leg.trim() != copy.leg.trim();
    if !circuit && !leg {
        return false;
    }
    let said = |v: &str| if v.trim().is_empty() { "none".to_string() } else { v.trim().to_string() };
    let mut basis = format!("its room's own floor plan {} tags it", if floor.sheet.trim().is_empty() { "?" } else { floor.sheet.trim() });
    if circuit {
        basis.push_str(&format!(" on circuit {}", floor.circuit.trim()));
    }
    if leg {
        basis.push_str(&format!(" on switch leg {}", floor.leg.trim()));
    }
    basis.push_str(&format!(
        "; the typical view {} letters circuit {}, switch leg {} (a typical view's labels give way to the room's own floor plan)",
        if copy.template.is_empty() { "?" } else { copy.template.as_str() },
        said(&copy.circuit),
        said(&copy.leg)
    ));
    if circuit {
        copy.circuit = floor.circuit.trim().to_string();
    }
    if leg {
        copy.leg = floor.leg.trim().to_string();
    }
    copy.circuit_basis = basis;
    copy.circuit_review.clear();
    true
}

/// A schedule row's description without the words that say which floor (`SECOND FLOOR STORAGE
/// RECEPTACLE` → STORAGE, RECEPTACLE): what the circuit serves, whatever the floor.
pub(super) fn row_use_words(description: &str) -> BTreeSet<String> {
    description
        .to_ascii_uppercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty() && !w.chars().all(|c| c.is_ascii_digit()))
        .filter(|w| !matches!(*w, "FLOOR" | "FLOORS" | "LEVEL" | "LEVELS"))
        .filter(|w| cadaddy_mepfix::sheet_reader::detect_levels(&format!("{w} FLOOR")).is_empty())
        .map(str::to_string)
        .collect()
}

/// The typical views' copies whose circuit label (the view's, no floor plan of their room tagged
/// them: [`own_floor_labels`]) no panel schedule row or plan of their room's level supports. A
/// label is supported by its panel's schedule row when that row names the room's level or the
/// room (a row naming another floor or room is against it); by a typical panel's (one in every
/// room); else by the panel feeding that level: a row of its schedule naming the level, or the
/// level's own plans' devices on it. A panel with no schedule read is not judged. An unsupported
/// label whose row names another floor gives way to the one row of the schedules that serves the
/// same use ([`row_use_words`]) on the room's level: the copy takes that circuit, the view's label
/// kept in its basis. Else it is asked about ([`super::readers::ReadDevice::circuit_review`]).
/// `floor`: the plans' own devices. How many (took the level's row, asked).
pub(super) fn template_label_review(
    stamped: &mut [super::readers::ReadDevice],
    floor: &[super::readers::ReadDevice],
    schedules: &[cadaddy_walk3d::PanelSchedule],
) -> (usize, usize) {
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let names = |text: &str, level: &str, room: &str| -> (bool, bool) {
        // (names something, names this level or room)
        let levels: Vec<String> = cadaddy_mepfix::sheet_reader::detect_levels(text).into_iter().filter(|l| l != "T").collect();
        let up = text.to_ascii_uppercase();
        let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
        let room_named = !room.trim().is_empty() && words.iter().any(|w| w.eq_ignore_ascii_case(room.trim()));
        let level_named = !digits(level).is_empty() && levels.iter().any(|l| digits(l) == digits(level));
        (!levels.is_empty() || room_named, level_named || room_named)
    };
    let (mut took, mut asked) = (0usize, 0usize);
    for dv in stamped.iter_mut().filter(|dv| !dv.template.is_empty() && dv.circuit_basis.is_empty() && !dv.circuit.trim().is_empty()) {
        let Some(p) = super::propfill::panel_of(&dv.circuit) else { continue };
        let Some(schedule) = schedules.iter().find(|s| s.panel.trim().eq_ignore_ascii_case(&p)) else { continue };
        if schedule.typical_of.is_some() {
            continue;
        }
        let number: String =
            dv.circuit.rsplit_once(['-', '/', '.']).map(|(_, n)| n.trim().chars().take_while(char::is_ascii_digit).collect()).unwrap_or_default();
        let row = schedule.circuits.iter().find(|c| !number.is_empty() && c.number.trim() == number);
        let row_says = row.map(|c| names(&format!("{} {}", c.description, c.room), &dv.level, &dv.room));
        let supported = match row_says {
            Some((true, mine)) => mine,
            _ => {
                schedule.circuits.iter().any(|c| names(&format!("{} {}", c.description, c.room), &dv.level, &dv.room).1)
                    || floor.iter().any(|f| {
                        f.template.is_empty()
                            && digits(&f.level) == digits(&dv.level)
                            && super::propfill::panel_of(&f.circuit).is_some_and(|q| q.eq_ignore_ascii_case(&p))
                    })
            }
        };
        if supported {
            continue;
        }
        // The same use's row on the room's level (one only): its circuit.
        let same_use: Vec<(&cadaddy_walk3d::PanelSchedule, &cadaddy_walk3d::PanelCircuit)> = match (row, row_says) {
            (Some(r), Some((true, false))) if !row_use_words(&r.description).is_empty() => {
                let want = row_use_words(&r.description);
                schedules
                    .iter()
                    .filter(|s| s.typical_of.is_none())
                    .flat_map(|s| s.circuits.iter().map(move |c| (s, c)))
                    .filter(|(_, c)| names(&format!("{} {}", c.description, c.room), &dv.level, &dv.room).1 && row_use_words(&c.description) == want)
                    .take(2)
                    .collect()
            }
            _ => Vec::new(),
        };
        if let ([(s2, c2)], Some(r)) = (&same_use[..], row)
            && let Ok(n) = c2.number.trim().parse::<u32>()
        {
            let poles: Vec<String> = (0..c2.poles.clamp(1, 3)).map(|i| (n + 2 * i).to_string()).collect();
            let circuit = format!("{}-{}", s2.panel.trim(), poles.join(","));
            dv.circuit_basis = format!(
                "panel {} schedule ({}) circuit {}: {} serves this on level {}; the typical view {} letters {} (panel {p} circuit {}: {}, another floor's): a typical view's label gives way to its room's own floor",
                s2.panel.trim(),
                s2.source.trim(),
                c2.number.trim(),
                c2.description.trim(),
                dv.level.trim(),
                dv.template,
                dv.circuit.trim(),
                r.number.trim(),
                r.description.trim()
            );
            dv.circuit = circuit;
            took += 1;
            continue;
        }
        {
            let row_text = row.map(|c| format!(" (its row {}: {})", c.number.trim(), c.description.trim())).unwrap_or_default();
            dv.circuit_review = format!(
                "the typical view {} letters it {}: panel {p}'s schedule{row_text} names neither level {} nor room {}, and level {}'s own plans put nothing on panel {p}; the room's panel and circuit are asked (the room's floor plan tags its devices on that floor's panel)",
                dv.template,
                dv.circuit.trim(),
                dv.level.trim(),
                dv.room.trim(),
                dv.level.trim()
            );
            asked += 1;
        }
    }
    (took, asked)
}

/// What reading the typical-room plans' unread marks gave (Q6159): the devices added, each typical
/// view by its sheet (their devices go into the rooms of their type, never onto the floor by the
/// sheet's registration), each type's views (its id: the words of its name), and how many marks
/// each view added.
#[derive(Default)]
pub(super) struct TypicalMarks {
    pub(super) added: Vec<super::readers::ReadDevice>,
    pub(super) views: BTreeMap<String, Vec<[f64; 4]>>,
    pub(super) types: BTreeMap<String, (BTreeSet<String>, Vec<(String, [f64; 4])>)>,
    pub(super) report: BTreeMap<String, usize>,
}

impl TypicalMarks {
    /// Whether a device read off a sheet lies in one of the sheet's typical-room views.
    pub(super) fn holds(&self, dv: &super::readers::ReadDevice) -> bool {
        self.views
            .get(&sheet_key(&dv.sheet))
            .is_some_and(|vs| vs.iter().any(|r| dv.at[0] >= r[0] && dv.at[0] <= r[2] && dv.at[1] >= r[1] && dv.at[1] <= r[3]))
    }
}

/// The devices read off a typical room's view that an earlier reading moved off it (onto a
/// floor's plan, as a part of the floor): each back where its symbol is drawn on the view, so it
/// goes into every room of the type (Q6159). How many.
pub(super) fn restore_typical_symbols(d: &cadaddy_doc::Drawing, job: &mut GuidedJob) -> usize {
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    if types.is_empty() {
        return 0;
    }
    let mut views: BTreeMap<String, Vec<[f64; 4]>> = BTreeMap::new();
    let mut done: BTreeSet<String> = BTreeSet::new();
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none()).take(MAX_STAMP_SHEETS) {
        let key = sheet_key(&sh.number);
        if !done.insert(key.clone()) || !job.devices.iter().any(|dv| sheet_key(&dv.sheet) == key) {
            continue;
        }
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let (typical, _) = room_views(&sub, &texts, &types, &vocabulary, &rooms);
        if !typical.is_empty() {
            views.insert(key, typical.into_iter().map(|v| v.1).collect());
        }
    }
    let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    let mut moved: Vec<(usize, [f64; 2])> = Vec::new();
    for (i, dv) in job.devices.iter().enumerate() {
        let Some(vs) = views.get(&sheet_key(&dv.sheet)) else { continue };
        if vs.iter().any(|r| inside(r, cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]))) {
            continue;
        }
        let Some(e) = cadaddy_doc::Handle::parse_hex(&dv.handle).and_then(|h| d.model.get(h)) else { continue };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if !b.is_empty() && vs.iter().any(|r| inside(r, b.center())) {
            moved.push((i, [b.center().x, b.center().y]));
        }
    }
    for (i, at) in &moved {
        let level = job.level_at(*at).map(|r| r.level.clone());
        if let Some(dv) = job.devices.get_mut(*i) {
            dv.at = *at;
            if let Some(l) = level {
                dv.level = l;
            }
        }
    }
    moved.len()
}

/// The set's sheet numbers, upper case: the sheet map's and the sheet list's.
pub(crate) fn job_sheet_numbers(job: &GuidedJob) -> BTreeSet<String> {
    job.sheet_regions
        .iter()
        .map(|r| r.number.split('/').next().unwrap_or(&r.number).trim().to_ascii_uppercase())
        .chain(
            job.sheets
                .as_ref()
                .and_then(|v| v.get("sheets"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|c| c.get("number").and_then(Value::as_str).map(|n| n.trim().to_ascii_uppercase())),
        )
        .collect()
}

/// The typical-room views of the job's sheets (each sheet's views whose title names a room
/// type), and on the electrical sheets the marks in them the device reading left
/// ([`super::unitmarks::read_view`]): the legend's symbols drawn as loose linework, the circuit
/// labels and switch designations no read device took. The legend's rows come from `pages`.
pub(super) fn typical_view_marks(d: &cadaddy_doc::Drawing, job: &GuidedJob, pages: &[(String, cadaddy_doc::Drawing)]) -> TypicalMarks {
    let mut out = TypicalMarks::default();
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    if types.is_empty() {
        return out;
    }
    let (templates, leg_rule) = legend_templates(pages);
    let upper = |v: &String| v.trim().to_ascii_uppercase();
    let mut marks = super::unitmarks::Marks {
        luminaires: job.luminaire_types.iter().map(upper).collect(),
        wall_luminaires: job.wall_luminaire_types.iter().map(upper).collect(),
        leg_rule,
        sheet_numbers: job_sheet_numbers(job),
    };
    // The marks the job read as fixtures are fixture marks too.
    for dv in &job.devices {
        match super::unitmarks::kind_of(dv).as_str() {
            "luminaire" => marks.luminaires.insert(dv.tag.trim().to_ascii_uppercase()),
            "wall luminaire" => marks.wall_luminaires.insert(dv.tag.trim().to_ascii_uppercase()),
            _ => false,
        };
    }
    // The symbol blocks the job read as devices (a block is one symbol: the mark and kind most of
    // its reads say, when more than half say it), and the read symbols' own objects. A keynote's
    // box read as a receptacle is none.
    let read_handles: BTreeSet<&str> = job.devices.iter().map(|dv| dv.handle.as_str()).filter(|h| !h.is_empty()).collect();
    let mut reads: BTreeMap<String, BTreeMap<(String, String), (usize, String)>> = BTreeMap::new();
    let mut boxes: BTreeMap<String, bool> = BTreeMap::new();
    for dv in job.devices.iter().filter(|dv| !dv.tag.trim().is_empty()) {
        let Some(cadaddy_doc::EntityKind::Insert(ins)) = cadaddy_doc::Handle::parse_hex(&dv.handle).and_then(|h| d.model.get(h)).map(|e| &e.kind)
        else {
            continue;
        };
        let kind = super::unitmarks::kind_of(dv);
        if kind == "device" || keynote_receptacle(d, dv, &mut boxes) {
            continue;
        }
        let n = reads
            .entry(ins.block.clone())
            .or_default()
            .entry((dv.tag.trim().to_ascii_uppercase(), kind))
            .or_insert_with(|| (0, format!("its symbol block is the {} read on {}", dv.tag.trim(), dv.sheet)));
        n.0 += 1;
    }
    let blocks: BTreeMap<String, (String, String, String)> = reads
        .into_iter()
        .filter_map(|(block, said)| {
            let all: usize = said.values().map(|(n, _)| n).sum();
            let ((mark, kind), (n, source)) = said.into_iter().max_by(|a, b| a.1.0.cmp(&b.1.0).then_with(|| b.0.cmp(&a.0)))?;
            (2 * n > all).then_some((block, (mark, kind, source)))
        })
        .collect();
    let mut done: BTreeSet<String> = BTreeSet::new();
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none()).take(MAX_STAMP_SHEETS) {
        let key = sheet_key(&sh.number);
        if !done.insert(key.clone()) {
            continue;
        }
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let (views, one_room) = room_views(&sub, &texts, &types, &vocabulary, &rooms);
        if views.is_empty() && one_room.is_empty() {
            continue;
        }
        for (_, rect, words) in &views {
            out.views.entry(key.clone()).or_default().push(*rect);
            out.types
                .entry(words.iter().cloned().collect::<Vec<_>>().join("-"))
                .or_insert_with(|| (words.clone(), Vec::new()))
                .1
                .push((key.clone(), *rect));
        }
        // The views of the rooms their titles name (one view, one entry a room): read once each,
        // their marks stamped into those rooms only.
        let mut room_plans: Vec<(&String, &[f64; 4])> = Vec::new();
        for (title, rect, _) in &one_room {
            if !room_plans.iter().any(|(_, r)| *r == rect) {
                room_plans.push((title, rect));
                out.views.entry(key.clone()).or_default().push(*rect);
            }
        }
        if !cadaddy_mepfix::sheet_facts::discipline_of(&key).eq_ignore_ascii_case("E") {
            continue;
        }
        let sheet = sh.number.split('/').next().unwrap_or(&sh.number).trim().to_string();
        // The symbol inserts whose blocks were drawn from them (their strokes are theirs, Q6603).
        let drawn = super::labelspot::drawn_copies(&sub);
        for (title, rect) in views.iter().map(|(t, r, _)| (t, r)).chain(room_plans) {
            let inside = |p: cadaddy_geom::Vec2| p.x >= rect[0] && p.x <= rect[2] && p.y >= rect[1] && p.y <= rect[3];
            let mine: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().filter(|t| inside(t.at)).collect();
            // The view's lettering height: its circuit labels' (else all its lettering's) middle one.
            let mut heights: Vec<f64> = mine
                .iter()
                .filter(|t| super::readers::switch_designation(&t.value).is_some() || cadaddy_mepfix::sheet_facts::is_circuit_label(&t.value))
                .map(|t| t.height)
                .filter(|h| h.is_finite() && *h > 0.0)
                .collect();
            if heights.is_empty() {
                heights = mine.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
            }
            heights.sort_by(f64::total_cmp);
            let Some(text_h) = heights.get(heights.len() / 2).copied() else { continue };
            // The view's linework: its loose objects, and the symbol blocks no device was read
            // from opened up (a block may hold a legend symbol with its lettering); a block the job
            // read elsewhere is that device here too.
            let mut pieces = Vec::new();
            let mut known: Vec<([f64; 4], super::unitmarks::Symbol)> = Vec::new();
            // Its loose objects, for the switch symbols drawn as linework (Q6602).
            let mut loose: Vec<&cadaddy_doc::EntityKind> = Vec::new();
            // Its straight pieces, for the leaders its labels are set on (Q6337), the symbol
            // blocks' own too (a leader the import took into a block, Q6603).
            let mut leader_src: Vec<cadaddy_doc::EntityKind> = Vec::new();
            for e in sub.model.iter() {
                let b = cadaddy_doc::entity_bounds(&sub, e, 0);
                if b.is_empty() || b.max.x < rect[0] || b.min.x > rect[2] || b.max.y < rect[1] || b.min.y > rect[3] {
                    continue;
                }
                super::labelspot::leader_pieces(&sub, e, &drawn, &mut leader_src);
                let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else {
                    super::unitmarks::pieces(&e.kind, &mut pieces);
                    if loose.len() < super::labelspot::MAX_LEADER_SEGS {
                        loose.push(&e.kind);
                    }
                    continue;
                };
                if read_handles.contains(e.handle.hex().as_str()) {
                    continue;
                }
                if let Some((mark, kind, source)) = blocks.get(&ins.block) {
                    known.push((
                        [b.min.x, b.min.y, b.max.x, b.max.y],
                        super::unitmarks::Symbol {
                            at: b.center(),
                            size: b.width().max(b.height()),
                            kind: kind.clone(),
                            ifc: String::new(),
                            source: source.clone(),
                            mark: Some(mark.clone()),
                            powered: true,
                        },
                    ));
                }
                for part in super::modify::explode_kind(&sub, e).unwrap_or_default().iter().take(MAX_TEMPLATE_PARTS) {
                    super::unitmarks::pieces(&part.kind, &mut pieces);
                }
            }
            let scene = super::unitmarks::Scene::new(pieces, 4.0 * text_h);
            let found = super::unitmarks::find_symbols(&templates, &scene, *rect, text_h);
            let mut symbols = super::unitmarks::legend_symbols(&templates, &found);
            // A block read elsewhere is that device here, unless a legend symbol is drawn in it
            // (the legend speaks for what it draws).
            symbols.extend(
                known
                    .into_iter()
                    .filter(|(r, _)| !found.iter().any(|f| f.at.x >= r[0] && f.at.x <= r[2] && f.at.y >= r[1] && f.at.y <= r[3]))
                    .map(|(_, s)| s),
            );
            let level = job.level_at([(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0]).map_or_else(String::new, |r| r.level.clone());
            let read: Vec<&super::readers::ReadDevice> = job
                .devices
                .iter()
                .chain(out.added.iter())
                .filter(|dv| sheet_key(&dv.sheet) == key && inside(cadaddy_geom::Vec2::new(dv.at[0], dv.at[1])))
                .collect();
            let strokes = super::labelspot::Strokes::of(loose.iter().copied(), text_h);
            let leaders = super::labelspot::Leaders::of(leader_src.iter(), 4.0 * text_h).with_lettering(&mine);
            let view = super::unitmarks::View {
                sheet: &sheet,
                level: &level,
                rect: *rect,
                texts: mine,
                read,
                leaders: Some(&leaders),
                strokes: Some(&strokes),
            };
            let added = super::unitmarks::read_view(&view, &symbols, &marks);
            if !added.is_empty() {
                *out.report.entry(format!("{sheet} {title}")).or_default() += added.len();
                out.added.extend(added);
            }
        }
    }
    out
}

/// The mounting heights the typical rooms' plans print by their devices ("44\" AFF",
/// "MICROWAVE 65\" AFF" on a leader, "10\" AFF HORIZ") onto the devices stamped into the rooms
/// of each type: each note's device (where its leader ends, else the round symbol beside it, else
/// the note's own place) laid into every room of the view's type as the view goes into it; in
/// each room the notes and the devices on the same wall are paired one to one, the nearest pairs
/// first (within [`AFF_DEVICE_FT`]), a device ganged with a paired one (at its spot) taking the
/// same note.
///
/// Where an electrical sheet's notes send its devices' locations or heights to the architecture's
/// drawings ([`super::archauthority`]), the architecture's enlarged plans go first for that sheet's
/// devices, with a wider reach ([`AFF_DEFERRED_FT`]: the electrical spots are reference only): a
/// paired device takes the architecture's height, and when locations are sent there too it moves
/// to the architecture's symbol, its electrical spot kept in its record. The other sheets' notes
/// then go onto the devices still without a height, as before. What was read and done.
pub(super) fn typical_heights(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    devices: &mut [super::readers::ReadDevice],
    schedules: &[cadaddy_walk3d::PanelSchedule],
) -> TypicalNotes {
    let mut out = TypicalNotes::default();
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    if types.is_empty() || devices.is_empty() {
        return out;
    }
    let k_in = super::perceive::units_per_inch(d);
    let ft = 12.0 * k_in;
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let floor_lines = FloorLines::new(d, &room_boxes, ROOM_FIT_MARGIN_FT * ft, ft);
    let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    // Each sheet's height notes by its typical-room views, and what an electrical sheet's notes
    // send to the architecture's drawings.
    let mut sheets: Vec<NotedSheet> = Vec::new();
    let mut defers: BTreeMap<String, super::archauthority::Deferral> = BTreeMap::new();
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none()).take(MAX_STAMP_SHEETS) {
        typical_heights_sheet(d, sh, &mut defers, &types, &vocabulary, &rooms, &inside, &mut out, ft, k_in, &mut sheets);
    }
    let elevations = typical_elevations(d, job, &types, &vocabulary);
    out.elevations = elevations.len();
    // Where each device's own sheet drew it: another sheet's notes are matched to that spot even
    // after the architecture's plan moved it.
    let drawn: Vec<cadaddy_geom::Vec2> = devices.iter().map(|dv| cadaddy_geom::Vec2::new(dv.at[0], dv.at[1])).collect();
    out.deferring_sheets = defers.keys().cloned().collect();
    // Which notes went onto a device already, by (sheet, view, note, room).
    let mut used: BTreeSet<(usize, usize, usize, usize)> = BTreeSet::new();
    let mut fits: BTreeMap<(usize, usize, usize), Option<RoomFit>> = BTreeMap::new();
    for first in [true, false] {
        typical_heights_pass(
            first,
            &defers,
            &sheets,
            ft,
            &rooms,
            &bbox,
            &mut fits,
            &floor_lines,
            k_in,
            &mut used,
            devices,
            &drawn,
            schedules,
            &mut out,
            &elevations,
        );
    }
    // Last, the elevations' heights onto every typical-room device still without one.
    out.from_elevations += elevation_heights(devices, &rooms, &elevations, &sheets, &mut fits, &floor_lines, k_in, |_| true);
    out.from_elevations += elevation_luminaires(devices, &rooms, &elevations, |_| true);
    out
}

/// One sheet's typical rooms' height notes read: its views, notes and labels, the devices' symbols they mark, the rooms' fits (a step of [`typical_heights`]).
fn typical_heights_sheet(
    d: &cadaddy_doc::Drawing,
    sh: &crate::cmd::printmep::SheetRef,
    defers: &mut BTreeMap<String, crate::cmd::archauthority::Deferral>,
    types: &BTreeSet<BTreeSet<String>>,
    vocabulary: &BTreeSet<String>,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>, String)],
    inside: &dyn Fn(&[f64; 4], cadaddy_geom::Vec2) -> bool,
    out: &mut TypicalNotes,
    ft: f64,
    k_in: f64,
    sheets: &mut Vec<NotedSheet>,
) {
    let sub = super::printmep::sheet_drawing(d, sh);
    let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
    if sh.discipline.eq_ignore_ascii_case("E") {
        let said = super::archauthority::read(&texts);
        if said.any() {
            defers.entry(sheet_key(&sh.number)).or_insert(said);
        }
    }
    let mut notes: Vec<(&cadaddy_mepfix::sheet_facts::TextItem, f64)> = texts
        .iter()
        .filter_map(|t| Some((t, super::propfill::mount_height_in(&t.value)?)))
        .filter(|(_, h)| *h > 0.0 && *h < 240.0)
        .take(MAX_STAMPED)
        .collect();
    // Lettered like the sheet's other height notes: a reading of strokes many times their
    // size (lettering read off a symbol's linework) is no note.
    let mut sizes: Vec<f64> = notes.iter().map(|(t, _)| t.height).collect();
    sizes.sort_by(f64::total_cmp);
    if let Some(&mid) = sizes.get(sizes.len() / 2) {
        notes.retain(|(t, _)| t.height <= NOTE_SIZE_RATIO * mid && t.height * NOTE_SIZE_RATIO >= mid);
    }
    if notes.is_empty() {
        return;
    }
    let (views, _) = room_views(&sub, &texts, &types, &vocabulary, &rooms);
    if views.is_empty() {
        return;
    }
    // Every straight piece, and each short open polyline end to end (a leader ends on its
    // symbol: no reader of linework keeps those; a leader with a tick by its note is one).
    let mut segs: Vec<[[f64; 2]; 2]> = Vec::new();
    for e in sub.model.iter() {
        if segs.len() >= MAX_LEADER_PIECES {
            break;
        }
        match &e.kind {
            cadaddy_doc::EntityKind::Line(l) => segs.push([[l.a.x, l.a.y], [l.b.x, l.b.y]]),
            cadaddy_doc::EntityKind::LwPolyline(pl) if !pl.closed && pl.vertices.len() <= 8 => {
                segs.extend(pl.vertices.windows(2).filter_map(|w| Some([[w.first()?.p.x, w.first()?.p.y], [w.get(1)?.p.x, w.get(1)?.p.y]])));
                if pl.vertices.len() > 2
                    && let (Some(a), Some(b)) = (pl.vertices.first(), pl.vertices.last())
                {
                    segs.push([[a.p.x, a.p.y], [b.p.x, b.p.y]]);
                }
            }
            _ => {}
        }
    }
    let rounds = cadaddy_mepfix::sheet_reader::round_shapes(&sub);
    let mut noted: Vec<NotedView> = Vec::new();
    // The round symbols the notes are on.
    let mut noted_rounds: BTreeSet<usize> = BTreeSet::new();
    for (t, h) in &notes {
        let Some((vi, (title, view, words))) = views
            .iter()
            .enumerate()
            .filter(|(_, (_, r, _))| inside(r, t.at))
            .min_by(|a, b| ((a.1.1[2] - a.1.1[0]) * (a.1.1[3] - a.1.1[1])).total_cmp(&((b.1.1[2] - b.1.1[0]) * (b.1.1[3] - b.1.1[1]))))
        else {
            continue;
        };
        out.notes += 1;
        // The note's box (its lettering along its direction).
        let th = t.height.max(1e-9);
        let dir = cadaddy_geom::Vec2::from_angle(t.rotation);
        let end = t.at + dir * (NOTE_CHAR_W * th * t.value.chars().count() as f64);
        let near_note = |p: cadaddy_geom::Vec2| {
            let ab = end - t.at;
            let len2 = ab.x * ab.x + ab.y * ab.y;
            let u = if len2 > 0.0 { (((p - t.at).x * ab.x + (p - t.at).y * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
            p.dist(t.at + ab * u) <= 1.5 * th
        };
        // A leader from the note (or from its label's line just over it: `MICROWAVE` over
        // `65" AFF`): its far end. Else the round symbol nearest the note.
        let label = texts
            .iter()
            .filter(|o| {
                let dy = o.at.y - t.at.y;
                dy > 0.5 * th && dy <= NOTE_BLOCK_GAP * th && (o.at.x - t.at.x).abs() <= 1.5 * th && (o.height - th).abs() <= 0.25 * th
            })
            .min_by(|a, b| (a.at.y - t.at.y).total_cmp(&(b.at.y - t.at.y)));
        let label_box =
            label.map(|o| (o.at, o.at + cadaddy_geom::Vec2::from_angle(o.rotation) * (NOTE_CHAR_W * th * o.value.chars().count() as f64)));
        let near_label = |p: cadaddy_geom::Vec2| {
            label_box.is_some_and(|(s0, s1)| {
                let ab = s1 - s0;
                let len2 = ab.x * ab.x + ab.y * ab.y;
                let u = if len2 > 0.0 { (((p - s0).x * ab.x + (p - s0).y * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
                p.dist(s0 + ab * u) <= 1.5 * th
            })
        };
        let near_note = |p: cadaddy_geom::Vec2| near_note(p) || near_label(p);
        let leader = segs
            .iter()
            .filter_map(|sg| {
                let (a, b) = (cadaddy_geom::Vec2::new(sg[0][0], sg[0][1]), cadaddy_geom::Vec2::new(sg[1][0], sg[1][1]));
                if a.dist(b) < 2.0 * th {
                    return None;
                }
                if near_note(a) && !near_note(b) {
                    Some(b)
                } else if near_note(b) && !near_note(a) {
                    Some(a)
                } else {
                    None
                }
            })
            .max_by(|x, y| x.dist(t.at).total_cmp(&y.dist(t.at)));
        let reach = AFF_SYMBOL_FT * ft;
        let symbol = |p: cadaddy_geom::Vec2, r: f64| {
            rounds
                .iter()
                .enumerate()
                .map(|(i, (c, _))| (i, cadaddy_geom::Vec2::new(c[0], c[1])))
                .filter(|(_, c)| c.dist(p) <= r)
                .min_by(|a, b| a.1.dist(p).total_cmp(&b.1.dist(p)))
        };
        let found = match leader {
            Some(tip) => symbol(tip, 0.5 * reach),
            None => symbol(t.at, reach),
        };
        if let Some((i, _)) = found {
            noted_rounds.insert(i);
        }
        // Its device lettered as one gang of several marks (`$$`, `S-S`) by it, or at its
        // leader's end, nearer this note than any other height note: the gang's middle is the
        // spot when no round symbol is (Q6675).
        let gang = texts
            .iter()
            .filter(|o| o.height <= NOTE_SIZE_RATIO * th && o.height * NOTE_SIZE_RATIO >= th && o.at.is_finite())
            .filter_map(|o| Some((lettering_middle(o), gang_marks(&o.value)?)))
            .filter(|(c, _)| {
                let mine = note_box_dist(*c, t);
                (mine <= GANG_MARK_GAP * th || leader.is_some_and(|tip| tip.dist(*c) <= GANG_MARK_GAP * th))
                    && !notes.iter().any(|(o, _)| !std::ptr::eq(*o, *t) && note_box_dist(*c, o) < mine)
            })
            .min_by(|a, b| note_box_dist(a.0, t).total_cmp(&note_box_dist(b.0, t)));
        let at = match (found, gang) {
            (Some(f), _) => f.1,
            (None, Some((c, _))) => c,
            (None, None) => leader.unwrap_or(t.at),
        };
        let note = format!("{} on {}", t.value.trim(), sh.number);
        // Its words and its label's naming an appliance: the height of the appliance's
        // receptacle (or connection), no switch's.
        let named = spaced_words(&format!("{} {}", label.map_or("", |o| o.value.as_str()), t.value));
        let appliance = cadaddy_mepfix::wordrules::words("notes.appliance_words").iter().any(|w| named.contains(&spaced_words(w)));
        // Which appliance (`MICROWAVE`: its receptacle is the one on the microwave's circuit).
        let which = if appliance { appliance_named(&named) } else { String::new() };
        let mark = |v: &mut NotedView| {
            if let Some((_, g)) = gang {
                v.gangs.insert(v.notes.len(), g);
            }
        };
        match noted.iter_mut().find(|v| v.index == vi) {
            Some(v) => {
                mark(v);
                v.notes.push((at, *h, note, appliance, which));
            }
            None => noted.push(NotedView {
                index: vi,
                title: title.clone(),
                view: *view,
                words: words.clone(),
                notes: vec![(at, *h, note, appliance, which)],
                others: Vec::new(),
                dimensioned: BTreeMap::new(),
                gangs: gang.map(|(_, g)| (0, g)).into_iter().collect(),
            }),
        }
    }
    if noted.is_empty() {
        return;
    }
    // On the architecture's plans, the other symbols drawn like the noted ones (their size)
    // are devices too: each takes its own device, so a note doesn't go to the device beside its
    // own (a switch's note onto the receptacle under it).
    if sh.discipline.eq_ignore_ascii_case("A") {
        let sizes: Vec<f64> = noted_rounds.iter().filter_map(|i| rounds.get(*i).map(|r| r.1)).filter(|r| r.is_finite() && *r > 0.0).collect();
        let lo = sizes.iter().copied().fold(f64::INFINITY, f64::min) * 0.8;
        let hi = sizes.iter().copied().fold(0.0, f64::max) * 1.25;
        for v in &mut noted {
            let mine: Vec<(cadaddy_geom::Vec2, f64)> = rounds
                .iter()
                .map(|(c, r)| (cadaddy_geom::Vec2::new(c[0], c[1]), *r))
                .filter(|(c, _)| inside(&v.view, *c))
                .take(MAX_STAMPED)
                .collect();
            // Not a ring of a burner or a drain (another round about the same middle), not a
            // link of a coil or a row of studs (another of its size beside it).
            let lone = |c: cadaddy_geom::Vec2, r: f64| {
                !mine.iter().any(|(o, s)| {
                    let d = o.dist(c);
                    d > 1e-9 && (d <= 0.3 * r.max(*s) || ((s - r).abs() <= 0.2 * r && d <= 2.5 * r))
                })
            };
            v.others = rounds
                .iter()
                .enumerate()
                .filter(|(i, (c, r))| {
                    let c = cadaddy_geom::Vec2::new(c[0], c[1]);
                    !noted_rounds.contains(i) && *r >= lo && *r <= hi && inside(&v.view, c) && lone(c, *r)
                })
                .map(|(_, (c, _))| cadaddy_geom::Vec2::new(c[0], c[1]))
                .take(MAX_STAMPED)
                .collect();
        }
    }
    // A dimensioned enlarged plan (Q6605): each symbol its dimension strings measure from a
    // wall face or an edge stands at the dimensioned spot, not where it is drawn.
    if sh.discipline.eq_ignore_ascii_case("A") {
        let height_notes: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2, f64)> = texts
            .iter()
            .filter(|t| super::propfill::mount_height_in(&t.value).is_some() && t.height > 0.0 && t.at.is_finite())
            .take(MAX_STAMPED)
            .map(|t| (t.at, t.at + cadaddy_geom::Vec2::from_angle(t.rotation) * (NOTE_CHAR_W * t.height * t.value.chars().count() as f64), t.height))
            .collect();
        let in_height_note = |p: cadaddy_geom::Vec2| {
            height_notes.iter().any(|(a, b, th)| {
                let ab = *b - *a;
                let len2 = ab.x * ab.x + ab.y * ab.y;
                let u = if len2 > 0.0 { (((p - *a).x * ab.x + (p - *a).y * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
                p.dist(*a + ab * u) <= *th
            })
        };
        let rects: Vec<[f64; 4]> = noted.iter().map(|v| v.view).collect();
        let items = super::dimreader::items_by_rect(&sub, &rects);
        for (v, it) in noted.iter_mut().zip(&items) {
            // A value lettered in a mounting height note (`44\" AFF`, `COOKTOP 30\" AFF`) is
            // the note's, never a dimension, whatever line it sits by.
            let strings: Vec<super::dimreader::DimString> =
                super::dimreader::read(it, Some(1.0 / k_in)).strings.into_iter().filter(|st| !in_height_note(st.text_at)).collect();
            if strings.is_empty() {
                continue;
            }
            let spots: Vec<cadaddy_geom::Vec2> = v.notes.iter().map(|n| n.0).chain(v.others.iter().copied()).collect();
            let found = super::dimspot::dimensioned_spots(&strings, &spots, k_in, DIMENSIONED_MOVE_MAX_IN);
            out.dimension_settled += found.settled;
            out.dimension_too_far += found.too_far;
            let n = v.notes.len();
            for ds in found.spots {
                let slot = if ds.spot < n { v.notes.get_mut(ds.spot).map(|x| &mut x.0) } else { v.others.get_mut(ds.spot - n) };
                if let Some(at) = slot {
                    *at = ds.to;
                    v.dimensioned.insert(ds.spot, format!("{} on {} ({})", ds.why, sh.number, v.title));
                }
            }
        }
    }
    let objects = super::bspec::plan_objects(&sub);
    let mut lines: Vec<Vec<cadaddy_geom::Vec2>> = Vec::new();
    for v in &noted {
        let mine: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
            objects.iter().filter(|e| super::bspec::centre(&sub, e).is_some_and(|c| inside(&v.view, c))).copied().collect();
        lines.push(super::grids::line_samples(&mine, ft));
    }
    sheets.push(NotedSheet { number: sh.number.clone(), architecture: sh.discipline.eq_ignore_ascii_case("A"), views: noted, lines });
}

/// One pass of the typical rooms' height notes over the devices: the architecture's plans first (the sheets that defer to them), then the rest (a step of [`typical_heights`]).
fn typical_heights_pass(
    first: bool,
    defers: &BTreeMap<String, crate::cmd::archauthority::Deferral>,
    sheets: &[NotedSheet],
    ft: f64,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>, String)],
    bbox: &dyn Fn(&[cadaddy_geom::Vec2]) -> [f64; 4],
    fits: &mut BTreeMap<(usize, usize, usize), Option<RoomFit>>,
    floor_lines: &crate::cmd::guided::registration::FloorLines,
    k_in: f64,
    used: &mut BTreeSet<(usize, usize, usize, usize)>,
    devices: &mut [crate::cmd::readers::ReadDevice],
    drawn: &[cadaddy_geom::Vec2],
    schedules: &[cadaddy_walk3d::PanelSchedule],
    out: &mut TypicalNotes,
    elevations: &[TypeElevation],
) {
    let deferral = |dv: &super::readers::ReadDevice| defers.get(&sheet_key(&dv.sheet));
    if first && defers.is_empty() {
        return;
    }
    for (si, sheet) in sheets.iter().enumerate() {
        if first && !sheet.architecture {
            continue;
        }
        let reach = if first { AFF_DEFERRED_FT * ft } else { AFF_DEVICE_FT * ft };
        for (vi, (v, lines)) in sheet.views.iter().zip(&sheet.lines).enumerate() {
            for (ri, (name, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == v.words) {
                let b = bbox(outline);
                // Only where the view lies on the room by its lines: a share of its box is no
                // place to tell one device from the next.
                let fit = *fits
                    .entry((si, vi, ri))
                    .or_insert_with(|| rigid_room_fit(lines, v.view, b, &floor_lines, ROOM_FIT_MARGIN_FT * ft, 6.0 * k_in).map(|f| f.0));
                let Some(fit) = fit else { continue };
                let label = stamped_room(name, number, ri);
                // The devices given a spot here (a ganged one with its partner's).
                let mut done: BTreeSet<usize> = BTreeSet::new();
                // The notes first; then, on the architecture's plan for a sheet sending its
                // locations there, its un-noted symbols for the devices still without one
                // (index `notes.len() + i`; near a wall only, and nearer: a device on a wall).
                for unnoted in [false, true] {
                    if unnoted && !first {
                        continue;
                    }
                    let on_wall = |q: cadaddy_geom::Vec2| super::archauthority::wall_dist(q, outline).is_some_and(|w| w <= ROOM_WALL_FT * ft);
                    let from = if unnoted { v.notes.len() } else { 0 };
                    let spots: Vec<(usize, cadaddy_geom::Vec2)> = if unnoted { v.others.as_slice() } else { &[] }
                        .iter()
                        .copied()
                        .chain(v.notes.iter().filter(|_| !unnoted).map(|n| n.0))
                        .enumerate()
                        .map(|(i, at)| (i + from, at))
                        .filter(|(ni, _)| !used.contains(&(si, vi, *ni, ri)))
                        .filter_map(|(ni, at)| {
                            let q = place_in_room([at.x, at.y], v.view, b, fit)?;
                            let q = cadaddy_geom::Vec2::new(q[0], q[1]);
                            (!unnoted || on_wall(q)).then_some((ni, q))
                        })
                        .collect();
                    if spots.is_empty() {
                        continue;
                    }
                    let reach = if unnoted { reach.min(UNNOTED_FT * ft) } else { reach };
                    let mine: Vec<usize> = devices
                        .iter()
                        .enumerate()
                        .filter(|(j, dv)| dv.room == label && dv.level == *level && !ceiling_kind(device_kind_of(dv)) && !done.contains(j))
                        .filter(|(_, dv)| {
                            if first {
                                deferral(dv).is_some() && !dv.aff_note.contains(AFF_ARCH_MARK) && dv.located.is_empty()
                            } else {
                                // (A device whose sheet sends its spots there had the architecture's turn.)
                                dv.aff_in.is_none() && !(sheet.architecture && deferral(dv).is_some())
                            }
                        })
                        .map(|(j, _)| j)
                        .collect();
                    if mine.is_empty() {
                        continue;
                    }
                    let at_of = |j: usize| {
                        let now =
                            devices.get(j).map_or(cadaddy_geom::Vec2::new(f64::NAN, f64::NAN), |dv| cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]));
                        if sheet.architecture { now } else { drawn.get(j).copied().unwrap_or(now) }
                    };
                    let points: Vec<cadaddy_geom::Vec2> = mine.iter().map(|j| at_of(*j)).collect();
                    let note_points: Vec<cadaddy_geom::Vec2> = spots.iter().map(|s| s.1).collect();
                    let wall = |i: usize, j: usize| match (note_points.get(i), points.get(j)) {
                        (Some(p), Some(q)) => super::archauthority::same_wall(*p, *q, outline, ROOM_WALL_FT * ft, ft),
                        _ => false,
                    };
                    // The appliance each device's circuit feeds, by its schedule line
                    // (`U-4`: panel U circuit 4, `MICROWAVE`); empty when the line names none.
                    let fed: Vec<String> =
                        mine.iter().map(|k| devices.get(*k).map_or_else(String::new, |dv| circuit_appliance(&dv.circuit, schedules))).collect();
                    // Paired nearest first; when a gang takes a device another pair wanted, the
                    // rest are paired again without it.
                    let mut spot_free = vec![true; spots.len()];
                    for _ in 0..MAX_PAIR_ROUNDS {
                        // An appliance's note goes to a receptacle or connection: the one on the
                        // circuit the schedule gives that appliance when the room has it, never
                        // one whose circuit the schedule gives another appliance (Q6344).
                        let fits_kind = |i: usize, j: usize| {
                            let fed_j = fed.get(j).map_or("", String::as_str);
                            // The receptacle on an appliance's circuit is kept for that
                            // appliance's note when the view has one: no other note takes it.
                            let kept = |n: &(cadaddy_geom::Vec2, f64, String, bool, String)| {
                                !fed_j.is_empty() && v.notes.iter().any(|o| o.3 && o.4 == fed_j) && !(n.3 && n.4 == fed_j)
                            };
                            let Some(n) = spots.get(i).and_then(|(ni, _)| v.notes.get(*ni)) else {
                                return fed_j.is_empty() || !v.notes.iter().any(|o| o.3 && o.4 == fed_j);
                            };
                            if kept(n) {
                                return false;
                            }
                            if !n.3 {
                                return true;
                            }
                            mine.get(j).and_then(|k| devices.get(*k)).is_some_and(feeds_appliance) && appliance_fits(&n.4, fed_j, &fed)
                        };
                        // An appliance's note and the room's receptacle on that appliance's
                        // circuit are one device wherever the two plans draw it: the
                        // architecture's spot is where it goes, on whichever wall.
                        let by_circuit = |i: usize, j: usize| {
                            spots
                                .get(i)
                                .and_then(|(ni, _)| v.notes.get(*ni))
                                .is_some_and(|n| n.3 && !n.4.is_empty() && fed.get(j).is_some_and(|f| *f == n.4))
                        };
                        let near = |i: usize, j: usize| note_points.get(i).zip(points.get(j)).is_some_and(|(p, q)| p.dist(*q) <= reach) && wall(i, j);
                        let free = |i: usize, j: usize| {
                            spot_free.get(i).copied().unwrap_or(false)
                                && mine.get(j).is_some_and(|k| !done.contains(k))
                                && (near(i, j) || by_circuit(i, j))
                                && fits_kind(i, j)
                        };
                        let pairs = super::archauthority::pair(&note_points, &points, f64::MAX, free);
                        if pairs.is_empty() {
                            break;
                        }
                        let mut stale = false;
                        for (i, j) in pairs {
                            let (Some((ni, q)), Some(&dj)) = (spots.get(i), mine.get(j)) else { continue };
                            if done.contains(&dj) {
                                stale = true;
                                break;
                            }
                            if let Some(f) = spot_free.get_mut(i) {
                                *f = false;
                            }
                            used.insert((si, vi, *ni, ri));
                            // A symbol with no note: only a spot (on the architecture's plan, for a
                            // sheet sending its locations there).
                            let noted = v.notes.get(*ni);
                            if noted.is_none() && !first {
                                continue;
                            }
                            let Some(&was) = points.get(j) else { continue };
                            // The devices ganged with it (its spot) take the same note.
                            let gang: Vec<usize> = mine
                                .iter()
                                .zip(&points)
                                .filter(|(k, p)| {
                                    **k == dj
                                        || (p.dist(was) <= GANG_FT * ft && super::archauthority::same_wall(**p, was, outline, ROOM_WALL_FT * ft, ft))
                                })
                                .map(|(k, _)| *k)
                                .filter(|k| !done.contains(k))
                                .collect();
                            // The plan letters its device as one gang of several (`$$` under
                            // the note, Q6675): the devices of that family nearest its spot on
                            // its wall, within reach, are that gang's others: each takes the
                            // note, the spot and one gang key.
                            let mut gang = gang;
                            let lettered =
                                v.gangs.get(ni).copied().filter(|(_, fam)| devices.get(dj).is_some_and(|dv| gang_family(&read_kind(dv)) == *fam));
                            if let (Some((count, fam)), Some(&spot)) = (lettered, note_points.get(i)) {
                                let mut others: Vec<(f64, usize)> = mine
                                    .iter()
                                    .zip(&points)
                                    .filter(|(k, p)| {
                                        !gang.contains(k)
                                            && !done.contains(k)
                                            && devices.get(**k).is_some_and(|dv| gang_family(&read_kind(dv)) == fam)
                                            && p.dist(spot) <= reach
                                            && super::archauthority::same_wall(spot, **p, outline, ROOM_WALL_FT * ft, ft)
                                    })
                                    .map(|(k, p)| (p.dist(spot), *k))
                                    .collect();
                                others.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                                gang.extend(others.into_iter().map(|(_, k)| k).take(count.saturating_sub(gang.len())));
                            }
                            let lettered = lettered.filter(|_| gang.len() >= 2);
                            // Where each of a lettered gang stands: side by side along its wall
                            // at the spot, the box's per-gang width apart, in the order its own
                            // sheet drew them.
                            let mut slots: BTreeMap<usize, cadaddy_geom::Vec2> = BTreeMap::new();
                            let mut gang_key = String::new();
                            if lettered.is_some() {
                                let along = super::archauthority::wall_along(*q, outline).unwrap_or(cadaddy_geom::Vec2::new(1.0, 0.0));
                                let drawn_at = |k: usize| mine.iter().position(|m| *m == k).and_then(|x| points.get(x)).map_or(0.0, |p| p.dot(along));
                                let mut order = gang.clone();
                                order.sort_by(|a, b| drawn_at(*a).total_cmp(&drawn_at(*b)).then(a.cmp(b)));
                                let step = super::walllayout::box_per_gang_in() * k_in;
                                let mid = (order.len() as f64 - 1.0) / 2.0;
                                for (rank, k) in order.iter().enumerate() {
                                    slots.insert(*k, *q + along * ((rank as f64 - mid) * step));
                                }
                                gang_key = format!(
                                    "{} gang of {} under {} at {:.1},{:.1} {label} {level}",
                                    sheet.number,
                                    gang.len(),
                                    noted.map_or("", |n| n.2.as_str()),
                                    q.x,
                                    q.y
                                );
                                out.lettered_gangs += 1;
                            }
                            done.extend(gang.iter().copied());
                            for k in gang {
                                let Some(dv) = devices.get_mut(k) else { continue };
                                if !first && dv.aff_in.is_some() {
                                    continue;
                                }
                                if !gang_key.is_empty() && dv.gang.is_empty() {
                                    dv.gang.clone_from(&gang_key);
                                }
                                let said = defers.get(&sheet_key(&dv.sheet));
                                if first {
                                    let Some(said) = said else { continue };
                                    let why = format!("{AFF_ARCH_MARK} {}: {}", sheet_key(&dv.sheet), said.note);
                                    let one_of = lettered.map_or_else(String::new, |(_, fam)| {
                                        format!("; one {fam} of the gang of {} its plan letters under the note, in one box", slots.len())
                                    });
                                    if let Some((_, h, note, _, _)) = noted
                                        && (said.heights || dv.aff_in.is_none())
                                    {
                                        dv.aff_in = Some(*h);
                                        dv.aff_note = format!("{note} ({why}){one_of}");
                                        out.set += 1;
                                        out.from_architecture += 1;
                                    }
                                    if said.locations {
                                        let to = slots.get(&k).copied().unwrap_or(*q);
                                        let moved = cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]).dist(to) / ft;
                                        if moved > 0.05 {
                                            dv.located = format!(
                                                "at its symbol on {} ({}) ({why}); the electrical plan's spot was {:.1} ft away at [{:.2}, {:.2}] ft",
                                                sheet.number,
                                                v.title,
                                                moved,
                                                dv.at[0] / ft,
                                                dv.at[1] / ft
                                            );
                                            if let Some(why) = v.dimensioned.get(ni) {
                                                dv.located.push_str(&format!("; at its dimensioned spot, not its drawn symbol: {why}"));
                                                out.dimensioned += 1;
                                            }
                                            dv.located.push_str(&one_of);
                                            let off = cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]) - was;
                                            dv.at = match slots.get(&k) {
                                                Some(slot) => [slot.x, slot.y],
                                                None => [q.x + off.x, q.y + off.y],
                                            };
                                            out.moved += 1;
                                        }
                                    }
                                } else if let Some((_, h, note, _, _)) = noted {
                                    dv.aff_in = Some(*h);
                                    dv.aff_note.clone_from(note);
                                    if let Some((_, fam)) = lettered {
                                        dv.aff_note.push_str(&format!(
                                            "; one {fam} of the gang of {} its plan letters under the note, in one box",
                                            slots.len()
                                        ));
                                    }
                                    out.set += 1;
                                }
                            }
                        }
                        if !stale {
                            break;
                        }
                    }
                }
            }
        }
    }
    // Then the architecture's interior elevations, for the devices whose sheets send their
    // heights there and still have none.
    if first {
        out.from_elevations +=
            elevation_heights(devices, &rooms, &elevations, &sheets, fits, &floor_lines, k_in, |dv| deferral(dv).is_some_and(|w| w.heights));
        out.from_elevations += elevation_luminaires(devices, &rooms, &elevations, |dv| deferral(dv).is_some_and(|w| w.heights));
    }
}

/// A typical room type's interior elevation on an architecture's sheet ("TWIN SUITE - BED
/// WALL"): the type's words, its sheet and title, and the devices it draws.
pub(super) struct TypeElevation {
    pub(super) words: BTreeSet<String>,
    pub(super) sheet: String,
    pub(super) title: String,
    pub(super) items: Vec<super::archauthority::ElevItem>,
    /// How long its wall is (inches, its floor line end to end); 0 when its floor line wasn't found.
    pub(super) width: f64,
}

/// The scale a view prints (`1/2" = 1'-0"`), as the scale reader gives it.
pub(super) fn view_scale(v: &cadaddy_mepfix::sheet_facts::ViewTitle) -> Option<f64> {
    v.scale_text.as_deref().and_then(cadaddy_mepfix::sheet_reader::parse_scale).filter(|x| x.is_finite() && *x > 0.0)
}

/// The scale a sheet came in at (its typical plans lie on the floor one to one): the scale most of
/// its plan views print, else the one the set's classification gives the sheet. A view at another
/// is that much bigger or smaller.
pub(super) fn sheet_plan_scale(
    sh: &super::printmep::SheetRef,
    views: &[cadaddy_mepfix::sheet_facts::ViewTitle],
    types: &BTreeSet<BTreeSet<String>>,
    vocabulary: &BTreeSet<String>,
) -> Option<f64> {
    let mut plan_scales: BTreeMap<u64, usize> = BTreeMap::new();
    // (A title wrapped onto two lines reads as its second, "TWIN SUITE - ADA (TUB)": a view
    // naming a room type that isn't an elevation, section or detail is one of its plans too.)
    for v in views.iter().filter(|v| {
        let up = v.title.to_ascii_uppercase();
        let side_view = [" WALL", "ELEVATION", "SECTION", "DETAIL"].iter().any(|w| up.contains(w));
        up.contains("PLAN")
            || up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "RCP")
            || (!side_view && types.contains(&type_words(&v.title, Some(vocabulary))))
    }) {
        if let Some(x) = view_scale(v) {
            *plan_scales.entry(x.to_bits()).or_default() += 1;
        }
    }
    plan_scales
        .iter()
        .max_by_key(|(_, n)| **n)
        .map(|(b, _)| f64::from_bits(*b))
        .or_else(|| sh.scale_text.as_deref().and_then(cadaddy_mepfix::sheet_reader::parse_scale).filter(|x| x.is_finite() && *x > 0.0))
}

/// Whether a text is a finished-floor level marker's label (`F.F.`, `FIN. FLOOR`).
pub(super) fn floor_marker(v: &str) -> bool {
    let u: String = v.to_ascii_uppercase().chars().filter(|c| !c.is_whitespace()).collect();
    u == "F.F." || u == "FF" || u.starts_with("FIN.FLOOR") || u.starts_with("FINISHFLOOR")
}

/// Whether a text reads like an item's tag on an elevation (`L-12`, `W2`): one short word with
/// a letter and a digit.
pub(super) fn elevation_tag(v: &str) -> bool {
    let t = v.trim();
    !t.is_empty()
        && t.len() <= 10
        && !t.contains(char::is_whitespace)
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars().any(|c| c.is_ascii_alphabetic())
}

/// A closed outline of four corners whose sides run square to the sheet: its box.
pub(super) fn square_box(pl: &cadaddy_doc::LwPolyline) -> Option<[f64; 4]> {
    let mut pts: Vec<cadaddy_geom::Vec2> = pl.vertices.iter().map(|v| cadaddy_geom::Vec2::new(v.p.x, v.p.y)).collect();
    if pts.len() == 5 && pts.first().zip(pts.last()).is_some_and(|(a, b)| a.dist(*b) < 1e-6) {
        pts.pop();
    } else if !pl.closed {
        return None;
    }
    if pts.len() != 4 {
        return None;
    }
    let b = pts.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
        [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
    });
    let eps = 1e-3 * ((b[2] - b[0]) + (b[3] - b[1])).max(1e-9);
    let square = (0..4).all(|i| match (pts.get(i), pts.get((i + 1) % 4)) {
        (Some(a), Some(c)) => (a.x - c.x).abs() <= eps || (a.y - c.y).abs() <= eps,
        _ => false,
    });
    (square && b.iter().all(|v| v.is_finite())).then_some(b)
}

/// The typical room types' interior elevations on the job's architecture sheets: each view's
/// faceplates and tagged wall luminaires ([`super::archauthority::elevation_items`]), measured over
/// its floor line (the middle of its F.F. level marker) at its printed scale.
pub(super) fn typical_elevations(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    types: &BTreeSet<BTreeSet<String>>,
    vocabulary: &BTreeSet<String>,
) -> Vec<TypeElevation> {
    let mut out = Vec::new();
    if types.is_empty() {
        return out;
    }
    let k_in = super::perceive::units_per_inch(d);
    let upf = 12.0 * k_in;
    let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none() && r.discipline.eq_ignore_ascii_case("A")).take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        if !texts.iter().any(|t| floor_marker(&t.value)) {
            continue;
        }
        let views = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts);
        let elevations: Vec<&cadaddy_mepfix::sheet_facts::ViewTitle> = views
            .iter()
            .filter(|v| {
                let up = v.title.to_ascii_uppercase();
                (up.contains(" WALL") || up.contains("ELEVATION"))
                    && !up.contains("RCP")
                    && v.region.is_some()
                    && view_room_type(&v.title, types, vocabulary).is_some()
            })
            .collect();
        if elevations.is_empty() {
            continue;
        }
        let sheet_scale = sheet_plan_scale(sh, &views, types, vocabulary);
        let rounds = cadaddy_mepfix::sheet_reader::round_shapes(&sub);
        // Its square boxes, its other small closed shapes (an outlet's face in a faceplate), and its
        // straight pieces (a leader end to end too).
        let mut boxes: Vec<[f64; 4]> = Vec::new();
        let mut faces: Vec<[f64; 4]> = Vec::new();
        let mut segs: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)> = Vec::new();
        for e in sub.model.iter().take(MAX_ELEVATION_OBJECTS) {
            match &e.kind {
                cadaddy_doc::EntityKind::Line(l) => segs.push((cadaddy_geom::Vec2::new(l.a.x, l.a.y), cadaddy_geom::Vec2::new(l.b.x, l.b.y))),
                cadaddy_doc::EntityKind::LwPolyline(pl) => {
                    if let Some(b) = square_box(pl) {
                        boxes.push(b);
                    } else if pl.closed && pl.vertices.len() >= 4 && faces.len() < MAX_ELEVATION_OBJECTS {
                        let b = pl.vertices.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, v| {
                            [b[0].min(v.p.x), b[1].min(v.p.y), b[2].max(v.p.x), b[3].max(v.p.y)]
                        });
                        if b.iter().all(|v| v.is_finite()) {
                            faces.push(b);
                        }
                    } else if !pl.closed && pl.vertices.len() <= 8 {
                        let pts: Vec<cadaddy_geom::Vec2> = pl.vertices.iter().map(|v| cadaddy_geom::Vec2::new(v.p.x, v.p.y)).collect();
                        segs.extend(pts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))));
                        if let (Some(a), Some(b)) = (pts.first(), pts.last())
                            && pts.len() > 2
                        {
                            segs.push((*a, *b));
                        }
                    }
                }
                _ => {}
            }
        }
        for v in elevations {
            let Some(r) = v.region else { continue };
            let factor = match (sheet_scale, view_scale(v)) {
                (Some(a), Some(b)) => a / b,
                _ => 1.0,
            };
            if !(factor.is_finite() && factor > 0.0) {
                continue;
            }
            // Its level markers stand past its linework.
            let m = ELEVATION_MARKER_FT * upf;
            let around = [r[0] - m, r[1] - m, r[2] + m, r[3] + m];
            // The floor line: through the middle of the F.F. marker by its label.
            let floor = texts.iter().filter(|t| inside(&around, t.at) && floor_marker(&t.value)).find_map(|t| {
                rounds
                    .iter()
                    .map(|(c, _)| cadaddy_geom::Vec2::new(c[0], c[1]))
                    .filter(|c| c.dist(t.at) <= ELEVATION_MARKER_TEXTS * t.height)
                    .min_by(|a, b| a.dist(t.at).total_cmp(&b.dist(t.at)))
                    .map(|c| c.y)
            });
            let Some(floor) = floor else { continue };
            let inch = k_in / factor;
            // Its wall end to end: the floor line's pieces (lines, and boxes standing on it).
            let flat = |a: cadaddy_geom::Vec2, b: cadaddy_geom::Vec2| (a.y - b.y).abs() <= 0.25 * inch && (a.y - floor).abs() <= inch;
            let ends = segs
                .iter()
                .filter(|(a, b)| flat(*a, *b) && inside(&around, *a) && inside(&around, *b))
                .flat_map(|(a, b)| [a.x, b.x])
                .chain(
                    boxes
                        .iter()
                        .filter(|q| {
                            (q[1] - floor).abs() <= inch
                                && inside(&around, cadaddy_geom::Vec2::new(q[0], q[1]))
                                && inside(&around, cadaddy_geom::Vec2::new(q[2], q[1]))
                        })
                        .flat_map(|q| [q[0], q[2]]),
                )
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
            let (left, width) = if ends.1 - ends.0 >= ELEVATION_MIN_WALL_IN * inch { (ends.0, (ends.1 - ends.0) / inch) } else { (r[0], 0.0) };
            let mine: Vec<[f64; 4]> = boxes
                .iter()
                .filter(|b| inside(&r, cadaddy_geom::Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)))
                .take(MAX_STAMPED)
                .copied()
                .collect();
            let tags: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
                texts.iter().filter(|t| inside(&around, t.at) && elevation_tag(&t.value)).collect();
            let by_tag = |p: cadaddy_geom::Vec2| {
                tags.iter().any(|t| {
                    let end = t.at + cadaddy_geom::Vec2::from_angle(t.rotation) * (NOTE_CHAR_W * t.height * t.value.chars().count() as f64);
                    let ab = end - t.at;
                    let len2 = ab.x * ab.x + ab.y * ab.y;
                    let u = if len2 > 0.0 { (((p - t.at).x * ab.x + (p - t.at).y * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
                    p.dist(t.at + ab * u) <= 1.5 * t.height
                })
            };
            // A bar a leader from a tag ends on.
            let tagged = |b: &[f64; 4]| {
                let g = [b[0] - inch, b[1] - inch, b[2] + inch, b[3] + inch];
                segs.iter().any(|(a, c)| match (inside(&g, *a), inside(&g, *c)) {
                    (true, false) => by_tag(*c),
                    (false, true) => by_tag(*a),
                    _ => false,
                })
            };
            let mine_faces: Vec<[f64; 4]> = faces
                .iter()
                .filter(|b| inside(&r, cadaddy_geom::Vec2::new((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0)))
                .take(MAX_STAMPED)
                .copied()
                .collect();
            let items = super::archauthority::elevation_items(&mine, &mine_faces, tagged, floor, inch, left);
            if !items.is_empty() {
                out.push(TypeElevation {
                    words: type_words(&v.title, Some(vocabulary)),
                    sheet: sh.number.clone(),
                    title: v.title.clone(),
                    items,
                    width,
                });
            }
        }
    }
    out
}

/// The height a typical room type's interior elevations draw its wall luminaires at (their
/// tagged bars, all at one height within [`ELEVATION_LUMINAIRE_SPREAD_IN`]), onto the wall
/// luminaires of its rooms an electrical sheet draws with no height yet that `may` allows. A type
/// whose elevations draw them at several heights gives none (which is which can't be told). The
/// devices that took one.
pub(super) fn elevation_luminaires(
    devices: &mut [super::readers::ReadDevice],
    rooms: &[JobRoom],
    elevations: &[TypeElevation],
    may: impl Fn(&super::readers::ReadDevice) -> bool,
) -> usize {
    let mut set = 0usize;
    let mut by_type: BTreeMap<&BTreeSet<String>, Vec<(f64, &TypeElevation)>> = BTreeMap::new();
    for e in elevations {
        for bar in e.items.iter().filter(|i| i.luminaire) {
            by_type.entry(&e.words).or_default().push((bar.aff, e));
        }
    }
    for (words, bars) in by_type {
        let lo = bars.iter().map(|b| b.0).fold(f64::INFINITY, f64::min);
        let hi = bars.iter().map(|b| b.0).fold(f64::NEG_INFINITY, f64::max);
        // (None at all, or more than one height: no height for the type.)
        let spread = hi - lo;
        if !spread.is_finite() || spread > ELEVATION_LUMINAIRE_SPREAD_IN {
            continue;
        }
        let aff = ((lo + hi) / 2.0 * 4.0).round() / 4.0;
        let mut seen: Vec<String> = Vec::new();
        for (_, e) in &bars {
            let v = format!("{} {}", e.sheet, e.title);
            if !seen.contains(&v) {
                seen.push(v);
            }
        }
        let note = format!(
            "{aff:.0}\" AFF to its middle: the type's interior elevations draw its wall luminaires there ({})",
            seen.iter().take(4).cloned().collect::<Vec<_>>().join(", ")
        );
        let labels: BTreeSet<(String, String)> = rooms
            .iter()
            .enumerate()
            .filter(|(_, (n, _, _, _))| type_words(n, None) == *words)
            .map(|(ri, (name, level, _, number))| (stamped_room(name, number, ri), level.clone()))
            .collect();
        for dv in devices.iter_mut() {
            let wall_luminaire = device_kind_of(dv).to_ascii_lowercase().replace('_', " ").contains("wall luminaire");
            let electrical = cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(&dv.sheet)).eq_ignore_ascii_case("E");
            if wall_luminaire && electrical && dv.aff_in.is_none() && labels.contains(&(dv.room.clone(), dv.level.clone())) && may(dv) {
                dv.aff_in = Some(aff);
                dv.aff_note.clone_from(&note);
                set += 1;
            }
        }
    }
    set
}

/// The heights the typical rooms' interior elevations draw, onto their devices with none yet
/// that `may` allows. Each elevation is laid on the row of the architecture's plan symbols (in the
/// same type's plan view on its sheet) its faceplates match ([`super::archauthority::register_way`]: at
/// least two, better than on any other row, the view as long that way as the elevation is wide);
/// then in every room of the type the view lies on, the device at each matched symbol takes its
/// faceplate's height, and the wall luminaire by each of its bars the bar's. The devices that
/// took one.
#[allow(clippy::too_many_arguments)]
pub(super) fn elevation_heights(
    devices: &mut [super::readers::ReadDevice],
    rooms: &[JobRoom],
    elevations: &[TypeElevation],
    sheets: &[NotedSheet],
    fits: &mut BTreeMap<(usize, usize, usize), Option<RoomFit>>,
    floor_lines: &FloorLines,
    k_in: f64,
    may: impl Fn(&super::readers::ReadDevice) -> bool,
) -> usize {
    let mut set = 0usize;
    let ft = 12.0 * k_in;
    if elevations.is_empty() || !(k_in.is_finite() && k_in > 0.0) {
        return set;
    }
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    for e in elevations {
        for (si, sheet) in sheets.iter().enumerate().filter(|(_, sh)| sh.architecture && sheet_key(&sh.number) == sheet_key(&e.sheet)) {
            for (vi, (v, lines)) in sheet.views.iter().zip(&sheet.lines).enumerate().filter(|(_, (v, _))| v.words == e.words) {
                let symbols: Vec<cadaddy_geom::Vec2> = v.notes.iter().map(|n| n.0).chain(v.others.iter().copied()).collect();
                // The heights the plan's notes give its symbols (none for an un-noted one).
                let noted_h: Vec<Option<f64>> = v.notes.iter().map(|n| Some(n.1)).chain(v.others.iter().map(|_| None)).collect();
                let plates: Vec<f64> = e.items.iter().filter(|i| !i.luminaire).map(|i| i.along).collect();
                let plate_items: Vec<&super::archauthority::ElevItem> = e.items.iter().filter(|i| !i.luminaire).collect();
                // The view's rows of symbols (along x, then along y): the row and way the faceplates
                // lie on: the most faceplates on symbols, then the most heights agreeing with the
                // symbols' notes (two faceplates fit either way: their heights tell), then the
                // view's ends nearest the wall's. (axis, the row's line across, its symbols, the
                // registration, its rank)
                type Ranked = (usize, f64, Vec<usize>, super::archauthority::Registration, (usize, i64, f64, i64, i64));
                let mut best: Option<Ranked> = None;
                let mut tie = false;
                for axis in [0usize, 1] {
                    let along_of = |p: &cadaddy_geom::Vec2| if axis == 0 { p.x } else { p.y };
                    let across_of = |p: &cadaddy_geom::Vec2| if axis == 0 { p.y } else { p.x };
                    let (lo, hi) = if axis == 0 { (v.view[0], v.view[2]) } else { (v.view[1], v.view[3]) };
                    let length = (hi - lo) / k_in;
                    if e.width > 0.0 && (length - e.width).abs() > ELEVATION_LENGTH_TOL_IN.max(0.2 * e.width) {
                        continue;
                    }
                    let mut order: Vec<(usize, f64)> = symbols.iter().enumerate().map(|(i, p)| (i, across_of(p))).collect();
                    order.sort_by(|a, b| a.1.total_cmp(&b.1));
                    let mut rows: Vec<Vec<usize>> = Vec::new();
                    for (i, _) in order {
                        let Some(p) = symbols.get(i) else { continue };
                        // (Within a foot of the row's first: a row never creeps across the room.)
                        match rows.last_mut() {
                            Some(r)
                                if r.first().and_then(|l| symbols.get(*l)).is_some_and(|q| across_of(p) - across_of(q) <= ELEVATION_ROW_FT * ft) =>
                            {
                                r.push(i)
                            }
                            _ => rows.push(vec![i]),
                        }
                    }
                    for row in rows.into_iter().filter(|r| r.len() >= ELEVATION_MIN_PAIRS) {
                        let alongs: Vec<f64> = row.iter().filter_map(|i| symbols.get(*i)).map(|p| (along_of(p) - lo) / k_in).collect();
                        let across = row.iter().filter_map(|i| symbols.get(*i)).map(across_of).sum::<f64>() / row.len() as f64;
                        for reversed in [false, true] {
                            let Some(reg) =
                                super::archauthority::register_way(&plates, &alongs, length, ELEVATION_TOL_IN, ELEVATION_MIN_PAIRS, reversed)
                            else {
                                continue;
                            };
                            let (mut agree, mut disagree) = (0i64, 0i64);
                            for (i, k) in &reg.pairs {
                                if let (Some(p), Some(h)) = (plate_items.get(*i), row.get(*k).and_then(|s| noted_h.get(*s)).copied().flatten()) {
                                    if (p.aff - h).abs() <= ELEVATION_AGREE_IN {
                                        agree += 1;
                                    } else {
                                        disagree += 1;
                                    }
                                }
                            }
                            let off = (reg.shift - if reversed { length } else { 0.0 }).abs();
                            let rank = (reg.pairs.len(), agree - disagree, off, agree, disagree);
                            match &best {
                                Some((.., b)) if rank.0 == b.0 && rank.1 == b.1 && (rank.2 - b.2).abs() < 1e-6 => tie = true,
                                Some((.., b)) if rank.0 < b.0 || (rank.0 == b.0 && (rank.1 < b.1 || (rank.1 == b.1 && rank.2 > b.2))) => {}
                                _ => {
                                    tie = false;
                                    best = Some((axis, across, row.clone(), reg, rank));
                                }
                            }
                        }
                    }
                }
                // Taken only on evidence: no faceplate's height against its symbol's note, and three
                // faceplates on symbols or one height agreeing with its note.
                let (Some((_, _, row, reg, rank)), false) = (best, tie) else { continue };
                if rank.4 > 0 || (rank.0 < 3 && rank.3 < 1) {
                    continue;
                }
                // The view's spots and the heights there: each matched symbol's.
                let spots: Vec<(cadaddy_geom::Vec2, f64, &str)> = reg
                    .pairs
                    .iter()
                    .filter_map(|(i, k)| {
                        let item = plate_items.get(*i)?;
                        Some((*symbols.get(*row.get(*k)?)?, item.aff, if item.receptacle { "receptacle's faceplate" } else { "faceplate" }))
                    })
                    .collect();
                for (ri, (name, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == v.words) {
                    let b = bbox(outline);
                    let fit = *fits
                        .entry((si, vi, ri))
                        .or_insert_with(|| rigid_room_fit(lines, v.view, b, floor_lines, ROOM_FIT_MARGIN_FT * ft, 6.0 * k_in).map(|f| f.0));
                    let Some(fit) = fit else { continue };
                    let label = stamped_room(name, number, ri);
                    for (p, aff, what) in &spots {
                        let Some(q) = place_in_room([p.x, p.y], v.view, b, fit) else { continue };
                        let q = cadaddy_geom::Vec2::new(q[0], q[1]);
                        // On the room's perimeter (an elevation shows a wall of the room, not a
                        // counter or a partition in it): by its box, a traced outline being rough.
                        let edge = (q.x - b[0]).abs().min((q.x - b[2]).abs()).min((q.y - b[1]).abs()).min((q.y - b[3]).abs());
                        if edge > ROOM_WALL_FT * ft {
                            continue;
                        }
                        let luminaire = false;
                        let reach = ELEVATION_DEVICE_FT * ft;
                        // The room's electrical device there (the plan's symbols are its devices); it
                        // takes the height only if nothing gave it one (no passing it to the next).
                        let found = devices
                            .iter()
                            .enumerate()
                            .filter(|(_, dv)| dv.room == label && dv.level == *level && !ceiling_kind(device_kind_of(dv)))
                            .filter(|(_, dv)| cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(&dv.sheet)).eq_ignore_ascii_case("E"))
                            .filter(|(_, dv)| device_kind_of(dv).contains("luminaire") == luminaire)
                            // A faceplate with outlets in it is a receptacle's (or an outlet's);
                            // a plain one never a receptacle's.
                            .filter(|(_, dv)| {
                                let k = device_kind_of(dv).to_ascii_lowercase();
                                let socket = k.contains("receptacle") || k.contains("outlet");
                                match *what {
                                    "receptacle's faceplate" => socket,
                                    "faceplate" => !k.contains("receptacle"),
                                    _ => true,
                                }
                            })
                            .map(|(j, dv)| (j, q.dist(cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]))))
                            .filter(|(_, dd)| *dd <= reach)
                            .min_by(|a, b| a.1.total_cmp(&b.1));
                        if let Some(dv) = found.and_then(|(j, _)| devices.get_mut(j)).filter(|dv| dv.aff_in.is_none() && may(dv)) {
                            dv.aff_in = Some((aff * 4.0).round() / 4.0);
                            dv.aff_note = format!(
                                "{aff:.0}\" AFF to its middle, its {what} measured on {} {} (the interior elevation, at its printed scale)",
                                e.sheet, e.title
                            );
                            set += 1;
                        }
                    }
                }
            }
        }
    }
    set
}

/// Objects of a sheet looked at for its elevations' faceplates and leaders, at most.
pub(super) const MAX_ELEVATION_OBJECTS: usize = 600_000;
/// A level marker's round is within this many of its label's text heights.
pub(super) const ELEVATION_MARKER_TEXTS: f64 = 6.0;
/// An elevation's faceplate lands on a plan symbol within this (inches along the wall).
pub(super) const ELEVATION_TOL_IN: f64 = 10.0;
/// A faceplate's height agrees with its symbol's note within this (inches).
pub(super) const ELEVATION_AGREE_IN: f64 = 3.0;
/// A plan view's symbols within this (feet) across of a row's first are on that row (a wall).
pub(super) const ELEVATION_ROW_FT: f64 = 1.0;
/// A matched symbol's height goes to the room's device this near its place (feet).
pub(super) const ELEVATION_DEVICE_FT: f64 = 1.5;
/// A type's elevations draw its wall luminaires at one height when their bars are this close
/// (inches).
pub(super) const ELEVATION_LUMINAIRE_SPREAD_IN: f64 = 3.0;
/// Faceplates an elevation must land on devices to be laid on a wall.
pub(super) const ELEVATION_MIN_PAIRS: usize = 2;
/// An elevation's floor line this long (inches) at least is its wall end to end; a view as long
/// that way as the elevation is wide within this (inches, or 20%: its margins) may show it.
pub(super) const ELEVATION_MIN_WALL_IN: f64 = 24.0;
pub(super) const ELEVATION_LENGTH_TOL_IN: f64 = 48.0;

/// Whether a device of `kind` hangs from the ceiling (a ceiling luminaire, a detector): an AFF
/// note on a plan is a wall device's height, never its.
pub(super) fn ceiling_kind(kind: &str) -> bool {
    let k = kind.trim().to_ascii_lowercase().replace(' ', "_");
    cadaddy_mepfix::wordrules::words("devices.ceiling_kinds").iter().any(|w| *w == k)
}

/// Whether a device can feed an appliance a note names: a receptacle or a connection an
/// electrical sheet draws (a mechanical sheet's mark is its equipment, no feed).
pub(super) fn feeds_appliance(dv: &super::readers::ReadDevice) -> bool {
    let k = device_kind_of(dv).to_ascii_lowercase();
    let electrical = cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(&dv.sheet)).eq_ignore_ascii_case("E");
    electrical && (k.contains("receptacle") || k.contains("connection") || k.contains("outlet"))
}

/// A text's words, upper case, each between single spaces (` MICROWAVE 65 AFF `): a word or a
/// phrase is looked for whole in it.
pub(crate) fn spaced_words(v: &str) -> String {
    let w: String = v.to_ascii_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' }).collect();
    format!(" {} ", w.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Which appliance a text names (`notes.appliance_kinds`: `COOKTOP 30" AFF` and `RANGE` both
/// `range`; a range hood's exhaust none), whole words; empty when it names none.
pub(crate) fn appliance_named(text: &str) -> String {
    let u = spaced_words(text);
    cadaddy_mepfix::wordrules::rules("notes.appliance_kinds")
        .iter()
        .find(|r| r.matches(|w| u.contains(&spaced_words(w))))
        .map_or_else(String::new, |r| r.value.to_string())
}

/// The appliance a circuit label's line in its panel's schedule names (`U-4` → panel `U`
/// circuit 4 `MICROWAVE` → `microwave`; a leg after it, `U-4,a`, is no circuit); empty when its
/// panel has no schedule, the schedule no such row, or the row names no appliance.
pub(crate) fn circuit_appliance(label: &str, schedules: &[cadaddy_walk3d::PanelSchedule]) -> String {
    let (circuit, _) = circuit_and_leg(label);
    let Some((panel, _)) = circuit.rsplit_once(['-', '/']) else { return String::new() };
    let panel = panel.trim();
    // A unit's copy of a typical panel (`U-1806`) has the typical panel's schedule (`U`).
    let find = |p: &str| schedules.iter().find(|s| s.panel.trim().eq_ignore_ascii_case(p.trim()));
    let Some(s) = find(panel).or_else(|| panel.split_once('-').and_then(|(p, _)| find(p))) else { return String::new() };
    let Some(n) = super::breakers::circuit_numbers(&circuit, panel).first().copied() else { return String::new() };
    s.circuits.iter().find(|c| c.number.trim().parse::<u32>().ok() == Some(n)).map_or_else(String::new, |c| appliance_named(&c.description))
}

/// Whether a device whose circuit feeds `fed` (an appliance, or empty) takes an appliance note
/// naming `named` (or none), the room's devices feeding `all`: a note naming no appliance it
/// knows goes to any; else to the device on that appliance's circuit when the room has one;
/// else to a device whose circuit names no appliance (never another appliance's).
pub(super) fn appliance_fits(named: &str, fed: &str, all: &[String]) -> bool {
    if named.is_empty() {
        return true;
    }
    if all.iter().any(|f| f == named) {
        return fed == named;
    }
    fed.is_empty()
}

/// What [`typical_heights`] read and did.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct TypicalNotes {
    /// Height notes read in typical-room views.
    pub(super) notes: usize,
    /// Devices that took a height, and of them from the architecture's plans first.
    pub(super) set: usize,
    pub(super) from_architecture: usize,
    /// Devices moved to the architecture's symbol.
    pub(super) moved: usize,
    /// Of them, at the spot the architecture's plan dimensions (not where it draws the symbol);
    /// symbols a dimension measures already at their spot, and ones too far off it (left).
    pub(super) dimensioned: usize,
    pub(super) dimension_settled: usize,
    pub(super) dimension_too_far: usize,
    /// Typical rooms' interior elevations read, and the devices that took a height from one.
    pub(super) elevations: usize,
    pub(super) from_elevations: usize,
    /// The electrical sheets whose notes send locations or heights to the architecture.
    pub(super) deferring_sheets: Vec<String>,
    /// Gangs the architecture's plan letters under one note (`$$`) set in one box (Q6675).
    pub(super) lettered_gangs: usize,
}

/// A sheet's height notes by its typical-room views, and each view's linework samples.
pub(super) struct NotedSheet {
    pub(super) number: String,
    pub(super) architecture: bool,
    pub(super) views: Vec<NotedView>,
    pub(super) lines: Vec<Vec<cadaddy_geom::Vec2>>,
}

/// A typical-room view's height notes.
pub(super) struct NotedView {
    pub(super) index: usize,
    pub(super) title: String,
    pub(super) view: [f64; 4],
    pub(super) words: BTreeSet<String>,
    /// Each: its device's spot, inches, the note and sheet, whether it names an appliance
    /// (`MICROWAVE 65" AFF`: a receptacle's height) and which one (`notes.appliance_kinds`;
    /// empty when its words name none of them).
    pub(super) notes: Vec<(cadaddy_geom::Vec2, f64, String, bool, String)>,
    /// The architecture's other symbols in it drawn like the noted ones (no note: a spot only).
    pub(super) others: Vec<cadaddy_geom::Vec2>,
    /// The spots (index as paired: the notes', then `notes.len() + i` for `others[i]`) the view's
    /// dimension strings put somewhere else than where the symbol is drawn (Q6605), and why: a
    /// dimensioned enlarged plan's number outranks its drawn symbol.
    pub(super) dimensioned: BTreeMap<usize, String>,
    /// The notes (index in `notes`) whose device the plan letters as one gang of several
    /// (`$$`, `S-S` under one `48\" AFF`: [`gang_marks`]), and how many devices the gang holds.
    pub(super) gangs: BTreeMap<usize, (usize, &'static str)>,
}

/// How many devices, and of which gang family, a plan's lettering of one gang of marks
/// (`$$`, `S-S`, `$ $ $`) says: each mark one device, of the family its rules-data list gives
/// (`notes.gang_marks.<family>`); marks may be joined by dashes or spaces. Lettering of one mark,
/// of marks of two families or of anything else: `None`.
pub(super) fn gang_marks(text: &str) -> Option<(usize, &'static str)> {
    let marks: String = text.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    if marks.chars().count() < 2 || marks.chars().count() > MAX_GANG {
        return None;
    }
    GANG_MARK_FAMILIES.iter().find_map(|fam| {
        let list = gang_mark_words(fam);
        marks.chars().all(|c| list.iter().any(|w| w.chars().eq(std::iter::once(c)))).then(|| (marks.chars().count(), *fam))
    })
}

/// A gang family's marks (rules data `notes.gang_marks.<family>`; a family with no list: none).
fn gang_mark_words(fam: &str) -> &'static [&'static str] {
    match fam {
        "switch" => cadaddy_mepfix::wordrules::words("notes.gang_marks.switch"),
        _ => &[],
    }
}

/// The middle of a piece of lettering (its line of capitals, half a text height up).
pub(super) fn lettering_middle(t: &cadaddy_mepfix::sheet_facts::TextItem) -> cadaddy_geom::Vec2 {
    let dir = cadaddy_geom::Vec2::from_angle(t.rotation);
    let up = cadaddy_geom::Vec2::new(-dir.y, dir.x);
    t.at + dir * (NOTE_CHAR_W * t.height * t.value.trim().chars().count() as f64 / 2.0) + up * (t.height / 2.0)
}

/// How far `p` is from a note's lettering (its line of capitals along its direction).
pub(super) fn note_box_dist(p: cadaddy_geom::Vec2, t: &cadaddy_mepfix::sheet_facts::TextItem) -> f64 {
    let end = t.at + cadaddy_geom::Vec2::from_angle(t.rotation) * (NOTE_CHAR_W * t.height * t.value.chars().count() as f64);
    let ab = end - t.at;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    let u = if len2 > 0.0 { (((p - t.at).x * ab.x + (p - t.at).y * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
    p.dist(t.at + ab * u)
}

/// The gang families a plan may letter as marks (rules data `notes.gang_marks.<family>`).
pub(super) const GANG_MARK_FAMILIES: [&str; 1] = ["switch"];
/// A gang's lettering is by its height note: its middle at most this many of the note's text
/// heights from the note's lettering (or from its leader's end).
pub(super) const GANG_MARK_GAP: f64 = 3.0;

/// A point a typical room's view marks on its sheet, and what it gives a device: `view_at` is
/// where its view is looked for (a note's own place), `at` the device's place on the sheet (where
/// the note's leader ends), `what` what the device stamped nearest it in each room takes.
pub(super) struct ViewMark<T> {
    pub(super) view_at: cadaddy_geom::Vec2,
    pub(super) at: cadaddy_geom::Vec2,
    pub(super) what: T,
}

/// A sheet's texts → whether it marks anything ([`into_typical_rooms`]: a cheap look first).
pub(super) type SheetHas<'a> = &'a dyn Fn(&[cadaddy_mepfix::sheet_facts::TextItem]) -> bool;
/// A sheet and its texts → the points its views mark.
pub(super) type SheetMarks<'a, T> = &'a dyn Fn(&cadaddy_doc::Drawing, &[cadaddy_mepfix::sheet_facts::TextItem]) -> Vec<ViewMark<T>>;

/// Lays the points the typical rooms' views mark ([`ViewMark`]: `marks` of each sheet that
/// `has` some) into every room of the view's type as the view goes into it (only where the
/// view lies on the room by its lines: a share of its box is no place to tell one device from
/// the next). The device stamped into that room nearest the point, of those `wanted`, within
/// `reach_ft`, takes it (`take`, with the sheet). The marks read and the devices that took one.
#[allow(clippy::too_many_arguments)]
pub(super) fn into_typical_rooms<T>(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    devices: &mut [super::readers::ReadDevice],
    reach_ft: f64,
    has: SheetHas,
    marks: SheetMarks<T>,
    wanted: &dyn Fn(&super::readers::ReadDevice, &T) -> bool,
    with: &dyn Fn(&T, &super::readers::ReadDevice, &super::readers::ReadDevice) -> bool,
    take: &mut dyn FnMut(&mut super::readers::ReadDevice, &T, &str),
) -> (usize, usize) {
    if devices.is_empty() {
        return (0, 0);
    }
    let k_in = super::perceive::units_per_inch(d);
    let mut set = 0usize;
    let read = lay_into_typical_rooms(d, job, 0.0, has, marks, &mut |m: &ViewMark<T>, sheet: &str, _: &str, ri: usize, room: &JobRoom, q| {
        let (name, level, _, number) = room;
        let label = stamped_room(name, number, ri);
        let mut near: Vec<(f64, &mut super::readers::ReadDevice)> = devices
            .iter_mut()
            .filter(|dv| dv.room == label && dv.level == *level && wanted(dv, &m.what))
            .map(|dv| (q.dist(cadaddy_geom::Vec2::new(dv.at[0], dv.at[1])), dv))
            .filter(|(dd, _)| *dd <= reach_ft * 12.0 * k_in)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The nearest takes it; with it, each other one within reach `with` says goes with the
        // nearest (a gang note's devices of its family).
        let mut near = near.into_iter();
        let Some((_, first)) = near.next() else { return };
        let along: Vec<&mut super::readers::ReadDevice> = near.map(|(_, dv)| dv).filter(|dv| with(&m.what, first, dv)).collect();
        take(first, &m.what, sheet);
        set += 1;
        for dv in along {
            take(dv, &m.what, sheet);
            set += 1;
        }
    });
    (read, set)
}

/// Lays the points the typical rooms' views mark ([`ViewMark`]: `marks` of each sheet that `has`
/// some) into every room of the view's type as the view goes into it (only where the view lies on
/// the room by its lines: a share of its box is no place to tell one spot from the next): `each`
/// gets the mark, its sheet, its view's title, the room's index in [`job_rooms`] and the room,
/// and the point in the room (the rooms' plan units). A mark in no view but within `margin` (a
/// share of the view's smaller side; 0: none) past one's edge is the nearest one's, at its edge.
/// The marks read in a typical room's view.
pub(super) fn lay_into_typical_rooms<T>(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    margin: f64,
    has: SheetHas,
    marks: SheetMarks<T>,
    each: &mut dyn FnMut(&ViewMark<T>, &str, &str, usize, &JobRoom, cadaddy_geom::Vec2),
) -> usize {
    lay_into_typical_rooms_of(d, job, &|_| true, margin, has, marks, each)
}

/// [`lay_into_typical_rooms`] on the job's sheets `keep` takes only (cutting a sheet out of a
/// set's drawing is the cost: a reader whose marks only some disciplines print looks at those).
pub(super) fn lay_into_typical_rooms_of<T>(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    keep: &dyn Fn(&super::printmep::SheetRef) -> bool,
    margin: f64,
    has: SheetHas,
    marks: SheetMarks<T>,
    each: &mut dyn FnMut(&ViewMark<T>, &str, &str, usize, &JobRoom, cadaddy_geom::Vec2),
) -> usize {
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    if types.is_empty() {
        return 0;
    }
    let k_in = super::perceive::units_per_inch(d);
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let floor_lines = FloorLines::closely(d, &room_boxes, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 12.0 * k_in);
    let mut read = 0usize;
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none() && keep(r)).take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        if !has(&texts) {
            continue;
        }
        let (views, _) = room_views(&sub, &texts, &types, &vocabulary, &rooms);
        if views.is_empty() {
            continue;
        }
        let found = marks(&sub, &texts);
        if found.is_empty() {
            continue;
        }
        let objects = super::bspec::plan_objects(&sub);
        let mut view_lines: BTreeMap<[u64; 4], Vec<cadaddy_geom::Vec2>> = BTreeMap::new();
        let mut fits: BTreeMap<([u64; 4], usize), Option<RoomFit>> = BTreeMap::new();
        let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
        for m in &found {
            let within = views
                .iter()
                .filter(|(_, r, _)| inside(r, m.view_at))
                .min_by(|a, b| ((a.1[2] - a.1[0]) * (a.1[3] - a.1[1])).total_cmp(&((b.1[2] - b.1[0]) * (b.1[3] - b.1[1]))));
            // A marker just past a view's edge (on the unit's wall line, `margin` of its smaller
            // side at most) is the nearest view's, at its edge.
            let off = |r: &[f64; 4]| {
                let (dx, dy) = ((r[0] - m.view_at.x).max(m.view_at.x - r[2]).max(0.0), (r[1] - m.view_at.y).max(m.view_at.y - r[3]).max(0.0));
                dx.hypot(dy)
            };
            let near = || {
                views
                    .iter()
                    .filter(|(_, r, _)| margin > 0.0 && off(r) <= margin * (r[2] - r[0]).min(r[3] - r[1]))
                    .min_by(|a, b| off(&a.1).total_cmp(&off(&b.1)))
            };
            let Some((title, view, words)) = within.or_else(near) else {
                continue;
            };
            let at = cadaddy_geom::Vec2::new(m.at.x.clamp(view[0], view[2]), m.at.y.clamp(view[1], view[3]));
            let at = if within.is_some() { m.at } else { at };
            read += 1;
            for (ri, room) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == *words) {
                let b = bbox(&room.2);
                let fit = *fits.entry((view.map(f64::to_bits), ri)).or_insert_with(|| {
                    let lines = view_lines.entry(view.map(f64::to_bits)).or_insert_with(|| {
                        let mine: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
                            objects.iter().filter(|e| super::bspec::centre(&sub, e).is_some_and(|c| inside(view, c))).copied().collect();
                        super::grids::line_samples(&mine, 12.0 * k_in)
                    });
                    rigid_room_fit(lines, *view, b, &floor_lines, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 6.0 * k_in).map(|f| f.0)
                });
                let Some(fit) = fit else { continue };
                let Some(q) = place_in_room([at.x, at.y], *view, b, fit) else { continue };
                each(m, &sh.number, title, ri, room, cadaddy_geom::Vec2::new(q[0], q[1]));
            }
        }
    }
    read
}

/// A keynote marker a typical room's view prints, and what its note asks
/// ([`typical_keynotes`]): something of the device at it (`req`: its features, mounting,
/// ganging, low-voltage conduit), else (none) a piece of equipment's receptacle.
pub(super) struct KeyMark {
    pub(super) num: String,
    pub(super) text: String,
    pub(super) at: cadaddy_geom::Vec2,
    pub(super) req: Option<super::keynotes::DeviceReq>,
}

/// Whether a keynote asks something of the device at its marker ([`super::keynotes::DeviceReq`]).
pub(super) fn device_note(text: &str) -> Option<super::keynotes::DeviceReq> {
    super::keynotes::device_requirements(text).filter(super::keynotes::DeviceReq::at_marker)
}

/// A read device's kind: its read kind, else its mark's.
pub(super) fn read_kind(dv: &super::readers::ReadDevice) -> String {
    if dv.kind.trim().is_empty() { super::readers::device_kind(&dv.tag).to_string() } else { dv.kind.clone() }
}

/// Whether a keynote's requirement is one a device of this kind takes: a gang note any device
/// that shares a box (rules `gang_kinds`); else a feature, mounting or conduit of its kind.
pub(super) fn takes_note(req: &super::keynotes::DeviceReq, kind: &str) -> bool {
    let k = kind.replace('_', " ").to_ascii_lowercase();
    // A box note's box: the junction box its marker points at (as the keynote step takes it).
    if req.box_role.is_some() {
        return k.contains("junction");
    }
    if req.ganged {
        return super::keynotes::device_rules().gang_kinds.iter().any(|g| k.contains(g.as_str()));
    }
    !req.features_for(kind).is_empty() || req.mount_for(kind).is_some() || (req.lv_conduit_in.is_some() && super::keynotes::lv_kind(kind))
}

/// A device kind's gang family: `receptacle`, `low voltage`, else `switch` (switches, dimmers,
/// sensors): a gang note's devices are the nearest one's family.
pub(super) fn gang_family(kind: &str) -> &'static str {
    let k = kind.replace('_', " ").to_ascii_lowercase();
    if k.contains("receptacle") {
        "receptacle"
    } else if super::keynotes::lv_kind(&k) {
        "low voltage"
    } else {
        "switch"
    }
}

/// The devices one gang keynote points at (sharing a `gang` key), drawn apart, set side by side
/// as the field gangs them in one box: in a line along the way they were drawn, the box's
/// per-gang width apart (rules data `box.per_gang_in`), the one nearest their middle where it
/// was; each moved one keeps where it was drawn (`drawn_at`) and why (`moved`). How many moved.
pub(super) fn gang_together(devices: &mut [super::readers::ReadDevice], upf: f64) -> usize {
    use cadaddy_geom::Vec2;
    let step = super::walllayout::box_per_gang_in() / 12.0 * upf;
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, d) in devices.iter().enumerate() {
        if !d.gang.is_empty() && d.at.iter().all(|v| v.is_finite()) {
            groups.entry(d.gang.clone()).or_default().push(i);
        }
    }
    let mut moved = 0usize;
    for ix in groups.values().filter(|ix| ix.len() >= 2 && ix.len() <= MAX_GANG) {
        let at = |i: &usize| devices.get(*i).map_or(Vec2::ZERO, |d| Vec2::new(d.at[0], d.at[1]));
        let pts: Vec<Vec2> = ix.iter().map(at).collect();
        let n = pts.len() as f64;
        let mid = pts.iter().fold(Vec2::ZERO, |a, p| a + *p) * (1.0 / n);
        // The way they were drawn: the two farthest apart.
        let (mut a, mut b, mut far) = (mid, mid, 0.0);
        for p in &pts {
            for q in &pts {
                if (*q - *p).len() > far {
                    (a, b, far) = (*p, *q, (*q - *p).len());
                }
            }
        }
        if far <= step * (n - 1.0) + 1e-6 || far > MAX_GANG_SPREAD_FT * upf {
            continue;
        }
        let dir = (b - a) * (1.0 / far);
        let mut order: Vec<(f64, usize)> = ix.iter().map(|i| ((at(i) - a).dot(dir), *i)).collect();
        order.sort_by(|x, y| x.0.total_cmp(&y.0));
        let Some(anchor_rank) = order.iter().enumerate().min_by(|x, y| (at(&x.1.1) - mid).len().total_cmp(&(at(&y.1.1) - mid).len())).map(|(r, _)| r)
        else {
            continue;
        };
        let anchor = order.get(anchor_rank).map_or(mid, |(_, i)| at(i));
        for (rank, (_, i)) in order.iter().enumerate() {
            let to = anchor + dir * ((rank as f64 - anchor_rank as f64) * step);
            let Some(d) = devices.get_mut(*i) else { continue };
            let from = Vec2::new(d.at[0], d.at[1]);
            if (to - from).len() < 1e-6 {
                continue;
            }
            d.drawn_at = Some(d.at);
            d.moved = format!(
                "set beside the {} others of its gang in one box, {:.1} in from where its plan draws it: its keynote gangs them ({})",
                ix.len() - 1,
                (to - from).len() / upf * 12.0,
                super::keynotes::device_rules().gang_source
            );
            d.at = [to.x, to.y];
            moved += 1;
        }
    }
    moved
}

/// Most devices one gang keynote sets side by side; farthest apart (feet) they may be drawn.
pub(super) const MAX_GANG: usize = 8;
pub(super) const MAX_GANG_SPREAD_FT: f64 = 8.0;

/// The key the devices one gang keynote's marker points at share (its sheet, note, marker, and
/// the room and level it is laid into).
pub(super) fn gang_key(sheet: &str, num: &str, at: cadaddy_geom::Vec2, room: &str, level: &str) -> String {
    format!("{sheet} keynote {num} at {:.1},{:.1} {room} {level}", at.x, at.y)
}

/// The keynotes the typical rooms' views put by their devices: each marker laid into every room
/// of the view's type, and the device stamped there nearest it (within [`KEYNOTE_DEVICE_FT`])
/// takes the note:
/// - a note that makes a receptacle a piece of equipment's
///   ([`super::keynotes::equipment_receptacle`]: `30A/2P RECEPTACLE FOR <unit> …`) onto the
///   receptacle (`keynote`);
/// - a note that asks something of the device at it ([`super::keynotes::device_requirements`]:
///   its features, mounting, low-voltage conduit) onto the nearest device of a kind it speaks of
///   (`keynotes`); a gang note onto every device within reach that shares a box, with one key
///   per room (`gang`).
///
/// The markers read and the devices that took one.
pub(super) fn typical_keynotes(d: &cadaddy_doc::Drawing, job: &GuidedJob, devices: &mut [super::readers::ReadDevice]) -> (usize, usize) {
    use super::keynotes;
    let any = |texts: &[cadaddy_mepfix::sheet_facts::TextItem]| {
        keynotes::lists(texts)
            .iter()
            .any(|l| l.notes.iter().any(|n| keynotes::equipment_receptacle(&n.text).is_some() || device_note(&n.text).is_some()))
    };
    let marks = |sub: &cadaddy_doc::Drawing, texts: &[cadaddy_mepfix::sheet_facts::TextItem]| -> Vec<ViewMark<KeyMark>> {
        let lists = keynotes::lists(texts);
        let (segs, boxes, rounds) = keynote_marker_shapes(sub, texts);
        let mut out = Vec::new();
        for (li, list) in lists.iter().enumerate() {
            for (num, at) in keynotes::owned_tags(texts, &segs, &boxes, &rounds, &lists, li) {
                let Some(n) = list.notes.iter().find(|n| n.number == num) else { continue };
                let equipment = keynotes::equipment_receptacle(&n.text).is_some();
                let req = if equipment { None } else { device_note(&n.text) };
                if !equipment && req.is_none() {
                    continue;
                }
                let at = cadaddy_geom::Vec2::new(at[0], at[1]);
                let text = n.text.chars().take(KEYNOTE_TEXT_CHARS).collect();
                out.push(ViewMark { view_at: at, at, what: KeyMark { num, text, at, req } });
            }
        }
        out
    };
    into_typical_rooms(
        d,
        job,
        devices,
        KEYNOTE_DEVICE_FT,
        &any,
        &marks,
        &|dv: &super::readers::ReadDevice, m: &KeyMark| match &m.req {
            None => dv.keynote.is_empty() && receptacle_read(dv),
            Some(req) => takes_note(req, &read_kind(dv)),
        },
        &|m: &KeyMark, first: &super::readers::ReadDevice, dv: &super::readers::ReadDevice| {
            m.req.as_ref().is_some_and(|r| r.ganged) && gang_family(&read_kind(dv)) == gang_family(&read_kind(first))
        },
        &mut |dv: &mut super::readers::ReadDevice, m: &KeyMark, sheet: &str| {
            let cite = format!("{sheet} keynote {}: {}", m.num, m.text);
            match &m.req {
                None => dv.keynote = cite,
                Some(req) => {
                    if req.ganged {
                        dv.gang = gang_key(sheet, &m.num, m.at, &dv.room, &dv.level);
                    }
                    if !dv.keynotes.contains(&cite) {
                        dv.keynotes.push(cite);
                    }
                }
            }
        },
    )
}

/// A typical room's receptacle this far from where its keynote's marker lands in the room, at
/// most (feet): the marker is printed by its symbol.
pub(super) const KEYNOTE_DEVICE_FT: f64 = 3.0;

/// Whether a read device is a receptacle (its read kind, else its mark's).
pub(super) fn receptacle_read(dv: &super::readers::ReadDevice) -> bool {
    let k = if dv.kind.trim().is_empty() { super::readers::device_kind(&dv.tag) } else { dv.kind.as_str() };
    k.contains("receptacle")
}

/// A height note's device is the round symbol within this of the note (feet; half of it from a
/// leader's end); a stamped device within [`AFF_DEVICE_FT`] of where that lands in a room takes it.
pub(super) const AFF_SYMBOL_FT: f64 = 2.5;
pub(super) const AFF_DEVICE_FT: f64 = 2.5;
/// How far (feet) an electrical sheet's device may be from the architecture's symbol it is paired
/// with when the sheet sends its locations there (its spots are reference only).
pub(super) const AFF_DEFERRED_FT: f64 = 4.5;
/// The largest correction a dimensioned enlarged plan makes to a drawn symbol's spot, inches
/// (Q6605): farther than this, a value read onto the wrong chain is likelier than a symbol drawn
/// that far off; the symbol's spot is kept and counted.
pub(super) const DIMENSIONED_MOVE_MAX_IN: f64 = 36.0;
/// Devices this close (feet) to a paired one, on its wall, are ganged with it: they take its
/// note too.
pub(super) const GANG_FT: f64 = 0.8;
/// Rounds of pairing one room's notes and devices, at most.
pub(super) const MAX_PAIR_ROUNDS: usize = 16;
/// A height note is lettered within this ratio of the middle size of its sheet's height notes.
pub(super) const NOTE_SIZE_RATIO: f64 = 2.5;
/// An un-noted symbol of the architecture's plan takes a device this near it at most (feet).
pub(super) const UNNOTED_FT: f64 = 2.0;
/// A note's label line (`MICROWAVE` over `65" AFF`) is at most this many text heights over it.
pub(super) const NOTE_BLOCK_GAP: f64 = 1.9;
/// The words a height or a location from the architecture's plans carries in its note.
pub(super) const AFF_ARCH_MARK: &str = "the architecture's plan governs: a note on";
/// A capital's width, in text heights (a note's box along its line).
pub(super) const NOTE_CHAR_W: f64 = 0.8;
/// Straight pieces of a sheet looked at for height notes' leaders, at most.
pub(super) const MAX_LEADER_PIECES: usize = 400_000;

/// Each spec room's level (spec name) when its record names none: the level of the rooms stage's
/// room of its number, else of its name when only one level has a room of that name.
pub(super) fn spec_room_levels(sp: &cadaddy_walk3d::BuildingSpec, job: &GuidedJob) -> Vec<Option<String>> {
    let rooms = job_rooms(job);
    let spec_level = |l: &str| sp.level(l).map(|x| x.name.clone());
    sp.rooms
        .iter()
        .map(|r| {
            if r.level.is_some() {
                return None;
            }
            let by_number = r
                .number
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .and_then(|n| rooms.iter().find(|(_, _, _, m)| m.trim().eq_ignore_ascii_case(n)).and_then(|(_, l, _, _)| spec_level(l)));
            by_number.or_else(|| {
                let named: BTreeSet<String> = rooms
                    .iter()
                    .filter(|(name, _, _, _)| name.trim().eq_ignore_ascii_case(r.name.trim()))
                    .filter_map(|(_, l, _, _)| spec_level(l))
                    .collect();
                (named.len() == 1).then(|| named.into_iter().next()).flatten()
            })
        })
        .collect()
}

/// Every source's ceiling height for each spec room (Q6512, [`super::ceilheight`]): its own area
/// of the reflected ceiling plans (`room_rcp`), its area of its type's unit RCP (`unit_rcp`), its
/// ceiling type's legend height (`legend`; the type its RCP area or finish schedule names) and
/// its type's elevations or sections (`section`). An area's room is the spec room of its number,
/// or of its circulation space's name, on the area's level.
pub(super) fn room_ceiling_candidates(
    sp: &cadaddy_walk3d::BuildingSpec,
    overall: &[cadaddy_walk3d::CeilingArea],
    typical: &[cadaddy_walk3d::CeilingArea],
    measured: &[(BTreeSet<String>, f64, String)],
    job: &GuidedJob,
) -> (Vec<super::ceilheight::Candidate>, usize) {
    use super::ceilheight::{Candidate, Src};
    let mut out = Vec::new();
    let levels = spec_room_levels(sp, job);
    let level_of = |i: usize, r: &cadaddy_walk3d::SpecRoom| r.level.clone().or_else(|| levels.get(i).cloned().flatten());
    // Rooms of an area's label on another level (a corridor's name on every floor): not its.
    let mut other_level = 0usize;
    let mut of_area = |a: &cadaddy_walk3d::CeilingArea| -> Vec<usize> {
        let Some(label) = a.room.as_deref().map(str::trim).filter(|l| !l.is_empty()) else { return Vec::new() };
        let named: Vec<(usize, bool)> = sp
            .rooms
            .iter()
            .enumerate()
            .filter(|(_, r)| r.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(label)) || r.name.trim().eq_ignore_ascii_case(label))
            .map(|(i, r)| (i, level_of(i, r).is_none_or(|l| l.eq_ignore_ascii_case(&a.level))))
            .collect();
        other_level += named.iter().filter(|(_, same)| !same).count();
        named.into_iter().filter(|(_, same)| *same).map(|(i, _)| i).collect()
    };
    // Each room's ceiling type: its RCP area's, else the one its finish schedule names.
    let mut types: BTreeMap<usize, String> = BTreeMap::new();
    for (from, list) in [(Src::RoomRcp, overall), (Src::UnitRcp, typical)] {
        for a in list {
            for i in of_area(a) {
                out.push(Candidate {
                    room: i,
                    from,
                    ft: a.height_ft,
                    said: a.source.clone().unwrap_or_else(|| format!("{} ceiling tag", ft_in_label(a.height_ft))),
                });
                if let Some(t) = a.ceiling_type.as_ref().filter(|t| !t.trim().is_empty()) {
                    types.entry(i).or_insert_with(|| t.clone());
                }
            }
        }
    }
    if !sp.ceiling_types.is_empty() {
        for (i, r) in sp.rooms.iter().enumerate() {
            if types.contains_key(&i) {
                continue;
            }
            // `C1`, `C1 GYP BD`, `GYP BD (C1)`: a word of the schedule's ceiling entry that is a type.
            let Some(c) = r.materials.ceiling.as_deref() else { continue };
            let words: Vec<&str> = c.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-').filter(|w| !w.is_empty()).take(12).collect();
            if let Some(t) = sp.ceiling_types.iter().find(|t| words.iter().any(|w| w.eq_ignore_ascii_case(t.name.trim()))) {
                types.insert(i, t.name.clone());
            }
        }
        for (i, t) in &types {
            let Some(ct) = sp.ceiling_types.iter().find(|c| c.name.eq_ignore_ascii_case(t)) else { continue };
            if let Some((ft, said)) = super::ceilheight::legend_height(ct) {
                out.push(Candidate { room: *i, from: Src::Legend, ft, said });
            }
        }
    }
    if !measured.is_empty() {
        // A room's type: the rooms stage's room of its number, else its own name.
        let by_number: BTreeMap<String, BTreeSet<String>> = job_rooms(job)
            .iter()
            .filter(|(_, _, _, n)| !n.trim().is_empty())
            .map(|(name, _, _, n)| (n.trim().to_ascii_uppercase(), type_words(name, None)))
            .collect();
        for (i, r) in sp.rooms.iter().enumerate() {
            let words =
                r.number.as_deref().and_then(|n| by_number.get(&n.trim().to_ascii_uppercase())).cloned().unwrap_or_else(|| type_words(&r.name, None));
            if let Some((_, ft, source)) = measured.iter().find(|(w, _, _)| *w == words) {
                out.push(Candidate { room: i, from: Src::Section, ft: *ft, said: source.clone() });
            }
        }
    }
    (out, other_level)
}

/// The ceilings the typical rooms' reflected ceiling plans print ("UNIT RCP - SINGLE QUEEN": a
/// height tag in each area, the bath lower than the room): each view laid into every room of its
/// type by its linework, each tag's area of the floor there (the floor's traced space round it)
/// at its height, the room's own when the tag lands in the room's outline. The areas and the tags
/// read.
pub(super) fn typical_rcp_areas(
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    job: &GuidedJob,
) -> (Vec<cadaddy_walk3d::CeilingArea>, usize) {
    let mut floors: BTreeMap<String, Option<super::wallgen::Floors>> = BTreeMap::new();
    typical_rcp_areas_on(d, sp, job, &mut |level, q| {
        let grid = floors.entry(level.to_string()).or_insert_with(|| super::wallgen::room_floors(d, sp, level));
        let Some(Ok((_, rects))) = grid.as_mut().map(|g| g.room_at(q)) else { return None };
        Some(rects.iter().map(|[a, c]| [[a.x, a.y], [c.x, c.y]]).collect())
    })
}

/// [`typical_rcp_areas`], the floor's traced space round a point (its rectangles) from `area_at`.
pub(super) fn typical_rcp_areas_on(
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    job: &GuidedJob,
    area_at: &mut dyn FnMut(&str, cadaddy_geom::Vec2) -> Option<Vec<[[f64; 2]; 2]>>,
) -> (Vec<cadaddy_walk3d::CeilingArea>, usize) {
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let mut out: Vec<cadaddy_walk3d::CeilingArea> = Vec::new();
    if types.is_empty() {
        return (out, 0);
    }
    let k_in = super::perceive::units_per_inch(d);
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let floor_lines = FloorLines::new(d, &room_boxes, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 12.0 * k_in);
    let mut read = 0usize;
    let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none()).take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        // A height in a ceiling tag: its type letter just over it (a dimension string has none),
        // or a note that says it is a ceiling's (`CLG HT 8'-6"`). The type: the letter, when the
        // ceiling legend has that type.
        let type_over = |t: &cadaddy_mepfix::sheet_facts::TextItem| {
            let h = t.height.max(1e-6);
            texts
                .iter()
                .take(MAX_TAG_TEXTS)
                .find(|o| {
                    let v = o.value.trim();
                    (1..=3).contains(&v.len())
                        && v.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                        && v.chars().all(|c| c.is_ascii_alphanumeric())
                        && (o.at.x - t.at.x).abs() <= CEILING_TAG_REACH * h
                        && o.at.y > t.at.y
                        && o.at.y - t.at.y <= CEILING_TAG_REACH * h
                })
                .map(|o| o.value.trim().to_string())
        };
        let tags: Vec<(cadaddy_geom::Vec2, f64, Option<String>)> = texts
            .iter()
            .filter_map(|t| Some((t, super::ceilheight::height_note(&t.value)?)))
            .filter_map(|(t, (ft, worded))| match type_over(t) {
                Some(ty) => Some((t.at, ft, sp.ceiling_types.iter().find(|c| c.name.eq_ignore_ascii_case(&ty)).map(|c| c.name.clone()))),
                None => worded.then_some((t.at, ft, None)),
            })
            .take(MAX_STAMPED)
            .collect();
        if tags.is_empty() {
            continue;
        }
        // The typical rooms' ceiling plans: a room type and RCP (or REFLECTED CEILING) in the title.
        let views: Vec<([f64; 4], BTreeSet<String>, String)> = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .filter_map(|v| {
                let up = v.title.to_ascii_uppercase();
                let rcp = up.contains("REFLECTED CEILING") || up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "RCP");
                let words = view_room_type(&v.title, &types, &vocabulary)?;
                rcp.then_some((v.region?, words, v.title.clone()))
            })
            .collect();
        if views.is_empty() {
            continue;
        }
        let objects = super::bspec::plan_objects(&sub);
        for (view, words, title) in &views {
            let mine: Vec<(cadaddy_geom::Vec2, f64, Option<String>)> = tags.iter().filter(|(p, _, _)| inside(view, *p)).cloned().collect();
            if mine.is_empty() {
                continue;
            }
            read += mine.len();
            let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
                objects.iter().filter(|e| super::bspec::centre(&sub, e).is_some_and(|c| inside(view, c))).copied().collect();
            let lines = super::grids::line_samples(&ents, 12.0 * k_in);
            for (ri, (name, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == *words) {
                let Some(lv) = sp.level(level) else { continue };
                let b = bbox(outline);
                let Some((fit, _)) = rigid_room_fit(&lines, *view, b, &floor_lines, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 6.0 * k_in) else { continue };
                for (p, ft, ty) in &mine {
                    if lv.height_ft.is_finite() && lv.height_ft > 0.0 && *ft > lv.height_ft - CEILING_UNDER_FLOOR_FT {
                        continue;
                    }
                    let Some(q) = place_in_room([p.x, p.y], *view, b, fit) else { continue };
                    let q = cadaddy_geom::Vec2::new(q[0], q[1]);
                    let Some(rects) = area_at(&lv.name, q) else { continue };
                    let area = cadaddy_walk3d::Circulation { rects, ..Default::default() }.outline();
                    if area.len() < 3 || out.iter().any(|a| a.level == lv.name && a.outline == area) {
                        continue;
                    }
                    let room = cadaddy_geom::point_in_polygon(outline, q).then(|| stamped_room(name, number, ri));
                    out.push(cadaddy_walk3d::CeilingArea {
                        level: lv.name.clone(),
                        room,
                        outline: area,
                        height_ft: *ft,
                        grid: None,
                        ceiling_type: ty.clone(),
                        guess: None,
                        source: Some(format!("{} ceiling tag on {} {title}", ft_in_label(*ft), sh.number)),
                    });
                    if out.len() >= MAX_STAMPED {
                        return (main_areas_only(out), read);
                    }
                }
            }
        }
    }
    (main_areas_only(out), read)
}

/// A light a typical room's reflected ceiling plan draws, laid into one room of its type: the
/// room (its index in the job's rooms), where the light is on the floor's plan, and the view.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct RcpLight {
    pub(super) room: usize,
    pub(super) at: cadaddy_geom::Vec2,
    pub(super) view: String,
    /// The turn of the view it was laid in with ([`turn_vec`]), and whether the linework alone
    /// prefers that turn: every turn the linework allows is read, the luminaires the plans put
    /// in the room say which is the room's (a ceiling's outline alone reads the same turned).
    pub(super) turn: u8,
    pub(super) best: bool,
}

/// Whether a view title is a reflected ceiling plan's.
pub(super) fn rcp_title(t: &str) -> bool {
    let up = t.to_ascii_uppercase();
    up.contains("REFLECTED CEILING") || up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "RCP")
}

/// The lights the typical rooms' reflected ceiling plans draw ("UNIT RCP - STUDIO": each
/// light a round symbol of a light's size, dimensioned there), each view laid into every room of
/// its type by its linework, as the ceiling heights are ([`typical_rcp_areas`]): the lights that
/// land in a room's outline.
pub(super) fn typical_rcp_lights(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> RcpRead {
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let mut read = RcpRead::default();
    if types.is_empty() {
        return read;
    }
    let k_in = super::perceive::units_per_inch(d);
    let (lo_in, hi_in) = super::propfill::rcp_light_size_in();
    let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    // Only the sheets a reflected ceiling plan's title is on.
    let titles: Vec<cadaddy_geom::Vec2> = d
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Text(t) => Some((t.value.as_str(), t.insert)),
            cadaddy_doc::EntityKind::MText(t) => Some((t.contents.as_str(), t.insert)),
            _ => None,
        })
        .filter(|(v, _)| rcp_title(v))
        .map(|(_, at)| cadaddy_geom::Vec2::new(at.x, at.y))
        .take(MAX_TAG_TEXTS)
        .collect();
    let sheets: Vec<super::printmep::SheetRef> =
        job_sheet_refs(job).into_iter().filter(|r| r.view.is_none() && titles.iter().any(|p| inside(&r.rect, *p))).take(MAX_STAMP_SHEETS).collect();
    if sheets.is_empty() {
        return read;
    }
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let floor_lines = FloorLines::new(d, &room_boxes, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 12.0 * k_in);
    // The built rooms' outlines on their level's plan, by storey and number: a light in the built
    // room is in it though the rooms stage's outline of it left that corner out.
    let built: Vec<(String, String, Vec<cadaddy_geom::Vec2>)> = super::bspec::room_elements(d)
        .into_iter()
        .filter_map(|r| {
            let number = r.number?.trim().to_ascii_uppercase();
            let off = d.model.get(r.handle).map_or(cadaddy_geom::Vec2::ZERO, |e| super::bspec::stacked_by(e));
            Some((storey_key(&r.level), number, r.outline.iter().map(|p| *p - off).collect()))
        })
        .collect();
    for sh in &sheets {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let views: Vec<([f64; 4], BTreeSet<String>, String)> = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .filter_map(|v| {
                let words = view_room_type(&v.title, &types, &vocabulary)?;
                rcp_title(&v.title).then_some((v.region?, words, v.title.clone()))
            })
            .collect();
        if views.is_empty() {
            continue;
        }
        let rounds = cadaddy_mepfix::sheet_reader::round_shapes(&sub);
        let objects = super::bspec::plan_objects(&sub);
        for (view, words, title) in &views {
            // A light's round symbol (a downlight's circle, a flush mount's): one per spot (a
            // circle drawn twice, a ring round a smaller one).
            let mut mine: Vec<cadaddy_geom::Vec2> = Vec::new();
            for (c, r) in rounds.iter().filter(|(c, r)| {
                let dia_in = 2.0 * r / k_in;
                inside(view, cadaddy_geom::Vec2::new(c[0], c[1])) && dia_in >= lo_in && dia_in <= hi_in
            }) {
                let p = cadaddy_geom::Vec2::new(c[0], c[1]);
                if !mine.iter().any(|q| q.dist(p) < r.max(2.0 * k_in)) {
                    mine.push(p);
                }
            }
            if mine.is_empty() {
                continue;
            }
            let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
                objects.iter().filter(|e| super::bspec::centre(&sub, e).is_some_and(|c| inside(view, c))).copied().collect();
            let lines = super::grids::line_samples(&ents, 12.0 * k_in);
            for (ri, (_, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == *words) {
                let b = bbox(outline);
                let (key, num) = (storey_key(level), number.trim().to_ascii_uppercase());
                let built_outline = built.iter().find(|(l, n, _)| !num.is_empty() && *l == key && *n == num).map(|(_, _, o)| o);
                let in_room = |q: cadaddy_geom::Vec2| {
                    cadaddy_geom::point_in_polygon(outline, q) || built_outline.is_some_and(|o| cadaddy_geom::point_in_polygon(o, q))
                };
                let margin = ROOM_FIT_MARGIN_FT * 12.0 * k_in;
                let Some((best, _)) = rigid_room_fit(&lines, *view, b, &floor_lines, margin, 6.0 * k_in) else {
                    read.unfitted.push(ri);
                    continue;
                };
                for k in 0..8u8 {
                    let fit = if k == best.k {
                        Some(best)
                    } else {
                        rigid_room_fit_turns(&lines, *view, b, &floor_lines, margin, 6.0 * k_in, &[k]).map(|f| f.0)
                    };
                    let Some(fit) = fit else { continue };
                    // A light's place to the half inch, not to the fit's six: by the room's own
                    // outline (the built room's, else the rooms stage's), else the floor's lines.
                    let fine = finer_fit(fit, &lines, b, &floor_lines, margin, 6.0 * k_in, 0.5 * k_in);
                    let fit = outline_fit(fine, &lines, built_outline.map_or(outline.as_slice(), Vec::as_slice), 24.0 * k_in, 0.5 * k_in);
                    for p in &mine {
                        let Some(q) = place_in_room([p.x, p.y], *view, b, fit) else { continue };
                        let q = cadaddy_geom::Vec2::new(q[0], q[1]);
                        if in_room(q) {
                            read.lights.push(RcpLight { room: ri, at: q, view: format!("{} {title}", sh.number), turn: k, best: k == best.k });
                        } else if k == best.k {
                            *read.outside.entry(ri).or_default() += 1;
                        }
                    }
                }
                if read.lights.len() >= MAX_STAMPED * 8 {
                    return read;
                }
            }
        }
    }
    read
}

/// What [`typical_rcp_lights`] read: the lights laid into their rooms; the rooms of an RCP's type
/// its view could not be laid into (their indexes in the job's rooms); and per room, the lights
/// that landed outside its outline.
#[derive(Clone, Debug, Default)]
pub(super) struct RcpRead {
    pub(super) lights: Vec<RcpLight>,
    pub(super) unfitted: Vec<usize>,
    pub(super) outside: BTreeMap<usize, usize>,
}

/// Which turn of a typical ceiling plan is a room's, from the lights each turn lays inside the
/// room (`lights`: turn, where): the most lights inside it (the plan draws them all in it), then
/// the most with one of the room's luminaires (`luminaires`) within `reach`, then the turn the
/// linework prefers (`linework`), else the one whose lights are nearer their luminaires. The
/// luminaires only overrule the linework by agreeing with more of the lights.
pub(super) fn pick_rcp_turn(lights: &[(u8, cadaddy_geom::Vec2)], luminaires: &[cadaddy_geom::Vec2], reach: f64, linework: Option<u8>) -> Option<u8> {
    let turns: BTreeSet<u8> = lights.iter().map(|(k, _)| *k).collect();
    let inside = |k: u8| lights.iter().filter(|(t, _)| *t == k).count();
    let agree = |k: u8| -> (usize, f64) {
        lights.iter().filter(|(t, _)| *t == k).fold((0usize, 0.0f64), |(n, sum), (_, p)| {
            match luminaires.iter().map(|q| p.dist(*q)).min_by(f64::total_cmp).filter(|d| *d <= reach) {
                Some(d) => (n + 1, sum + d),
                None => (n, sum),
            }
        })
    };
    let most_inside = turns.iter().map(|k| inside(*k)).max()?;
    let turns: Vec<u8> = turns.into_iter().filter(|k| inside(*k) == most_inside).collect();
    let most = turns.iter().map(|k| agree(*k).0).max()?;
    let agreeing: Vec<u8> = turns.into_iter().filter(|k| agree(*k).0 == most).collect();
    match linework.filter(|k| agreeing.contains(k)) {
        Some(k) => Some(k),
        None => agreeing.into_iter().min_by(|a, b| agree(*a).1.total_cmp(&agree(*b).1)),
    }
}

/// Ceiling luminaires one RCP step looks at, at most; rooms it lists for review, at most.
pub(super) const MAX_RCP_LUMINAIRES: usize = 100_000;
pub(super) const MAX_RCP_REVIEW: usize = 200;

/// Each ceiling luminaire of a typical room set where its type's reflected ceiling plan draws
/// and dimensions it (the ceiling's layout governs where its lights go; the electrical plan's
/// symbols are diagrammatic): moved to the nearest such light in its room within the rule's
/// reach, each light taking one luminaire; the electrical plan's place kept as the design value
/// beside it, with the reason and the rule. What was read and moved.
pub(super) fn rcp_light_step(s: &mut Session, job: &GuidedJob) -> crate::Result<Value> {
    use cadaddy_doc::props::{self, Source, SourceKind};
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(Value::Null) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let read = typical_rcp_lights(s.doc()?, job);
    let lights = &read.lights;
    if lights.is_empty() {
        return Ok(json!({"lights": 0}));
    }
    let rule = super::provenance::rule("E-RCP-LIGHT");
    let (reach, at_spot) = (rule.reach_ft.max(0.0) * upf, rule.connect_reach_ft.max(0.0) * upf);
    let rooms = job_rooms(job);
    // The ceiling luminaires: plan position (its box's middle, the level's plan), z middle, level.
    let lums: Vec<(cadaddy_doc::Handle, cadaddy_geom::Vec2, String, String)> = {
        let d = s.doc()?;
        d.model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("device"))
            .filter_map(|e| {
                let ps = props::read(&e.common.xdata);
                let text = |k: &str| ps.get(k).map(|p| p.text().to_ascii_lowercase()).unwrap_or_default();
                let luminaire = (text("kind").contains("luminaire") && !text("kind").contains("wall")) || text("ifc_class") == "ifclightfixture";
                (luminaire && text("mounting") == "ceiling").then_some(())?;
                let (b, _, _) = super::propfill::extent(d, e)?;
                Some((e.handle, b.center() - super::bspec::stacked_by(e), super::bspec::made_level(e)?, text("room").trim().to_ascii_uppercase()))
            })
            .take(MAX_RCP_LUMINAIRES)
            .collect()
    };
    // Per room: its lights and its luminaires, nearest pairs first.
    let mut by_room: BTreeMap<usize, Vec<&RcpLight>> = BTreeMap::new();
    for l in lights {
        by_room.entry(l.room).or_default().push(l);
    }
    let same_level = |a: &str, b: &str| a.eq_ignore_ascii_case(b) || storey_key(a) == storey_key(b);
    let mut moves: Vec<(cadaddy_doc::Handle, cadaddy_geom::Vec2, String, f64)> = Vec::new();
    let (mut at_rcp, mut rooms_matched, mut turned_by_luminaires) = (0usize, 0usize, 0usize);
    let room_name = |i: usize| rooms.get(i).map(|(n, l, _, num)| format!("{} {} ({l})", n.trim(), num.trim())).unwrap_or_default();
    let mut unmatched: Vec<Value> = Vec::new();
    let mut taken: BTreeSet<cadaddy_doc::Handle> = BTreeSet::new();
    for (ri, ls) in &by_room {
        let Some((_, level, outline, number)) = rooms.get(*ri) else { continue };
        // The room's luminaires: those the model puts in it (their room), else in its outline.
        let number = number.trim().to_ascii_uppercase();
        let mine: Vec<&(cadaddy_doc::Handle, cadaddy_geom::Vec2, String, String)> = lums
            .iter()
            .filter(|(h, p, l, r)| {
                !taken.contains(h)
                    && same_level(l, level)
                    && ((!number.is_empty() && *r == number) || (r.is_empty() && cadaddy_geom::point_in_polygon(outline, *p)))
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        rooms_matched += 1;
        let at: Vec<(u8, cadaddy_geom::Vec2)> = ls.iter().map(|l| (l.turn, l.at)).collect();
        let near: Vec<cadaddy_geom::Vec2> = mine.iter().map(|(_, p, _, _)| *p).collect();
        let linework = ls.iter().find(|l| l.best).map(|l| l.turn);
        let turn = pick_rcp_turn(&at, &near, reach, linework);
        if turn != linework {
            turned_by_luminaires += 1;
        }
        let ls: Vec<&RcpLight> = ls.iter().copied().filter(|l| Some(l.turn) == turn).collect();
        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for (li, l) in ls.iter().enumerate() {
            for (di, (_, p, _, _)) in mine.iter().enumerate() {
                let dist = l.at.dist(*p);
                if dist <= reach {
                    pairs.push((dist, li, di));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut used_l, mut used_d) = (BTreeSet::new(), BTreeSet::new());
        for (dist, li, di) in pairs {
            if used_l.contains(&li) || used_d.contains(&di) {
                continue;
            }
            used_l.insert(li);
            used_d.insert(di);
            let (Some(l), Some((h, p, _, _))) = (ls.get(li), mine.get(di)) else { continue };
            taken.insert(*h);
            if dist <= at_spot {
                at_rcp += 1;
            } else {
                moves.push((*h, l.at - *p, l.view.clone(), dist / upf));
            }
        }
        // A light no luminaire of its room is within reach of: how far the nearest one is, for review.
        let far: Vec<f64> = ls
            .iter()
            .enumerate()
            .filter(|(li, _)| !used_l.contains(li))
            .filter_map(|(_, l)| mine.iter().map(|(_, p, _, _)| l.at.dist(*p) / upf).min_by(f64::total_cmp))
            .map(|f| (f * 10.0).round() / 10.0)
            .collect();
        if !far.is_empty() && unmatched.len() < MAX_RCP_REVIEW {
            unmatched.push(json!({"room": room_name(*ri), "nearest_luminaire_ft": far}));
        }
    }
    let d = s.doc_mut()?;
    let mut moved = 0usize;
    for (h, delta, view, ft) in &moves {
        let Some(e) = d.model.get(*h) else { continue };
        let mut ps = props::read(&e.common.xdata);
        let design = ps.get("location").map(|p| p.text()).unwrap_or_default();
        let design_source = ps.get("location").map_or_else(|| Source::of(SourceKind::Print), |p| p.source.clone());
        let nums: Vec<f64> = design.split(',').filter_map(|v| v.trim().parse::<f64>().ok()).collect();
        let corrected = match nums.as_slice() {
            [x, y, z] => format!("{:.2}, {:.2}, {:.2}", x + delta.x / upf, y + delta.y / upf, z),
            _ => continue,
        };
        let c = super::provenance::Correction {
            key: "location".into(),
            design: design.clone(),
            corrected,
            reason: format!("{view} draws and dimensions this light {ft:.1} ft from where the electrical plan's symbol puts it"),
            rule: rule.basis_for(""),
        };
        if !super::provenance::correct_with(&mut ps, &c, design_source, Source::from_doc(SourceKind::Print, view)) {
            continue;
        }
        let x = props::write(&e.common.xdata, &ps);
        if d.modify_entity(*h, |e| {
            if let cadaddy_doc::EntityKind::Mesh(m) = &mut e.kind {
                for v in &mut m.vertices {
                    v.x += delta.x;
                    v.y += delta.y;
                }
            }
            e.common.xdata = x.into();
        })
        .is_ok()
        {
            moved += 1;
        }
    }
    if moved > 0 {
        s.touch();
    }
    Ok(json!({
        "lights": lights.iter().filter(|l| l.best).count(), "rooms": rooms_matched, "at_their_rcp_spot": at_rcp, "moved": moved, "luminaires": lums.len(),
        "rooms_turned_by_their_luminaires": turned_by_luminaires,
        "rooms_not_fitted": read.unfitted.iter().take(MAX_RCP_REVIEW).map(|i| room_name(*i)).collect::<Vec<_>>(),
        "lights_outside_their_room": read.outside.values().sum::<usize>(),
        "lights_no_luminaire_within_reach": unmatched,
    }))
}

/// How far (in its text heights) a ceiling tag's type letter is over its height.
pub(super) const CEILING_TAG_REACH: f64 = 3.0;
/// Texts of a sheet looked through for a tag's type letter, at most.
pub(super) const MAX_TAG_TEXTS: usize = 200_000;
/// How far apart (feet, across) an elevation's ceiling and floor level markers may be.
pub(super) const ELEVATION_MARKER_FT: f64 = 3.0;

/// Each typical room type's ceiling height measured on its interior elevations ("SINGLE QUEEN -
/// BED WALL": the F.F. level line to the B.O. CEILING one, the view at its printed scale), for a
/// type whose ceiling plan prints none: the type's words, the height (feet, the middle of what
/// its elevations measure) and where it was measured.
pub(super) fn typical_elevation_heights(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<(BTreeSet<String>, f64, String)> {
    use cadaddy_mepfix::sheet_facts::TextItem;
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let mut found: BTreeMap<BTreeSet<String>, Vec<(f64, String)>> = BTreeMap::new();
    if types.is_empty() {
        return Vec::new();
    }
    let upf = 12.0 * super::perceive::units_per_inch(d);
    let inside = |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3];
    let squash = |v: &str| -> String { v.to_ascii_uppercase().chars().filter(|c| !c.is_whitespace()).collect() };
    let is_ceiling = |v: &str| {
        let u = squash(v);
        u.starts_with("B.O.CEILING") || u.starts_with("BOTTOMOFCEILING") || u.starts_with("B.O.CLG")
    };
    let is_floor = |v: &str| {
        let u = squash(v);
        u == "F.F." || u == "FF" || u.starts_with("FIN.FLOOR") || u.starts_with("FINISHFLOOR")
    };
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none()).take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        if !texts.iter().any(|t| is_ceiling(&t.value)) {
            continue;
        }
        let views = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts);
        let sheet_scale = sheet_plan_scale(sh, &views, &types, &vocabulary);
        for v in views {
            let view_scale = view_scale(&v);
            let factor = match (sheet_scale, view_scale) {
                (Some(a), Some(b)) => a / b,
                _ => 1.0,
            };
            let up = v.title.to_ascii_uppercase();
            // An interior elevation, or a section through the room type (Q6512: a section that
            // dimensions the ceiling is a source of its height too).
            let elevation = up.contains(" WALL") || up.contains("ELEVATION") || up.contains("SECTION");
            let Some(words) = view_room_type(&v.title, &types, &vocabulary) else { continue };
            let Some(r) = v.region.filter(|_| elevation && !up.contains("RCP")) else { continue };
            // Its level markers' labels stand over (and under) their lines, past the linework.
            let m = ELEVATION_MARKER_FT * upf;
            let region = [r[0] - m, r[1] - m, r[2] + m, r[3] + m];
            let ceilings: Vec<&TextItem> = texts.iter().filter(|t| inside(&region, t.at) && is_ceiling(&t.value)).collect();
            let floors: Vec<&TextItem> = texts.iter().filter(|t| inside(&region, t.at) && is_floor(&t.value)).collect();
            for c in ceilings.iter().take(8) {
                // Its floor line: the F.F. marker under it, at its side of the view.
                let Some(f) = floors
                    .iter()
                    .filter(|f| f.at.y < c.at.y && (f.at.x - c.at.x).abs() <= ELEVATION_MARKER_FT * upf)
                    .min_by(|a, b| (c.at.y - a.at.y).total_cmp(&(c.at.y - b.at.y)))
                else {
                    continue;
                };
                let ft = ((c.at.y - f.at.y) * factor / upf * 12.0).round() / 12.0;
                if (6.5..=20.0).contains(&ft) {
                    let source = format!("{} measured on {} {} (F.F. to B.O. CEILING)", ft_in_label(ft), sh.number, v.title);
                    found.entry(words.clone()).or_default().push((ft, source));
                }
            }
        }
    }
    found
        .into_iter()
        .filter_map(|(words, mut hs)| {
            hs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (ft, source) = hs.get(hs.len() / 2)?.clone();
            Some((words, ft, source))
        })
        .collect()
}

/// Of each room's ceiling areas, only its largest (the room itself, not its bath or closet)
/// keeps the room's name: the room takes that one's height.
pub(super) fn main_areas_only(mut areas: Vec<cadaddy_walk3d::CeilingArea>) -> Vec<cadaddy_walk3d::CeilingArea> {
    let size = |a: &cadaddy_walk3d::CeilingArea| {
        let poly: Vec<cadaddy_geom::Vec2> = a.outline.iter().map(|p| cadaddy_geom::Vec2::new(p[0], p[1])).collect();
        cadaddy_geom::shoelace(&poly).abs()
    };
    let mut best: BTreeMap<(String, String), (usize, f64)> = BTreeMap::new();
    for (i, a) in areas.iter().enumerate() {
        let Some(room) = &a.room else { continue };
        let sz = size(a);
        let e = best.entry((a.level.clone(), room.clone())).or_insert((i, sz));
        if sz > e.1 {
            *e = (i, sz);
        }
    }
    let keep: BTreeSet<usize> = best.values().map(|(i, _)| *i).collect();
    for (i, a) in areas.iter_mut().enumerate() {
        if !keep.contains(&i) {
            a.room = None;
        }
    }
    areas
}

/// `9'-6"` for 9.5 (a ceiling height, feet).
pub(super) fn ft_in_label(ft: f64) -> String {
    if !ft.is_finite() {
        return "?".into();
    }
    let total = (ft.abs() * 12.0).round() as i64;
    format!("{}'-{}\"", total / 12, total % 12)
}

/// A kind of device's typical mounting height a general note gives.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TypicalHeight {
    /// The device kind it is for (`switch`, `receptacle`, `low_voltage_outlet`, `thermostat`,
    /// `emergency light`: luminaires the fixture schedule calls emergency lights; `panel`).
    pub(super) kind: &'static str,
    /// The height as the note gives it, inches, and to what: `top`, `bottom` or `centre` (a
    /// panel's centre depends on its box).
    pub(super) given_in: f64,
    pub(super) to: &'static str,
    /// Its centre over the floor, inches.
    pub(super) inches: f64,
    /// The note's words for it, with its sheet.
    pub(super) doc: String,
}

/// Half a device box's height, inches: a height "to top" or "to bottom" is this from its centre.
pub(super) const HALF_BOX_IN: f64 = 2.25;

/// The kind a typical-height item names (`TOGGLE SWITCH`, `RECEPTACLES`, `VOICE/DATA OUTLETS`).
pub(super) fn typical_kind(words: &str) -> Option<&'static str> {
    let up = words.to_ascii_uppercase();
    cadaddy_mepfix::wordrules::first_rule("devices.typical_height_kind", |w| up.contains(w)).map(|r| r.value)
}

/// One typical-height item (`TOGGLE SWITCH 4'-0" AFF TO TOP`): its kind and centre height.
pub(super) fn typical_item(item: &str, sheet: &str) -> Option<TypicalHeight> {
    let kind = typical_kind(item.split(|c: char| c.is_ascii_digit()).next().unwrap_or(item))?;
    let inches = super::propfill::mount_height_in(&format!("{item} AFF"))?;
    let up = item.to_ascii_uppercase();
    let (centre, to) = if up.contains("TO TOP") {
        (inches - HALF_BOX_IN, "top")
    } else if up.contains("TO BOTTOM") {
        (inches + HALF_BOX_IN, "bottom")
    } else {
        (inches, "centre")
    };
    (centre > 0.0 && centre < 240.0).then(|| TypicalHeight {
        kind,
        inches: centre,
        given_in: inches,
        to,
        doc: format!("{sheet} general note: {}", item.trim()),
    })
}

/// The typical mounting heights a set's general note gives (`ELECTRICAL DEVICE MOUNTED HEIGHTS
/// (UNO): • PANELBOARDS 6'-6" AFF TO TOP • TOGGLE SWITCH 4'-0" AFF TO TOP • RECEPTACLES 1'-6"
/// CENTERLINE…`): the note's rows from its heading down to the next numbered note, each read left
/// to right (an item's name and its height are often two columns), item by item.
pub(super) fn typical_mounting_heights(pages: &[(String, cadaddy_doc::Drawing)]) -> Vec<TypicalHeight> {
    let mut out: Vec<TypicalHeight> = Vec::new();
    for (sheet, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        for head in texts.iter().filter(|t| {
            let up = t.value.to_ascii_uppercase();
            (up.contains("MOUNTED HEIGHT") || up.contains("MOUNTING HEIGHT"))
                && (up.contains("UNO") || up.contains("UNLESS") || up.contains("TYPICAL"))
        }) {
            let h = head.height.max(1e-6);
            let mut lines: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts
                .iter()
                .filter(|t| {
                    t.at.y <= head.at.y + 0.5 * h && head.at.y - t.at.y <= 12.0 * h && t.at.x >= head.at.x - 3.0 * h && t.at.x - head.at.x <= 80.0 * h
                })
                .collect();
            lines.sort_by(|a, b| b.at.y.total_cmp(&a.at.y).then(a.at.x.total_cmp(&b.at.x)));
            // Its rows, each read left to right (an item's name and its height are two columns).
            let mut rows: Vec<(f64, Vec<&cadaddy_mepfix::sheet_facts::TextItem>)> = Vec::new();
            for l in lines {
                match rows.last_mut() {
                    Some((y, row)) if (*y - l.at.y).abs() <= 0.5 * h => row.push(l),
                    _ => rows.push((l.at.y, vec![l])),
                }
            }
            let mut items: Vec<String> = Vec::new();
            for (i, (_, row)) in rows.iter_mut().enumerate() {
                row.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
                let text = row.iter().map(|t| t.value.trim()).collect::<Vec<_>>().join(" ");
                // The next numbered note ends this one.
                let numbered = text.split_once('.').is_some_and(|(n, _)| !n.is_empty() && n.len() <= 2 && n.chars().all(|c| c.is_ascii_digit()));
                if i > 0 && numbered {
                    break;
                }
                let text = if i == 0 { text.split_once(':').map_or(String::new(), |(_, rest)| rest.to_string()) } else { text };
                items.extend(text.split(['\u{2022}', ';']).map(str::trim).filter(|i| !i.is_empty()).map(str::to_string));
            }
            for item in &items {
                if let Some(t) = typical_item(item, sheet)
                    && !out.iter().any(|o| o.kind == t.kind)
                {
                    out.push(t);
                }
            }
        }
    }
    out
}

/// Each device of a kind the typical heights give with no height of its own (no AFF note by it)
/// takes the note's: its `mount_height_in`, with the note. How many.
pub(super) fn apply_typical_heights(sp: &mut cadaddy_walk3d::BuildingSpec, typical: &[TypicalHeight]) -> usize {
    let emergency: BTreeSet<String> = sp
        .mep
        .fixture_schedule
        .iter()
        .filter(|f| f.description.to_ascii_uppercase().contains("EMERGENCY LIGHT"))
        .map(|f| f.tag.to_ascii_uppercase())
        .collect();
    let mut n = 0;
    for t in sp.tags.iter_mut().filter(|t| t.id.starts_with("device:")).take(MAX_STAMPED * 4) {
        if t.fields.get("mount_height_in").is_some_and(|f| !f.value.trim().is_empty()) {
            continue;
        }
        let mark = t.fields.get("type").map(|f| f.value.trim().to_ascii_uppercase()).unwrap_or_default();
        let kind = if emergency.contains(&mark) { "emergency light" } else { t.kind.as_str() };
        let Some(h) = typical.iter().find(|h| h.kind == kind) else { continue };
        // As written when its words say what it is measured to (`4'-0" AFF TO TOP`: 48, its top),
        // else its middle: the build reads the datum off the note.
        let inches = super::mountlist::as_written(&h.doc).map_or(h.inches, |(given, _)| given);
        t.set("mount_height_in", format!("{}", (inches * 100.0).round() / 100.0), "note");
        t.set("mount_height_note", h.doc.clone(), "note");
        n += 1;
    }
    n
}

/// Two tags of one plumbing fixture (on the enlarged plan and the floor's), at most this far apart (feet).
pub(super) const DUPLICATE_FIXTURE_FT: f64 = 2.0;
/// Two sheets' tags of one plumbing fixture (the sanitary and the water plans'), at most this far
/// apart (feet): less than two water closets back to back across a wall.
pub(super) const CROSS_SHEET_FIXTURE_FT: f64 = 2.75;
/// A unit's second fixture of a tag this near (feet) a unit with none is that unit's: its own,
/// across the wall they share, where its footprint was fitted a little short.
pub(super) const NEIGHBOUR_FIXTURE_FT: f64 = 3.0;
/// How far (feet) a connection tag in no room may be from the equipment it is for.
pub(super) const CONNECT_REACH_FT: f64 = 15.0;
/// A PTAC's connection height when the plans print none (inches).
pub(super) const PTAC_CONNECTION_IN: f64 = 12.0;

/// The typical views of each room type, with their linework (at most four a type): the views
/// whose title names the type (an enlarged plan's view of one), not its wall elevations.
pub(super) type TypicalViews = BTreeMap<BTreeSet<String>, Vec<([f64; 4], Vec<cadaddy_geom::Vec2>)>>;

/// [`TypicalViews`] of the job's sheets, for `types` (words of `vocabulary`); `upf` the drawing's
/// units a foot.
pub(super) fn typical_views(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    types: &BTreeSet<BTreeSet<String>>,
    vocabulary: &BTreeSet<String>,
    upf: f64,
) -> TypicalViews {
    let mut views: TypicalViews = BTreeMap::new();
    let inside = |r: &[f64; 4], c: cadaddy_geom::Vec2| c.x >= r[0] && c.x <= r[2] && c.y >= r[1] && c.y <= r[3];
    for sh in job_sheet_refs(job).iter().filter(|r| r.view.is_none()).take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let titled: Vec<([f64; 4], BTreeSet<String>)> = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .filter_map(|v| {
                let words = view_room_type(&v.title, types, vocabulary)?;
                (!v.title.to_ascii_uppercase().contains(" WALL")).then_some((v.region?, words))
            })
            .collect();
        if titled.is_empty() {
            continue;
        }
        let objects = super::bspec::plan_objects(&sub);
        for (region, words) in titled {
            let list = views.entry(words).or_default();
            if list.len() >= 4 {
                continue;
            }
            let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
                objects.iter().filter(|e| super::bspec::centre(&sub, e).is_some_and(|c| inside(&region, c))).copied().collect();
            list.push((region, super::grids::line_samples(&ents, upf)));
        }
    }
    views
}

/// The plumbing fixtures of the guest rooms the plumbing plans show (the enlarged sanitary
/// views draw one pair of rooms a floor, P-1 water closet, P-2 lavatory...): each room of the
/// same type gets the tags it lacks of its own floor's set (the tags that floor's plans letter in
/// its rooms of the type), laid in the way a typical view of that type goes into each of the two
/// (turned and mirrored as each room is). A floor whose plans letter no room of the type takes,
/// room by room, the fixtures of the room it stacks with on another floor ([`room_stacking`]: the
/// same type and about its size at the same place), marked derived with the basis; a room that
/// stacks with none takes none. Another floor's set never goes into a room. A room never takes a
/// fixture of a kind it holds already ([`RoomFixtures`]: the plans' and `already`'s, the typical
/// views' copies; by its schedule family in `names`, tag → fixture, else its tag), and a derived
/// one never goes within the rules' clearance of one of its kind there. `placed`: the devices put
/// onto the plans. The copies, and per type how many rooms.
pub(super) fn copy_room_fixtures(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    placed: &[super::readers::ReadDevice],
    already: &[super::readers::ReadDevice],
    names: &BTreeMap<String, String>,
) -> (Vec<super::readers::ReadDevice>, BTreeMap<String, usize>) {
    let mut out = Vec::new();
    let mut report: BTreeMap<String, usize> = BTreeMap::new();
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let fixtures: Vec<&super::readers::ReadDevice> =
        placed.iter().filter(|dv| dv.kind == "plumbing fixture" || dv.kind == "plumbing stack").collect();
    if types.is_empty() || fixtures.is_empty() {
        return (out, report);
    }
    let k_in = super::perceive::units_per_inch(d);
    let upf = 12.0 * k_in;
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    // Each typed room's fixtures: in its outline, or booked to it (its bath, outside the outline
    // its label traced, by the unit's footprint).
    let in_room: Vec<Vec<&super::readers::ReadDevice>> = rooms
        .iter()
        .enumerate()
        .map(|(i, (name, level, outline, number))| {
            let booked = stamped_room(name, number, i);
            fixtures
                .iter()
                .filter(|f| {
                    digits(&f.level) == digits(level)
                        && (f.room == booked || cadaddy_geom::point_in_polygon(outline, cadaddy_geom::Vec2::new(f.at[0], f.at[1])))
                })
                .copied()
                .collect()
        })
        .collect();
    let views = typical_views(d, job, &types, &vocabulary, upf);
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let fill = super::waterfill::rules();
    let plumbing = |dv: &&super::readers::ReadDevice| dv.kind == "plumbing fixture" || dv.kind == "plumbing stack";
    let present: Vec<&super::readers::ReadDevice> = fixtures.iter().copied().chain(already.iter().filter(plumbing)).collect();
    let held = RoomFixtures::new(&rooms, &room_boxes, &present, names, fill.room_own_reach_ft.max(0.0) * upf);
    let clear = fill.stack_clear_ft.max(0.0) * upf;
    let floor_lines = FloorLines::new(d, &room_boxes, ROOM_FIT_MARGIN_FT * upf, upf);
    let fit = |vi: &([f64; 4], Vec<cadaddy_geom::Vec2>), ri: usize| {
        let b = room_boxes.get(ri)?;
        rigid_room_fit(&vi.1, vi.0, *b, &floor_lines, ROOM_FIT_MARGIN_FT * upf, 6.0 * k_in).map(|(f, _)| f).filter(|f| f.rigid)
    };
    // The rooms each room stacks with on the other floors (rules data's order: below, then above).
    let stacking = room_stacking(&rooms, upf, &fill.stack_on);
    for words in &types {
        // A refrigerated room takes no fixture set (Q6705): it is no room of the type here.
        let of_type: Vec<usize> =
            (0..rooms.len()).filter(|i| rooms.get(*i).is_some_and(|r| type_words(&r.0, None) == *words && !no_fixture_room(&r.0))).collect();
        // A type no plan letters a fixture in, on any floor (a stair, a corridor): nothing to lay.
        if of_type.iter().all(|i| in_room.get(*i).is_none_or(Vec::is_empty)) {
            continue;
        }
        let mut storeys: Vec<String> = of_type.iter().filter_map(|i| rooms.get(*i)).map(|r| storey_key(&r.1)).collect();
        storeys.sort();
        storeys.dedup();
        // Floor by floor, the type's fixture set of that floor's own plans: one of each tag that
        // at least half the rooms of this type they letter hold, the rooms with the most first (a
        // tag lettered across the wall, in the room behind, would put a second where there is
        // none), taken back into the view that goes into its room. A tag fewer of them hold is
        // those rooms' own (an accessible or other variant unit typed with the standard ones), and
        // of two tags of one kind no source room holds together (a sink and its accessible
        // variant) the set keeps the one more rooms hold: [`type_fixture_set`]. Another floor's
        // rooms never make this floor's set.
        let mut sets: BTreeMap<String, (&([f64; 4], Vec<cadaddy_geom::Vec2>), Vec<([f64; 2], &super::readers::ReadDevice)>, usize)> = BTreeMap::new();
        let mut variants: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
        if let Some(vs) = views.get(words) {
            for storey in &storeys {
                let mut found: Vec<Vec<([f64; 2], &super::readers::ReadDevice)>> = Vec::new();
                let mut source_rooms: Vec<usize> = Vec::new();
                let mut v_used: Option<&([f64; 4], Vec<cadaddy_geom::Vec2>)> = None;
                let mut sources = 0usize;
                let mut by_count: Vec<usize> = of_type
                    .iter()
                    .copied()
                    .filter(|i| rooms.get(*i).is_some_and(|r| storey_key(&r.1) == *storey) && in_room.get(*i).is_some_and(|f| !f.is_empty()))
                    .collect();
                by_count.sort_by_key(|i| std::cmp::Reverse(in_room.get(*i).map_or(0, Vec::len)));
                for src in by_count {
                    let Some((v, fit_src)) =
                        vs.iter().filter(|v| v_used.is_none_or(|u| std::ptr::eq(u, *v))).find_map(|v| fit(v, src).map(|f| (v, f)))
                    else {
                        continue;
                    };
                    v_used = Some(v);
                    sources += 1;
                    source_rooms.push(src);
                    found.push(in_room.get(src).into_iter().flatten().filter_map(|f| Some((view_point(f.at, fit_src)?, *f))).collect());
                }
                if let Some(v) = v_used {
                    let (set, left) = type_fixture_set(&found, &held);
                    if !left.is_empty() {
                        let mut tags: Vec<String> = left.iter().map(|f| f.tag.clone()).collect();
                        tags.sort();
                        tags.dedup();
                        let mut owners: Vec<String> = source_rooms
                            .iter()
                            .zip(&found)
                            .filter(|(_, fs)| fs.iter().any(|(_, f)| left.iter().any(|g| plain_tag(&g.tag) == plain_tag(&f.tag))))
                            .filter_map(|(ri, _)| rooms.get(*ri).map(|(n, _, _, num)| stamped_room(n, num, *ri)))
                            .take(MAX_ALONE_LISTED)
                            .collect();
                        owners.sort();
                        variants.insert(storey.clone(), (tags, owners));
                    }
                    sets.insert(storey.clone(), (v, set, sources));
                }
            }
        }
        // Each room of the type on a floor with a set: the set's fixtures it hasn't (by tag, about
        // there).
        let mut took = 0usize;
        let mut laid: BTreeMap<usize, Vec<super::readers::ReadDevice>> = BTreeMap::new();
        for ri in of_type.iter().copied() {
            let Some((name, level, _, number)) = rooms.get(ri) else { continue };
            let Some((v, set, _)) = sets.get(&storey_key(level)) else { continue };
            let Some(fit_t) = fit(v, ri) else { continue };
            let b = room_boxes.get(ri).copied().unwrap_or_default();
            let have = in_room.get(ri).cloned().unwrap_or_default();
            let set_tags: BTreeSet<String> = set.iter().map(|(_, f)| plain_tag(&f.tag)).collect();
            let mut mine = Vec::new();
            for (p, f) in set {
                let Some(at) = place_in_room(*p, v.0, b, fit_t) else { continue };
                // The set is one of each tag: a room with that tag already (where the plans put it,
                // however its fit lays the set in, or a typical view's copy) takes none, nor does a
                // room holding its own fixture of the kind, one of a tag the set hasn't (its
                // accessible sink, where the set has the standard one).
                if have.iter().any(|h| h.tag == f.tag) || held.has_tag(ri, &f.tag) || held.has_other_of_kind(ri, &f.tag, &set_tags) {
                    continue;
                }
                mine.push(super::readers::ReadDevice { at, level: level.clone(), room: stamped_room(name, number, ri), ..(*f).clone() });
            }
            took += usize::from(!mine.is_empty());
            laid.insert(ri, mine);
            if out.len() + laid.values().map(Vec::len).sum::<usize>() >= MAX_STAMPED {
                break;
            }
        }
        // A room of a floor whose plans letter no room of its type: the fixtures of the room it
        // stands on (or under) on another floor, the same type at the same place, moved onto it
        // and marked derived. A room that stacks with none takes none: another floor's room
        // elsewhere is not its.
        let mut stacked = 0usize;
        let mut own_kept = 0usize;
        let mut alone: Vec<String> = Vec::new();
        for ri in of_type.iter().copied() {
            let Some((name, level, _, number)) = rooms.get(ri) else { continue };
            if sets.contains_key(&storey_key(level)) {
                continue;
            }
            let shown = |rj: usize| -> Vec<&super::readers::ReadDevice> {
                in_room.get(rj).into_iter().flatten().copied().chain(laid.get(&rj).into_iter().flatten()).collect()
            };
            let Some((rj, off, theirs)) =
                stacking.get(ri).into_iter().flatten().map(|(rj, off)| (*rj, *off, shown(*rj))).find(|(_, _, f)| !f.is_empty())
            else {
                if alone.len() < MAX_ALONE_LISTED {
                    alone.push(stamped_room(name, number, ri));
                }
                continue;
            };
            let have = in_room.get(ri).cloned().unwrap_or_default();
            let (from_level, from_room) = rooms.get(rj).map(|(n, l, _, num)| (l.clone(), stamped_room(n, num, rj))).unwrap_or_default();
            let basis = format!(
                "derived from {from_level}: room {from_room} there is of its type at the same place, and that floor's plans show its fixtures; {}",
                fill.room_stack_basis
            );
            let mut added = false;
            for f in theirs {
                if out.len() >= MAX_STAMPED {
                    break;
                }
                let at = [f.at[0] + off[0], f.at[1] + off[1]];
                // A room holding one of its kind (its own plan's, its bath's beside its traced
                // area, a typical view's) takes none, nor one beside one of its kind there.
                if have.iter().any(|h| h.tag == f.tag) || held.has_kind(ri, &f.tag) || held.near(ri, level, &f.tag, at, clear) {
                    own_kept += 1;
                    continue;
                }
                out.push(super::readers::ReadDevice {
                    at,
                    level: level.clone(),
                    room: stamped_room(name, number, ri),
                    derived: basis.clone(),
                    ..f.clone()
                });
                added = true;
            }
            stacked += usize::from(added);
        }
        out.extend(laid.into_values().flatten());
        let label = words.iter().cloned().collect::<Vec<_>>().join(" ");
        let said: Vec<String> = sets
            .iter()
            .map(|(storey, (_, set, sources))| {
                let tags: Vec<&str> = set.iter().map(|(_, f)| f.tag.as_str()).collect();
                let one = format!("set {tags:?} from {sources} rooms the plans tag");
                if sets.len() == 1 { one } else { format!("storey {storey}: {one}") }
            })
            .collect();
        if !said.is_empty() {
            report.insert(format!("{label}: {}", said.join("; ")), took);
        }
        for (storey, (tags, owners)) in &variants {
            let on = if sets.len() == 1 { String::new() } else { format!("storey {storey}: ") };
            report.insert(
                format!("{label}: {on}fixtures left out of the set, in fewer than half its source rooms: {tags:?}, the own of rooms {owners:?} (a variant unit)"),
                owners.len(),
            );
        }
        if stacked > 0 {
            report.insert(format!("{label}: rooms derived from the room they stack with on another floor"), stacked);
        }
        if own_kept > 0 {
            report.insert(format!("{label}: fixtures not derived, the room holds one of their kind ({})", fill.stack_clear_basis), own_kept);
        }
        if !alone.is_empty() {
            report.insert(format!("{label}: rooms no plan of their floor furnishes and that stack with none, left as drawn: {alone:?}"), 0);
        }
    }
    (out, report)
}

/// Whether a room's name says no plumbing fixture is set in it (`rooms.no_fixture_rooms`: a
/// walk-in cooler or freezer), unless it names a fixture as well (a fixture family's word,
/// [`super::fixturefit::rules`]: a WALK-IN SHOWER unit is a bath's).
pub(super) fn no_fixture_room(name: &str) -> bool {
    let words: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let padded = format!(" {} ", words.join(" ").to_ascii_uppercase());
    let has = |p: &str| padded.contains(&format!(" {} ", p.trim().to_ascii_uppercase()));
    cadaddy_mepfix::wordrules::words("rooms.no_fixture_rooms").iter().any(|p| has(p))
        && !super::fixturefit::rules().families.iter().flat_map(|f| f.words.iter()).any(|w| has(w))
}

/// The plumbing fixtures already in each room, for [`copy_room_fixtures`]: each fixture is the
/// room's it is booked to, else the one its outline holds, else the nearest room of its storey
/// within `reach` (drawing units; its bath beside the area its tag traced); one in none within
/// reach is no room's. Their kinds: the family its schedule row's fixture name is
/// ([`super::fixturefit::family_of`]), else its tag written plain (`WC-1`, `WC 1`, `wc1` one).
pub(super) struct RoomFixtures {
    /// Per room: the kinds and the plain tags it holds.
    pub(super) kinds: Vec<BTreeSet<String>>,
    pub(super) tags: Vec<BTreeSet<String>>,
    /// Per storey and kind: where the fixtures are, and the room each is booked to or inside of
    /// (one only nearest a room is no room's here: the clearance holds round it for every room).
    pub(super) spots: BTreeMap<(String, String), Vec<([f64; 2], Option<usize>)>>,
    /// The schedule's fixture kinds by plain tag.
    pub(super) named: BTreeMap<String, String>,
}

impl RoomFixtures {
    pub(super) fn new(
        rooms: &[JobRoom],
        boxes: &[[f64; 4]],
        present: &[&super::readers::ReadDevice],
        names: &BTreeMap<String, String>,
        reach: f64,
    ) -> Self {
        let rules = super::fixturefit::rules();
        let named: BTreeMap<String, String> = names
            .iter()
            .filter_map(|(tag, fixture)| {
                let (i, _) = super::fixturefit::family_of(rules, fixture)?;
                Some((plain_tag(tag), format!("family {i}")))
            })
            .collect();
        let mut out = Self { kinds: vec![BTreeSet::new(); rooms.len()], tags: vec![BTreeSet::new(); rooms.len()], spots: BTreeMap::new(), named };
        let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
        let mut by_storey: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, (_, level, _, _)) in rooms.iter().enumerate() {
            by_storey.entry(digits(level)).or_default().push(i);
        }
        for f in present {
            let storey = digits(&f.level);
            let on = by_storey.get(&storey).map_or(&[][..], Vec::as_slice);
            let p = cadaddy_geom::Vec2::new(f.at[0], f.at[1]);
            let firm = rooms_get(rooms, on, |i, (name, _, _, number)| !f.room.trim().is_empty() && stamped_room(name, number, i) == f.room)
                .or_else(|| rooms_get(rooms, on, |_, (_, _, outline, _)| cadaddy_geom::point_in_polygon(outline, p)));
            let room = firm.or_else(|| {
                on.iter()
                    .filter_map(|i| {
                        let b = boxes.get(*i)?;
                        let d = (b[0] - p.x).max(p.x - b[2]).max(0.0).hypot((b[1] - p.y).max(p.y - b[3]).max(0.0));
                        (d <= reach).then_some((d, *i))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, i)| i)
            });
            let kind = out.kind(&f.tag);
            if let Some(r) = room {
                if let Some(k) = out.kinds.get_mut(r) {
                    k.insert(kind.clone());
                }
                if let Some(t) = out.tags.get_mut(r) {
                    t.insert(plain_tag(&f.tag));
                }
            }
            let list = out.spots.entry((storey, kind)).or_default();
            if list.len() < MAX_STAMPED {
                list.push((f.at, firm));
            }
        }
        out
    }

    /// A tag's kind: its schedule family, else the tag written plain.
    pub(super) fn kind(&self, tag: &str) -> String {
        let plain = plain_tag(tag);
        self.named.get(&plain).cloned().unwrap_or(plain)
    }

    /// Whether room `ri` holds a fixture of the tag (written plain).
    pub(super) fn has_tag(&self, ri: usize, tag: &str) -> bool {
        self.tags.get(ri).is_some_and(|t| t.contains(&plain_tag(tag)))
    }

    /// Whether room `ri` holds a fixture of the tag's kind whose tag (written plain) is none of
    /// `set`'s: a fixture of its own in place of the set's of that kind.
    pub(super) fn has_other_of_kind(&self, ri: usize, tag: &str, set: &BTreeSet<String>) -> bool {
        let kind = self.kind(tag);
        self.tags.get(ri).is_some_and(|t| t.iter().any(|h| !set.contains(h) && self.kind(h) == kind))
    }

    /// Whether room `ri` holds a fixture of the tag's kind.
    pub(super) fn has_kind(&self, ri: usize, tag: &str) -> bool {
        self.kinds.get(ri).is_some_and(|k| k.contains(&self.kind(tag)))
    }

    /// Whether a fixture of the tag's kind lies within `clear` of `at` on `level`'s storey, in
    /// room `ri` or in no room.
    pub(super) fn near(&self, ri: usize, level: &str, tag: &str, at: [f64; 2], clear: f64) -> bool {
        let storey: String = level.chars().filter(char::is_ascii_digit).collect();
        self.spots
            .get(&(storey, self.kind(tag)))
            .is_some_and(|v| v.iter().any(|(p, room)| room.is_none_or(|r| r == ri) && (p[0] - at[0]).hypot(p[1] - at[1]) <= clear))
    }
}

/// A room type's fixture set from the fixtures of its source rooms (`found`: per room, each
/// fixture with where it is in the typical view; the rooms with the most first): one of each tag
/// (written plain) that at least half the rooms hold, where the first room holding it has it. Of
/// two such tags of one kind (`held`'s: the schedule family, else the tag) that no room holds
/// together, the set keeps the one more rooms hold (the first found when as many do): the other is
/// a variant of it. The set, and the fixtures left out of it (one each, the first found).
pub(super) fn type_fixture_set<'a>(
    found: &[Vec<([f64; 2], &'a super::readers::ReadDevice)>],
    held: &RoomFixtures,
) -> (Vec<([f64; 2], &'a super::readers::ReadDevice)>, Vec<&'a super::readers::ReadDevice>) {
    // Each tag's first fixture, and the rooms holding it.
    let mut order: Vec<(String, [f64; 2], &super::readers::ReadDevice)> = Vec::new();
    let mut holding: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    for (i, fs) in found.iter().enumerate() {
        for (p, f) in fs {
            let t = plain_tag(&f.tag);
            if !holding.contains_key(&t) {
                order.push((t.clone(), *p, *f));
            }
            holding.entry(t).or_default().insert(i);
        }
    }
    let rooms_of = |t: &str| holding.get(t).map_or(0, BTreeSet::len);
    let common = |t: &str| rooms_of(t) * 2 >= found.len();
    let mut set: Vec<([f64; 2], &super::readers::ReadDevice)> = Vec::new();
    let mut left: Vec<&super::readers::ReadDevice> = Vec::new();
    for (t, p, f) in &order {
        let rivals = order.iter().filter(|(u, _, g)| {
            u != t && common(u) && held.kind(&g.tag) == held.kind(&f.tag) && holding.get(u).zip(holding.get(t)).is_some_and(|(a, b)| a.is_disjoint(b))
        });
        // A rival more rooms hold, or as many and found first, keeps the kind's place.
        let beaten = rivals.into_iter().any(|(u, _, _)| {
            rooms_of(u) > rooms_of(t) || (rooms_of(u) == rooms_of(t) && order.iter().position(|o| o.0 == *u) < order.iter().position(|o| o.0 == *t))
        });
        if common(t) && !beaten {
            set.push((*p, *f));
        } else {
            left.push(*f);
        }
    }
    (set, left)
}

/// The typical rooms as unit types (`unittypes`): each type of room the enlarged views draw,
/// with every view of it (sheet, title, where: plans, RCP, power, mechanical, plumbing,
/// elevations), and each room of the type as an instance with its hand and how its type's plan
/// lies in it (turned, mirrored), as the stamping laid the views in. `(unit_types,
/// unit_instances)`.
pub(super) fn job_unit_types(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> (Vec<Value>, Vec<Value>) {
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    if types.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let k_in = super::perceive::units_per_inch(d);
    let upf = 12.0 * k_in;
    let inside = |r: &[f64; 4], c: cadaddy_geom::Vec2| c.x >= r[0] && c.x <= r[2] && c.y >= r[1] && c.y <= r[3];
    // Each type's views; its plan's linework (the first plan view: not an RCP, elevation or detail).
    let mut views: BTreeMap<BTreeSet<String>, Vec<Value>> = BTreeMap::new();
    let mut plan: BTreeMap<BTreeSet<String>, ([f64; 4], Vec<cadaddy_geom::Vec2>, String)> = BTreeMap::new();
    // The guest-room views of no one type (seen before a type's own views are: added after).
    let mut generic: Vec<Value> = Vec::new();
    // Each sheet once, whole: its entry, else (a sheet only of several levels' views, P-7) one
    // spanning all its views.
    let refs = job_sheet_refs(job);
    let base = |n: &str| n.split('/').next().unwrap_or(n).trim().to_ascii_uppercase();
    let mut sheets: Vec<super::printmep::SheetRef> = Vec::new();
    for r in &refs {
        let b = base(&r.number);
        match sheets.iter_mut().find(|s| base(&s.number) == b) {
            // The sheet's own entry wins; views of it widen a stand-in to the whole sheet.
            Some(s) if r.view.is_none() && r.number.trim().eq_ignore_ascii_case(&b) => *s = r.clone(),
            Some(s) if s.view.is_none() && s.number.trim().eq_ignore_ascii_case(&b) => {}
            Some(s) => {
                s.rect = [s.rect[0].min(r.rect[0]), s.rect[1].min(r.rect[1]), s.rect[2].max(r.rect[2]), s.rect[3].max(r.rect[3])];
                s.span = s.span.or(r.span);
            }
            None => sheets.push(super::printmep::SheetRef {
                view: None,
                number: if r.view.is_none() { r.number.clone() } else { b.clone() },
                ..r.clone()
            }),
        }
    }
    for sh in sheets.iter().take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let mut objects = None;
        let titled = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts);
        let titles: Vec<[f64; 2]> = titled.iter().map(|t| t.at).collect();
        for v in titled.iter().cloned() {
            let words = type_words(&v.title, Some(&vocabulary));
            // A view of "the guest room" naming no type and a floor (ENLARGED GUESTROOM - 3RD
            // FLOOR - SANITARY): every guest room type's, on that floor.
            let up = v.title.to_ascii_uppercase();
            let enlarged = up.contains("ENLARGED") || up.contains("PLAN");
            if !types.contains(&words) && enlarged && cadaddy_mepfix::wordrules::words("units.unit_plan_title_words").iter().any(|w| up.contains(w)) {
                let Some(region) = v.region.or_else(|| title_cell(v.at, &titles, sh.rect)) else {
                    progress_line(&format!("  unit types: {} {:?} at {:?}: no part of the sheet found for it", sh.number, v.title, v.at));
                    continue;
                };
                let levels = cadaddy_mepfix::sheet_reader::detect_levels(&v.title);
                for (_, list) in views.iter_mut().filter(|(w, _)| sleeping_room(w)) {
                    if list.len() < MAX_UNIT_VIEWS {
                        list.push(json!({"sheet": sh.number, "title": v.title, "rect": region, "sheet_rect": sh.rect, "scale": v.scale_text, "levels": levels}));
                    }
                }
                generic.push(
                    json!({"sheet": sh.number, "title": v.title, "rect": region, "sheet_rect": sh.rect, "scale": v.scale_text, "levels": levels}),
                );
                continue;
            }
            let Some(region) = v.region.filter(|_| view_room_type(&v.title, &types, &vocabulary).is_some()) else { continue };
            let list = views.entry(words.clone()).or_default();
            if list.len() < MAX_UNIT_VIEWS {
                list.push(json!({"sheet": sh.number, "title": v.title, "rect": region, "sheet_rect": sh.rect, "scale": v.scale_text}));
            }
            let up = v.title.to_ascii_uppercase();
            let side = [" WALL", "ELEVATION", "SECTION", "DETAIL", "RCP", "REFLECTED"].iter().any(|w| up.contains(w));
            if !side && !plan.contains_key(&words) {
                let objs = objects.get_or_insert_with(|| super::bspec::plan_objects(&sub));
                let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
                    objs.iter().filter(|e| super::bspec::centre(&sub, e).is_some_and(|c| inside(&region, c))).copied().collect();
                plan.insert(words, (region, super::grids::line_samples(&ents, upf), format!("{} {}", sh.number, v.title)));
            }
        }
    }
    if !generic.is_empty() {
        let names: Vec<String> =
            generic.iter().map(|g| format!("{} {}", g["sheet"].as_str().unwrap_or(""), g["title"].as_str().unwrap_or(""))).collect();
        progress_line(&format!("  unit types: guest-room views of no one type, each floor's: {names:?}"));
    }
    for (_, list) in views.iter_mut().filter(|(w, _)| sleeping_room(w)) {
        for g in &generic {
            if list.len() < MAX_UNIT_VIEWS && !list.contains(g) {
                list.push(g.clone());
            }
        }
    }
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let floor_lines = FloorLines::new(d, &room_boxes, ROOM_FIT_MARGIN_FT * upf, upf);
    let id_of = |w: &BTreeSet<String>| w.iter().cloned().collect::<Vec<_>>().join("-");
    // A room the rooms stage left unnumbered: the number printed in it on its floor's plan.
    let numbers = super::identity::number_texts(d);
    let printed = |outline: &[cadaddy_geom::Vec2]| -> Option<String> {
        let b = bbox(outline);
        let mid = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
        numbers
            .iter()
            .filter(|(_, at)| cadaddy_geom::point_in_polygon(outline, cadaddy_geom::Vec2::new(at[0], at[1])))
            .min_by(|a, b| (a.1[0] - mid[0]).hypot(a.1[1] - mid[1]).total_cmp(&(b.1[0] - mid[0]).hypot(b.1[1] - mid[1])))
            .map(|(n, _)| n.clone())
    };
    let mut unit_types = Vec::new();
    let mut instances = Vec::new();
    // Rooms to live in (guest rooms, dwelling units): not a corridor or a back-of-house room that
    // an enlarged view happens to show.
    for words in types.iter().filter(|w| sleeping_room(w)) {
        let of_type: Vec<usize> = (0..rooms.len()).filter(|i| rooms.get(*i).is_some_and(|r| type_words(&r.0, None) == *words)).collect();
        let Some(vs) = views.get(words) else { continue };
        // Its name: what its rooms are called most.
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();
        for i in &of_type {
            if let Some(r) = rooms.get(*i) {
                *names.entry(r.0.trim()).or_default() += 1;
            }
        }
        let name = names.iter().max_by_key(|(_, n)| **n).map_or_else(|| id_of(words), |(n, _)| (*n).to_string());
        let p = plan.get(words);
        unit_types.push(json!({
            "id": id_of(words), "name": name, "views": vs,
            "source": {"sheet": p.map_or_else(|| vs.first().and_then(|v| v.get("sheet")).cloned().unwrap_or(Value::Null), |p| json!(p.2.split(' ').next().unwrap_or(""))), "by": "guided job: typical-room views"},
        }));
        for i in of_type.iter().copied().take(MAX_STAMPED) {
            let Some((rname, level, outline, number)) = rooms.get(i) else { continue };
            let fit = p.and_then(|(region, lines, _)| {
                let b = room_boxes.get(i)?;
                rigid_room_fit(lines, *region, *b, &floor_lines, ROOM_FIT_MARGIN_FT * upf, 6.0 * k_in).map(|(f, _)| f).filter(|f| f.rigid)
            });
            let mut inst = json!({
                "number": if number.trim().is_empty() { printed(outline).unwrap_or_else(|| stamped_room(rname, number, i)) } else { number.trim().to_string() },
                "level": level, "type": id_of(words), "unit_type": id_of(words),
                "hand": if fit.is_some_and(|f| f.k >= 4) { "mirrored" } else { "normal" },
                "source": "guided job",
            });
            if let (Some(f), Some(p)) = (fit, p) {
                inst["fit"] =
                    json!({"rotation_deg": f64::from(f.k % 4) * 90.0, "mirrored": f.k >= 4, "view": p.2, "by": "linework (as the stamping)"});
            }
            instances.push(inst);
        }
    }
    (unit_types, instances)
}

/// What [`stamp_typical_runs`] made: the stamped runs, which of the runs it was given lie in a
/// typical room's plan (each `true` went into the rooms), and the count per sheet and view.
#[derive(Default)]
pub(super) struct StampedRuns {
    pub(super) runs: Vec<cadaddy_walk3d::MepRun>,
    pub(super) taken: Vec<bool>,
    pub(super) report: BTreeMap<String, usize>,
}

/// The basis of what a typical room's view (`title` on `sheet`) gives a room of its type (`room`):
/// derived from that view, not drawn in the room.
pub(super) fn typical_basis(sheet: &str, title: &str, room: &str) -> String {
    let room = room.trim();
    let into = if room.is_empty() { "a room of its type".to_string() } else { format!("room {room}") };
    format!("derived: the typical room view {} on {sheet}, laid into {into} at the same place in the room", title.trim())
}

/// The pipes and ducts of the typical-room plans (ENLARGED GUESTROOM - SANITARY's DOUBLE QUEEN
/// view) that no registration placed (`lost`): each, when all of it lies in a view whose title
/// names a room type, into every room of that type at the same place in the room, as their devices
/// are ([`stamp_typical_rooms`]). A room the floor's own plans already run that system through
/// (`placed`, in the model's coordinates) is left alone: no second count.
pub(super) fn stamp_typical_runs(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    sp: &cadaddy_walk3d::BuildingSpec,
    lost: &[cadaddy_walk3d::MepRun],
) -> StampedRuns {
    let mut out = StampedRuns { taken: vec![false; lost.len()], ..StampedRuns::default() };
    let placed = &sp.mep.runs;
    // Each room on its level as the spec names it (Q6271): the rooms stage may say `2` for
    // `Level 2`; a copy keeps the spec's name, and the floor's runs are found by it.
    let mut rooms = job_rooms(job);
    for (_, level, _, _) in &mut rooms {
        if let Some(l) = sp.level(level) {
            level.clone_from(&l.name);
        }
    }
    let (types, vocabulary) = room_types(&rooms);
    if types.is_empty() {
        return out;
    }
    let refs = job_sheet_refs(job);
    let floor_hinges = plan_hinges(d);
    let k_in = super::perceive::units_per_inch(d);
    let near = ROOM_SWING_FT * 12.0 * k_in;
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let room_boxes: Vec<[f64; 4]> = rooms.iter().map(|(_, _, o, _)| bbox(o)).collect();
    let floor_lines = FloorLines::closely(d, &room_boxes, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 12.0 * k_in);
    let inside = |v: &[f64; 4], p: &[f64; 2]| p[0] >= v[0] && p[0] <= v[2] && p[1] >= v[1] && p[1] <= v[3];
    let area = |r: &[f64; 4]| (r[2] - r[0]) * (r[3] - r[1]);
    // The systems the floor's plans run through each room already.
    let run_through = |level: &str, outline: &[cadaddy_geom::Vec2], system: &str| {
        placed.iter().any(|q| {
            sp.level(&q.level).map_or(q.level.as_str(), |l| l.name.as_str()).eq_ignore_ascii_case(level)
                && q.system == system
                && q.points.iter().any(|p| cadaddy_geom::point_in_polygon(outline, cadaddy_geom::Vec2::new(p[0], p[1])))
        })
    };
    let sheets: BTreeSet<String> = lost.iter().map(|r| sheet_key(&r.source_sheet)).collect();
    for sheet in sheets.iter().take(MAX_STAMP_SHEETS) {
        let Some(sh) = refs.iter().find(|r| sheet_key(&r.number) == *sheet && r.view.is_none()) else { continue };
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let (views, _) = room_views(&sub, &texts, &types, &vocabulary, &rooms);
        if views.is_empty() {
            continue;
        }
        let sheet_hinges = plan_hinges(&sub);
        let sheet_objects = super::bspec::plan_objects(&sub);
        let mut view_lines: BTreeMap<[u64; 4], Vec<cadaddy_geom::Vec2>> = BTreeMap::new();
        let mut turns: BTreeMap<([u64; 4], usize), RoomFit> = BTreeMap::new();
        for (i, r) in lost.iter().enumerate().filter(|(_, r)| sheet_key(&r.source_sheet) == *sheet) {
            if r.points.is_empty() {
                continue;
            }
            // The smallest typical view holding all of it.
            let Some((title, view, words)) =
                views.iter().filter(|(_, v, _)| r.points.iter().all(|p| inside(v, p))).min_by(|a, b| area(&a.1).total_cmp(&area(&b.1)))
            else {
                continue;
            };
            if let Some(t) = out.taken.get_mut(i) {
                *t = true;
            }
            for (ri, (_, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == *words) {
                if out.runs.len() >= MAX_STAMPED {
                    break;
                }
                if run_through(level, outline, &r.system) {
                    continue;
                }
                let b = bbox(outline);
                let turn = *turns.entry((view.map(f64::to_bits), ri)).or_insert_with(|| {
                    let lines = view_lines.entry(view.map(f64::to_bits)).or_insert_with(|| {
                        let mine: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = sheet_objects
                            .iter()
                            .filter(|e| {
                                super::bspec::centre(&sub, e).is_some_and(|c| c.x >= view[0] && c.x <= view[2] && c.y >= view[1] && c.y <= view[3])
                            })
                            .copied()
                            .collect();
                        super::grids::line_samples(&mine, 12.0 * k_in)
                    });
                    rigid_room_fit(lines, *view, b, &floor_lines, ROOM_FIT_MARGIN_FT * 12.0 * k_in, 6.0 * k_in).map(|f| f.0).unwrap_or(RoomFit {
                        k: room_turn(*view, b, &hinges_in(&sheet_hinges, *view, 0.0), &hinges_in(&floor_hinges, b, near)),
                        from: cadaddy_geom::Vec2::new(0.0, 0.0),
                        to: cadaddy_geom::Vec2::new(0.0, 0.0),
                        rigid: false,
                        fine: None,
                        ties: 0,
                    })
                });
                let Some(points) = r.points.iter().map(|p| place_in_room(*p, *view, b, turn)).collect::<Option<Vec<[f64; 2]>>>() else { continue };
                let mut copy = r.clone();
                copy.points = points;
                copy.level.clone_from(level);
                copy.id = String::new();
                copy.objects = Vec::new();
                // No plan draws it in this room: it is the typical room's, laid in (Q6216).
                if copy.made.is_drawn() {
                    super::provenance::set_run(&mut copy, cadaddy_walk3d::Made::Derived, typical_basis(&r.source_sheet, title, number));
                }
                out.runs.push(copy);
                *out.report.entry(format!("{sheet} {title}")).or_default() += 1;
            }
        }
    }
    out
}
