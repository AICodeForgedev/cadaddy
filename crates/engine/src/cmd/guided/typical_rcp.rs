//! BIM build: the typical rooms' reflected ceiling plans: ceiling candidates, areas, lights at their RCP spots, elevation heights.

use super::*;
use cadaddy_mepfix::key;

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
                let luminaire =
                    (text(key::KIND).contains("luminaire") && !text(key::KIND).contains("wall")) || text(key::IFC_CLASS) == "ifclightfixture";
                (luminaire && text(key::MOUNTING) == "ceiling").then_some(())?;
                let (b, _, _) = super::propfill::extent(d, e)?;
                Some((e.handle, b.center() - super::bspec::stacked_by(e), super::bspec::made_level(e)?, text(key::ROOM).trim().to_ascii_uppercase()))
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
            unmatched.push(json!({key::ROOM: room_name(*ri), "nearest_luminaire_ft": far}));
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
