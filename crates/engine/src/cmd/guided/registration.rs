//! Registration and placement of trade sheets and enlarged views onto the floor plans.

use super::*;

/// A view of a typical room or of one room (stamped into its rooms, not placed as a part of the
/// floor): its title names one of the job's room types (the words of a name several rooms carry:
/// `types`, their words `vocabulary`), or says it is a unit's, a typical one or a room's.
pub(super) fn room_view(title: &str, types: &BTreeSet<BTreeSet<String>>, vocabulary: &BTreeSet<String>) -> bool {
    let up = title.to_ascii_uppercase();
    let words = type_words(title, Some(vocabulary));
    (!words.is_empty() && types.contains(&words)) || cadaddy_mepfix::wordrules::words("units.typical_view_words").iter().any(|w| up.contains(w))
}

/// An enlarged view the sheet map registered on its overall plan (by its grids, tags, boundary
/// box or walls): its sheet, where its items are on that sheet, and the fit onto the overall
/// plan's sheet.
pub(super) struct EnlargedFit {
    pub(super) sheet: String,
    pub(super) reach: [f64; 4],
    pub(super) inner: Vec<[f64; 4]>,
    pub(super) fit: cadaddy_mepfix::tagid::Sim,
}

/// The job's registered enlarged views of a part of a floor (not a typical room's), from its sheet
/// map.
/// How many drawing units a foot of each imported sheet's plans is, by the sheet's number: the
/// scale it came in at (drawing units per sheet inch) times the scale its plan views print, for
/// the sheets whose import read the latter (Q6396).
pub(super) fn sheet_import_scales(job: &GuidedJob) -> Vec<(String, f64)> {
    job.sheet_scales
        .iter()
        .filter_map(|sc| {
            let u = sc.scale * sc.plan_scale?;
            (u.is_finite() && u > 0.0).then(|| (sc.sheet.split('/').next().unwrap_or(&sc.sheet).to_string(), u))
        })
        .collect()
}

pub(super) fn enlarged_fits(job: &GuidedJob) -> Vec<EnlargedFit> {
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let rect = |v: &Value| -> Option<[f64; 4]> {
        let a: Vec<f64> = v.as_array()?.iter().filter_map(Value::as_f64).collect();
        <[f64; 4]>::try_from(a).ok().filter(|r| r.iter().all(|x| x.is_finite()))
    };
    job.links
        .as_ref()
        .and_then(|l| l.get("enlarged"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|e| e.get("registered").and_then(Value::as_bool) == Some(true))
        .filter(|e| !room_view(e.get("title").and_then(Value::as_str).unwrap_or(""), &types, &vocabulary))
        .filter_map(|e| {
            let f = rect(e.get("fit")?)?;
            let fit = cadaddy_mepfix::tagid::Sim { a: f[0], b: f[1], tx: f[2], ty: f[3] };
            Some(EnlargedFit {
                sheet: e.get("on_sheet").and_then(Value::as_str)?.to_string(),
                reach: rect(e.get("reach")?)?,
                inner: e.get("inner").and_then(Value::as_array).map(|v| v.iter().filter_map(rect).collect()).unwrap_or_default(),
                fit,
            })
        })
        .filter(|e| e.fit.scale() > 0.0)
        .take(MAX_ENLARGED_FITS)
        .collect()
}

/// Registered enlarged views the placer takes at most.
pub(super) const MAX_ENLARGED_FITS: usize = 500;

/// A registered enlarged view of a part of a floor, where it is the authority on its overall plan
/// (Q6767): its boundary (overall plan units) on that plan's sheet, and its own sheet, the reach
/// of its items there (less the smaller views inside it) and its fit onto the overall plan, all
/// sheets normalised. Not a typical room's or one room's view: those are stamped into their rooms.
pub(super) struct EnlargedCopyView {
    pub(super) overall: String,
    pub(super) boundary: [f64; 4],
    pub(super) sheet: String,
    pub(super) reach: Option<[f64; 4]>,
    pub(super) inner: Vec<[f64; 4]>,
    pub(super) fit: Option<cadaddy_mepfix::tagid::Sim>,
}

impl EnlargedCopyView {
    /// Where a point of the view's sheet is on its overall plan, when the view holds it.
    pub(super) fn place(&self, sheet: &str, at: [f64; 2]) -> Option<[f64; 2]> {
        let inside = |r: &[f64; 4]| at[0] >= r[0] && at[0] <= r[2] && at[1] >= r[1] && at[1] <= r[3];
        let sheet = cadaddy_mepfix::printlinks::norm_sheet(sheet.split('/').next().unwrap_or(sheet));
        (sheet == self.sheet && self.reach.as_ref().is_some_and(inside) && !self.inner.iter().any(inside)).then_some(())?;
        Some(self.fit?.apply(at))
    }

    /// Whether a point of a sheet lies inside the view's boundary on its overall plan.
    pub(super) fn covers(&self, sheet: &str, at: [f64; 2]) -> bool {
        let b = &self.boundary;
        cadaddy_mepfix::printlinks::norm_sheet(sheet.split('/').next().unwrap_or(sheet)) == self.overall
            && at[0] >= b[0]
            && at[0] <= b[2]
            && at[1] >= b[1]
            && at[1] <= b[3]
    }
}

/// Whether two devices' kinds can be one device that an enlarged view and its overall plan both
/// draw (Q6873): the same kind, or kinds of one trade (both low-voltage outlets, or both power
/// devices: one plan's quad receptacle, the other's duplex, as two readers name one symbol), or a
/// mark neither reader resolved. A data outlet is never a copy of a receptacle beside it.
pub(super) fn copy_kinds(a: &str, b: &str) -> bool {
    let generic = |k: &str| k.trim().is_empty() || k.trim().eq_ignore_ascii_case("device");
    a == b || generic(a) || generic(b) || super::keynotes::lv_kind(a) == super::keynotes::lv_kind(b)
}

/// The job's registered enlarged views of a part of a floor with a boundary on their overall plan
/// ([`EnlargedCopyView`]), whether or not the sheet map read devices on them by their marks (a
/// view whose devices are drawn as symbols alone is the authority there all the same).
pub(super) fn enlarged_copy_views(job: &GuidedJob) -> Vec<EnlargedCopyView> {
    let Some(enlarged) = job.links.as_ref().and_then(|l| l.get("enlarged")).and_then(Value::as_array) else {
        return Vec::new();
    };
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let rect = |v: &Value| -> Option<[f64; 4]> {
        let a: Vec<f64> = v.as_array()?.iter().filter_map(Value::as_f64).collect();
        <[f64; 4]>::try_from(a).ok().filter(|r| r.iter().all(|x| x.is_finite()) && r[0] <= r[2] && r[1] <= r[3])
    };
    let four = |v: &Value| -> Option<[f64; 4]> {
        let a: Vec<f64> = v.as_array()?.iter().filter_map(Value::as_f64).collect();
        <[f64; 4]>::try_from(a).ok().filter(|r| r.iter().all(|x| x.is_finite()))
    };
    let norm = |v: Option<&Value>| v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(cadaddy_mepfix::printlinks::norm_sheet);
    enlarged
        .iter()
        .filter(|e| e.get("registered").and_then(Value::as_bool) == Some(true))
        .filter(|e| !room_view(e.get("title").and_then(Value::as_str).unwrap_or(""), &types, &vocabulary))
        .filter_map(|e| {
            let fit = e.get("fit").and_then(four).map(|f| cadaddy_mepfix::tagid::Sim { a: f[0], b: f[1], tx: f[2], ty: f[3] });
            Some(EnlargedCopyView {
                overall: norm(e.get("target_sheet").or_else(|| e.get("overall_sheet")))?,
                boundary: rect(e.get("boundary")?)?,
                sheet: norm(e.get("on_sheet").or_else(|| e.get("sheet")))?,
                reach: e.get("reach").and_then(rect),
                inner: e.get("inner").and_then(Value::as_array).map(|v| v.iter().filter_map(rect).collect()).unwrap_or_default(),
                fit: fit.filter(|f| f.scale().is_finite() && f.scale() > 0.0),
            })
        })
        .take(MAX_ENLARGED_FITS)
        .collect()
}

/// The enlarged views of a part of a floor the sheet map gave a level (Q6700): the level whose
/// floor plan a view registered onto, else the one it gave a view that registered nowhere (its
/// title's, or the level its sheet's other views registered onto). Not a typical room's view (its
/// devices are stamped into the rooms of its type).
pub(super) struct EnlargedLevels {
    /// (sheet, reach, the smaller views inside it, level): the registered views first.
    pub(super) views: Vec<(String, [f64; 4], Vec<[f64; 4]>, String)>,
}

impl EnlargedLevels {
    pub(super) fn of(job: &GuidedJob) -> Self {
        let Some(enlarged) = job.links.as_ref().and_then(|l| l.get("enlarged")).and_then(Value::as_array) else {
            return Self { views: Vec::new() };
        };
        let rooms = job_rooms(job);
        let (types, vocabulary) = room_types(&rooms);
        let rect = |v: &Value| -> Option<[f64; 4]> {
            let a: Vec<f64> = v.as_array()?.iter().filter_map(Value::as_f64).collect();
            <[f64; 4]>::try_from(a).ok().filter(|r| r.iter().all(|x| x.is_finite()))
        };
        let mut listed: Vec<&Value> = enlarged.iter().collect();
        listed.sort_by_key(|e| e.get("registered").and_then(Value::as_bool) != Some(true));
        let views = listed
            .into_iter()
            .filter(|e| !room_view(e.get("title").and_then(Value::as_str).unwrap_or(""), &types, &vocabulary))
            .filter_map(|e| {
                let level = e.get("level").and_then(Value::as_str).map(str::trim).filter(|l| !l.is_empty())?.to_string();
                let sheet = cadaddy_mepfix::printlinks::norm_sheet(e.get("on_sheet").and_then(Value::as_str)?);
                let inner = e.get("inner").and_then(Value::as_array).map(|v| v.iter().filter_map(rect).collect()).unwrap_or_default();
                Some((sheet, rect(e.get("reach")?)?, inner, level))
            })
            .take(MAX_ENLARGED_FITS)
            .collect();
        Self { views }
    }

    /// The level of the view holding a point of a sheet (its number, `E-9/2` read as `E-9`).
    pub(super) fn at(&self, sheet: &str, at: [f64; 2]) -> Option<&str> {
        if self.views.is_empty() {
            return None;
        }
        let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
        let sheet = cadaddy_mepfix::printlinks::norm_sheet(sheet.split('/').next().unwrap_or(sheet));
        self.views
            .iter()
            .find(|(s, reach, inner, _)| *s == sheet && inside(reach, at) && !inner.iter().any(|r| inside(r, at)))
            .map(|(_, _, _, level)| level.as_str())
    }
}

/// Devices read off a sheet that names no level (an enlarged plan titled by its area alone:
/// `ENLARGED CORE POWER PLAN`) take the level of the enlarged view holding them
/// ([`EnlargedLevels`], Q6700). The placer puts each device onto its level's plan, so one of no
/// level is placed nowhere. How many took a level.
pub(super) fn levels_from_enlarged(job: &GuidedJob, devices: &mut [super::readers::ReadDevice]) -> usize {
    if !devices.iter().any(|dv| dv.level.trim().is_empty()) {
        return 0;
    }
    let views = EnlargedLevels::of(job);
    let mut n = 0usize;
    for dv in devices.iter_mut().filter(|dv| dv.level.trim().is_empty()) {
        if let Some(level) = views.at(&dv.sheet, dv.at) {
            dv.level = level.to_string();
            n += 1;
        }
    }
    n
}

/// The enlarged sheets are the authority inside their boundaries (one count per device): each
/// registered enlarged plan's devices are moved to where they sit on its overall plan (and take
/// that plan's level), and the overall plan's devices inside the boundary are left out. An
/// enlarged plan that shows no devices leaves the overall plan's alone. Returns (moved, left out).
pub(super) fn enlarged_authority(job: &GuidedJob, links: &cadaddy_mepfix::printlinks::SheetLinks, census: &mut DeviceCensus) -> (usize, usize) {
    let mut moves: BTreeMap<&str, &cadaddy_mepfix::printlinks::Enlarged> = BTreeMap::new();
    let mut ignored: BTreeMap<&str, &cadaddy_mepfix::printlinks::Enlarged> = BTreeMap::new();
    // A typical room's or one room's view is no part of a floor (Q6159): its devices stay on it, to
    // be stamped into its rooms.
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    for e in links.enlarged.iter().filter(|e| e.registered && e.fit.is_some() && e.devices > 0 && !room_view(&e.title, &types, &vocabulary)) {
        for h in &e.device_handles {
            moves.insert(h.as_str(), e);
        }
        ignored.extend(e.ignored_handles.iter().map(|h| (h.as_str(), e)));
    }
    // A registered view's other devices, by where they are: the types its own sheet's legend
    // doesn't list (a submittal's), the switches read at their designations. Not a typical room's
    // or one room's view: those are stamped into their rooms.
    let views: Vec<&cadaddy_mepfix::printlinks::Enlarged> = links
        .enlarged
        .iter()
        .filter(|e| e.registered && e.fit.is_some() && e.devices > 0 && e.reach.is_some() && !room_view(&e.title, &types, &vocabulary))
        .collect();
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
    let sheet_of = |n: &str| cadaddy_mepfix::printlinks::norm_sheet(n.split('/').next().unwrap_or(n));
    let by_place = |dv: &super::readers::ReadDevice| {
        views.iter().copied().find(|e| {
            sheet_of(&dv.sheet) == sheet_of(&e.sheet) && e.reach.is_some_and(|r| inside(&r, dv.at)) && !e.inner.iter().any(|r| inside(r, dv.at))
        })
    };
    let (mut moved, mut dropped) = (0usize, 0usize);
    let mut keep = Vec::with_capacity(census.placed.len());
    // The devices moved off each enlarged plan (its sheet, tag, where on the overall plan, handle,
    // kind), and the overall plan's copies left out (with their enlarged plan): one object each.
    let mut moved_off: Vec<(&str, String, [f64; 2], String, String)> = Vec::new();
    let mut left_out: Vec<(super::readers::ReadDevice, &str)> = Vec::new();
    let parts = super::hoistway::rules().parts;
    for mut dv in std::mem::take(&mut census.placed) {
        if let Some(e) = moves.get(dv.handle.as_str()).copied().or_else(|| by_place(&dv))
            && let Some(at) = e.place(dv.at)
        {
            dv.at = at;
            dv.level = job.level_at(at).map_or_else(|| e.level.clone(), |r| r.level.clone());
            // An elevator pit or hoistway (shaft) plan's device belongs in the pit or at the top
            // of the hoistway, whatever storey the view registered onto (Q6615).
            if let Some(part) = super::hoistway::part_of(&e.title, &parts) {
                dv.hoistway = part.name().into();
                dv.hoistway_view = format!("{} view {} \"{}\"", e.sheet, e.detail, e.title.trim());
            }
            moved += 1;
            moved_off.push((e.sheet.as_str(), dv.tag.clone(), at, dv.handle.clone(), super::unitmarks::kind_of(&dv)));
        } else if let Some(e) = ignored.get(dv.handle.as_str()) {
            left_out.push((dv, e.sheet.as_str()));
            continue;
        }
        keep.push(dv);
    }
    // An overall plan's device of a kind its enlarged plan shows none of ([`copy_kinds`]) is no
    // copy of the enlarged plan's (Q6873: a power plan registered onto the data plan of its floor
    // leaves the data outlets there): it stays.
    let mut kept_kinds: BTreeMap<String, usize> = BTreeMap::new();
    for (dv, sheet) in left_out {
        let kind = super::unitmarks::kind_of(&dv);
        if !moved_off.iter().any(|(s, _, _, _, k)| *s == sheet && copy_kinds(k, &kind)) {
            *kept_kinds.entry(format!("{kind} on {}", dv.sheet)).or_default() += 1;
            keep.push(dv);
            continue;
        }
        if let Some(n) = census.by_type.get_mut(&dv.tag) {
            *n = n.saturating_sub(1);
        }
        dropped += 1;
        census.enlarged_left_out.push(dv.clone());
        let Ok(h) = u64::from_str_radix(&dv.handle, 16) else { continue };
        let gap = |at: &[f64; 2]| (at[0] - dv.at[0]).hypot(at[1] - dv.at[1]);
        let kept = moved_off.iter().filter(|(s, t, _, _, _)| *s == sheet && *t == dv.tag).min_by(|a, b| gap(&a.2).total_cmp(&gap(&b.2)));
        let f = match kept {
            Some(k) => MarkFate::duplicate(&kind, &k.3, &format!("the enlarged plan {sheet} shows it: the overall plan's copy is left out")),
            None => MarkFate::left_out(
                &kind,
                super::inventory::NOT_BUILT,
                &format!(
                    "the enlarged plan {sheet} is the authority there and shows its {kind}s, but not this {}: the overall plan's is left out",
                    dv.tag
                ),
            ),
        };
        census.fates.push((h, f));
    }
    if !kept_kinds.is_empty() {
        progress_line(&format!(
            "  overall plans' devices inside an enlarged plan's boundary kept (the enlarged plan shows none of their kind): {kept_kinds:?}"
        ));
    }
    census.by_type.retain(|_, n| *n > 0);
    census.placed = keep;
    (moved, dropped)
}

/// The enlarged views of a part of a floor the sheet map could not register onto their level's
/// plan, though they show devices (Q6549): one finding naming each view (its sheet, number and
/// title), its devices not placed until it is registered. A typical room's or one room's view is
/// not among them (its devices are stamped into its rooms). The views, as `{sheet, detail, title,
/// level, devices}`.
pub(super) fn unregistered_enlarged(job: &mut GuidedJob, links: &cadaddy_mepfix::printlinks::SheetLinks) -> Vec<Value> {
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let views: Vec<Value> = links
        .enlarged
        .iter()
        .filter(|e| !e.registered && e.devices > 0 && !room_view(&e.title, &types, &vocabulary))
        .take(MAX_UNREGISTERED_LISTED)
        .map(|e| json!({"sheet": e.sheet, "detail": e.detail, "title": e.title, "level": e.level, "devices": e.devices}))
        .collect();
    if views.is_empty() {
        return views;
    }
    let named: Vec<String> = views
        .iter()
        .map(|v| {
            let detail = v["detail"].as_str().filter(|d| !d.trim().is_empty()).map(|d| format!(" view {d}")).unwrap_or_default();
            let title = v["title"].as_str().filter(|t| !t.trim().is_empty()).map(|t| format!(" \"{t}\"")).unwrap_or_default();
            format!("{}{detail}{title}: {} devices", v["sheet"].as_str().unwrap_or("?"), v["devices"])
        })
        .collect();
    progress_line(&format!("  enlarged views not registered onto their level's plan (their devices not placed): {}", named.join("; ")));
    job.add_finding(
        StageName::Devices,
        &format!("{} enlarged view(s) did not register onto their level's plan", views.len()),
        &format!(
            "No grid line, door or room number, boundary box or wall of these views lines up with a plan of their level, so the devices only they show are not placed: {}",
            named.join("; ")
        ),
        3,
        vec!["Register each view onto its level's plan (by its grids, walls or the fixtures it shares with the overall plan), then build again".into()],
        None,
        false,
    );
    views
}

/// Unregistered enlarged views a finding names, at most.
pub(super) const MAX_UNREGISTERED_LISTED: usize = 40;

/// Where `p` of a typical-room view (its block of linework `view`) falls in a room whose outline
/// spans `room` (both `[x0, y0, x1, y1]`): the same share across and up, the view turned a quarter
/// when the room runs the other way.
pub(super) fn into_room(p: [f64; 2], view: [f64; 4], room: [f64; 4]) -> Option<[f64; 2]> {
    let (vw, vh) = (view[2] - view[0], view[3] - view[1]);
    let (rw, rh) = (room[2] - room[0], room[3] - room[1]);
    let k = if (vw > vh) != (rw > rh) { 1 } else { 0 };
    into_room_turned(p, view, room, k)
}

/// [`into_room`] with the view turned `k % 4` quarters and, for `k >= 4`, mirrored first: a
/// typical room's plan drawn as one unit and the rooms of its type facing every way along the
/// corridors (turned half round across the corridor, mirrored either side of a shared wall).
pub(super) fn into_room_turned(p: [f64; 2], view: [f64; 4], room: [f64; 4], k: u8) -> Option<[f64; 2]> {
    let (vw, vh) = (view[2] - view[0], view[3] - view[1]);
    let (rw, rh) = (room[2] - room[0], room[3] - room[1]);
    if !(vw > 0.0 && vh > 0.0 && rw > 0.0 && rh > 0.0) {
        return None;
    }
    let (u, v) = (((p[0] - view[0]) / vw).clamp(0.0, 1.0), ((p[1] - view[1]) / vh).clamp(0.0, 1.0));
    let u = if k >= 4 { 1.0 - u } else { u };
    let (u, v) = match k % 4 {
        1 => (v, 1.0 - u),
        2 => (1.0 - u, 1.0 - v),
        3 => (1.0 - v, u),
        _ => (u, v),
    };
    Some([room[0] + u * rw, room[1] + v * rh])
}

/// How a typical-room view goes into one room: the turn (and mirror) of [`into_room_turned`] that
/// lays the view's door swings (their hinges, `view_hinges`) nearest the swings the floor plan
/// draws in and round the room (`room_hinges`); the plain quarter-turn rule of [`into_room`]
/// with fewer than two swings to go by.
pub(super) fn room_turn(view: [f64; 4], room: [f64; 4], view_hinges: &[cadaddy_geom::Vec2], room_hinges: &[cadaddy_geom::Vec2]) -> u8 {
    room_turn_by(view, room, view_hinges, room_hinges, &[], &[], 0.0)
}

/// [`room_turn`], first by the view's own wall devices (`on_walls`: where it draws them): the turn
/// that puts the most of them within `reach` of the room's outline (`outline`, on its walls), then
/// the door swings, then the plain way.
pub(super) fn room_turn_by(
    view: [f64; 4],
    room: [f64; 4],
    view_hinges: &[cadaddy_geom::Vec2],
    room_hinges: &[cadaddy_geom::Vec2],
    on_walls: &[[f64; 2]],
    outline: &[cadaddy_geom::Vec2],
    reach: f64,
) -> u8 {
    let (vw, vh) = (view[2] - view[0], view[3] - view[1]);
    let (rw, rh) = (room[2] - room[0], room[3] - room[1]);
    let plain = if (vw > vh) != (rw > rh) { 1 } else { 0 };
    let use_devices = on_walls.len() >= 2 && outline.len() >= 3;
    let use_swings = view_hinges.len() >= 2 && room_hinges.len() >= 2;
    if !use_devices && !use_swings {
        return plain;
    }
    let cap = 0.5 * rw.max(rh);
    // Devices off the walls (fewer is better), then the swings' distances.
    let score = |k: u8| -> (usize, f64) {
        let off = if use_devices {
            on_walls
                .iter()
                .filter_map(|p| into_room_turned(*p, view, room, k))
                .filter(|q| edge_distance(outline, cadaddy_geom::Vec2::new(q[0], q[1])) > reach)
                .count()
        } else {
            0
        };
        let swings = if use_swings {
            view_hinges
                .iter()
                .filter_map(|h| into_room_turned([h.x, h.y], view, room, k))
                .map(|q| room_hinges.iter().map(|r| r.dist(cadaddy_geom::Vec2::new(q[0], q[1]))).fold(cap, f64::min))
                .sum()
        } else {
            0.0
        };
        (off, swings)
    };
    // The plain way wins a tie (the same score: a symmetric room).
    let mut best = (score(plain), plain);
    for k in 0..8u8 {
        let sc = score(k);
        if sc.0 < best.0.0 || (sc.0 == best.0.0 && sc.1 < best.0.1 - 1e-6) {
            best = (sc, k);
        }
    }
    best.1
}

/// How a typical-room view goes into one room: laid at its printed scale (`rigid`: turned `k`,
/// its middle `from` onto `to`, both sheets read at their scale notes), else by shares of its box
/// ([`into_room_turned`] with `k`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RoomFit {
    pub(super) k: u8,
    pub(super) from: cadaddy_geom::Vec2,
    pub(super) to: cadaddy_geom::Vec2,
    pub(super) rigid: bool,
    /// How well the laying lies on the floor's lines once refined ([`refine_fit`]); `None`: not
    /// refined (laid by proportion, or no straight pieces near).
    pub(super) fine: Option<FitQuality>,
    /// The other turns the linework fits as well (within [`NEAR_TIE_PCT`]), a bit each (`1 << k`):
    /// the room reads the same those ways (a symmetric room), so the linework alone doesn't
    /// settle which.
    pub(super) ties: u8,
}

/// `v` turned `k % 4` quarters counter-clockwise, mirrored across first for `k >= 4`.
pub(super) fn turn_vec(v: cadaddy_geom::Vec2, k: u8) -> cadaddy_geom::Vec2 {
    let v = if k >= 4 { cadaddy_geom::Vec2::new(-v.x, v.y) } else { v };
    match k % 4 {
        1 => cadaddy_geom::Vec2::new(-v.y, v.x),
        2 => cadaddy_geom::Vec2::new(-v.x, -v.y),
        3 => cadaddy_geom::Vec2::new(v.y, -v.x),
        _ => v,
    }
}

/// [`turn_vec`] undone.
pub(super) fn unturn_vec(v: cadaddy_geom::Vec2, k: u8) -> cadaddy_geom::Vec2 {
    let back = turn_vec(v, (4 - k % 4) % 4);
    if k >= 4 { cadaddy_geom::Vec2::new(-back.x, back.y) } else { back }
}

/// Where a point `q` of the room came from in the view, for a rigid `fit` ([`place_in_room`]
/// undone).
pub(super) fn view_point(q: [f64; 2], fit: RoomFit) -> Option<[f64; 2]> {
    let p = fit.from + unturn_vec(cadaddy_geom::Vec2::new(q[0], q[1]) - fit.to, fit.k);
    (fit.rigid && p.is_finite()).then_some([p.x, p.y])
}

/// Where `p` of the view `view` goes in a room spanning `room` by `fit`.
pub(super) fn place_in_room(p: [f64; 2], view: [f64; 4], room: [f64; 4], fit: RoomFit) -> Option<[f64; 2]> {
    if fit.rigid {
        let q = fit.to + turn_vec(cadaddy_geom::Vec2::new(p[0], p[1]) - fit.from, fit.k);
        q.is_finite().then_some([q.x, q.y])
    } else {
        into_room_turned(p, view, room, fit.k)
    }
}

/// A typical or one-room view's laying into one room, as the job reports it and asks about it:
/// the view (its sheet and title), the room's level and name, the fit and what it says.
#[derive(Clone, Debug)]
pub(super) struct ViewFit {
    pub(super) view: String,
    pub(super) level: String,
    pub(super) room: String,
    pub(super) fit: RoomFit,
    pub(super) note: String,
}

impl ViewFit {
    /// Whether the job asks about it: a symmetric room the linework and the door swings leave
    /// open, or a fit lying more than [`MAX_FIT_RESIDUAL_IN`] off the room's lines.
    pub(super) fn asked(&self) -> bool {
        self.fit.ties != 0 || self.fit.fine.is_some_and(|q| q.residual_in > MAX_FIT_RESIDUAL_IN)
    }
}

/// A view laid this far (inches, its [`FitQuality::residual_in`]) off its room's lines or more is
/// asked about: a unit drawn otherwise than its plan, or a plan of another unit.
pub(super) const MAX_FIT_RESIDUAL_IN: f64 = 1.0;

/// How far (inches) a view's door swing may land from the floor plan's for the swings to settle a
/// symmetric room's turn ([`settle_tie`]).
pub(super) const SWING_MATCH_IN: f64 = 6.0;

/// A turn of [`turn_vec`]'s eight in words.
pub(super) fn turn_words(k: u8) -> String {
    let quarter = match k % 4 {
        1 => "turned a quarter left",
        2 => "turned half round",
        3 => "turned a quarter right",
        _ => "as drawn",
    };
    if k >= 4 { format!("mirrored, {quarter}") } else { quarter.to_string() }
}

/// The turns of a fit's `ties` (bits of [`RoomFit::ties`]).
pub(super) fn tied_turns(ties: u8) -> impl Iterator<Item = u8> {
    (0..8u8).filter(move |k| ties & (1 << k) != 0)
}

/// A fit [`rigid_room_fit`] left tied with other turns (`fit.ties`; `others`: their fits) settled
/// by the door swings: the one laying that puts the most of the view's swings (their hinges,
/// `view_hinges`) within `reach` of the floor plan's (`room_hinges`) wins; two as good leave the
/// tie. With whether the swings settled it.
pub(super) fn settle_tie(
    fit: RoomFit,
    others: &[RoomFit],
    view: [f64; 4],
    room: [f64; 4],
    view_hinges: &[cadaddy_geom::Vec2],
    room_hinges: &[cadaddy_geom::Vec2],
    reach: f64,
) -> (RoomFit, bool) {
    if fit.ties == 0 || others.is_empty() || view_hinges.is_empty() {
        return (fit, false);
    }
    let matched = |f: &RoomFit| {
        view_hinges
            .iter()
            .filter_map(|h| place_in_room([h.x, h.y], view, room, *f))
            .filter(|q| room_hinges.iter().any(|r| r.dist(cadaddy_geom::Vec2::new(q[0], q[1])) <= reach))
            .count()
    };
    let scored: Vec<(usize, RoomFit)> = std::iter::once(fit).chain(others.iter().copied()).map(|f| (matched(&f), f)).collect();
    let most = scored.iter().map(|s| s.0).max().unwrap_or(0);
    let mut best = scored.iter().filter(|s| s.0 == most);
    match (best.next(), best.next()) {
        (Some((n, f)), None) if *n > 0 => (RoomFit { ties: 0, ..*f }, true),
        _ => (fit, false),
    }
}

/// What a view's laying into its room says, for its devices' basis: how it was laid, its turn,
/// the fit's residual and its share of lines on the floor's, and a symmetric room's other turns
/// (`lost`: those the door swings ruled out, a bit each).
pub(super) fn fit_note(fit: &RoomFit, lost: u8) -> String {
    let mut note = if !fit.rigid {
        format!("laid by its box's proportions (its linework gave no fit), {}", turn_words(fit.k))
    } else {
        match fit.fine {
            Some(q) => format!(
                "laid on the floor plan's linework, {}: residual {:.2} in, {}% of its lines within {REFINE_ON_IN} in of the plan's",
                turn_words(fit.k),
                q.residual_in,
                100 * q.on / q.of.max(1)
            ),
            None => format!("laid on the floor plan's linework, {} (to the fit's six-inch vote)", turn_words(fit.k)),
        }
    };
    let words = |m: u8| tied_turns(m).map(turn_words).collect::<Vec<_>>().join("; ");
    if fit.ties != 0 {
        note.push_str(&format!(
            "; it fits within {NEAR_TIE_PCT}% as well laid {} (a symmetric room) and the door swings don't tell: asked",
            words(fit.ties)
        ));
    } else if lost != 0 {
        note.push_str(&format!("; it fits within {NEAR_TIE_PCT}% as well laid {} (a symmetric room): the door swings chose", words(lost)));
    }
    if fit.fine.is_some_and(|q| q.residual_in > MAX_FIT_RESIDUAL_IN) {
        note.push_str(&format!("; more than {MAX_FIT_RESIDUAL_IN} in off the room's lines: asked"));
    }
    note
}

/// A floor plan's linework samples by 20' cells, for laying the typical-room views on the rooms;
/// and the same lines' straight pieces, to lay a view to a fraction of an inch ([`refine_fit`]).
pub(super) struct FloorLines {
    pub(super) cell: f64,
    pub(super) cells: std::collections::HashMap<(i64, i64), Vec<cadaddy_geom::Vec2>>,
    pub(super) pieces: Pieces,
    /// Drawing units per inch.
    pub(super) k_in: f64,
}

/// The cells [`Pieces`] keeps its straight pieces by, inches.
pub(super) const PIECE_CELL_IN: f64 = 24.0;
/// Straight pieces a [`FloorLines`] keeps, at most.
pub(super) const MAX_FLOOR_PIECES: usize = 2_000_000;

/// The straight pieces of `ents`' lines and polylines (as [`super::grids::line_samples`] samples
/// them).
pub(super) fn straight_pieces(ents: &[&std::sync::Arc<cadaddy_doc::Entity>]) -> Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)> {
    let mut out = Vec::new();
    for e in ents {
        match &e.kind {
            cadaddy_doc::EntityKind::Line(l) => out.push((l.a.xy(), l.b.xy())),
            cadaddy_doc::EntityKind::LwPolyline(pl) => {
                out.extend(pl.vertices.windows(2).map(|w| (w[0].p, w[1].p)));
                if pl.closed && pl.vertices.len() > 2 {
                    out.push((pl.vertices[pl.vertices.len() - 1].p, pl.vertices[0].p));
                }
            }
            _ => {}
        }
        if out.len() >= MAX_FLOOR_PIECES {
            break;
        }
    }
    out.retain(|(a, b)| a.is_finite() && b.is_finite() && a.dist(*b) > 1e-9);
    out
}

/// The straight pieces a view's samples lie on: each two samples in a row at most `step` apart
/// ([`super::grids::line_samples`] samples a piece in steps no longer than its step; the next
/// piece's first sample is farther, or lies on the piece's own line).
pub(super) fn sample_pieces(pts: &[cadaddy_geom::Vec2], step: f64) -> Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)> {
    pts.windows(2).filter(|w| w[0].dist(w[1]) <= step && w[0].dist(w[1]) > 1e-9).map(|w| (w[0], w[1])).collect()
}

/// Straight pieces, each listed in the cells it runs through, for the nearest one to a point.
#[derive(Default)]
pub(super) struct Pieces {
    pub(super) pieces: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>,
    pub(super) cell: f64,
    pub(super) cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
}

impl Pieces {
    pub(super) fn new(pieces: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>, cell: f64) -> Self {
        let mut cells: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
        if cell.is_nan() || cell <= 0.0 {
            return Pieces::default();
        }
        let key = |p: cadaddy_geom::Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
        for (i, (a, b)) in pieces.iter().enumerate() {
            let n = ((a.dist(*b) / (0.5 * cell)).ceil() as usize).clamp(1, 10_000);
            let mut last = None;
            for j in 0..=n {
                let c = key(*a + (*b - *a) * (j as f64 / n as f64));
                if last != Some(c) {
                    let v = cells.entry(c).or_default();
                    if v.last() != Some(&i) {
                        v.push(i);
                    }
                    last = Some(c);
                }
            }
        }
        Pieces { pieces, cell, cells }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The piece nearest `q` within `reach`: how far `q` lies across it (signed, along `normal`)
    /// and that normal; a piece's end nearest: the way from that end to `q`.
    pub(super) fn nearest(&self, q: cadaddy_geom::Vec2, reach: f64) -> Option<(f64, cadaddy_geom::Vec2)> {
        if self.cell <= 0.0 || !q.is_finite() {
            return None;
        }
        let c = self.cell;
        let (x0, y0, x1, y1) = (
            ((q.x - reach) / c).floor() as i64,
            ((q.y - reach) / c).floor() as i64,
            ((q.x + reach) / c).floor() as i64,
            ((q.y + reach) / c).floor() as i64,
        );
        if (x1 - x0 + 1) * (y1 - y0 + 1) > 64 {
            return None;
        }
        let mut best: Option<(f64, f64, cadaddy_geom::Vec2)> = None;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &i in self.cells.get(&(x, y)).into_iter().flatten() {
                    let Some((a, b)) = self.pieces.get(i).copied() else { continue };
                    let ab = b - a;
                    let t = ((q - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0);
                    let foot = a + ab * t;
                    let dist = q.dist(foot);
                    if dist > reach || best.as_ref().is_some_and(|b| b.0 <= dist) {
                        continue;
                    }
                    let len = ab.len();
                    let normal = if t > 0.0 && t < 1.0 || dist <= 1e-12 {
                        cadaddy_geom::Vec2::new(-ab.y / len, ab.x / len)
                    } else {
                        (q - foot) * (1.0 / dist)
                    };
                    best = Some((dist, (q - foot).dot(normal), normal));
                }
            }
        }
        best.map(|(_, across, n)| (across, n))
    }
}

impl FloorLines {
    /// The samples (every `step`) of the plan objects of `d` whose middles lie in one of `rooms`
    /// (boxes) grown by `margin`: views are laid on them to the vote's tolerance only.
    pub(super) fn new(d: &cadaddy_doc::Drawing, rooms: &[[f64; 4]], margin: f64, step: f64) -> Self {
        Self::lines(d, rooms, margin, step, false)
    }

    /// [`Self::new`] with the lines' straight pieces too, so views are laid on them to a fraction
    /// of an inch ([`refine_fit`]): for the views drawn on the floor plan's own background (a
    /// trade's typical-room plans, whose devices, runs and units are stamped by the laying). An
    /// enlarged architectural plan or a ceiling plan draws a room's walls otherwise than the floor
    /// plan (their layers, furring, soffits), so its closest laying can land a wall face over
    /// (Q6834's hotel measurements: the unit plans' and ceiling plans' close layings moved as
    /// many devices off their dimensioned spots as onto them); those keep the vote's laying, and
    /// their own dimension and outline steps.
    pub(super) fn closely(d: &cadaddy_doc::Drawing, rooms: &[[f64; 4]], margin: f64, step: f64) -> Self {
        Self::lines(d, rooms, margin, step, true)
    }

    pub(super) fn lines(d: &cadaddy_doc::Drawing, rooms: &[[f64; 4]], margin: f64, step: f64, closely: bool) -> Self {
        let k_in = super::perceive::units_per_inch(d);
        let cell = 240.0 * k_in;
        let key = |p: cadaddy_geom::Vec2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
        let mut wanted: BTreeSet<(i64, i64)> = BTreeSet::new();
        for r in rooms.iter().take(MAX_STAMPED) {
            let (a, b) = (key(cadaddy_geom::Vec2::new(r[0] - margin, r[1] - margin)), key(cadaddy_geom::Vec2::new(r[2] + margin, r[3] + margin)));
            if (b.0 - a.0 + 1) * (b.1 - a.1 + 1) > 400 {
                continue;
            }
            for x in a.0..=b.0 {
                for y in a.1..=b.1 {
                    wanted.insert((x, y));
                }
            }
        }
        let mut cells: std::collections::HashMap<(i64, i64), Vec<cadaddy_geom::Vec2>> = std::collections::HashMap::new();
        let mut pieces = Pieces::default();
        if !wanted.is_empty() {
            let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
                super::bspec::plan_objects(d).into_iter().filter(|e| super::bspec::centre(d, e).is_some_and(|c| wanted.contains(&key(c)))).collect();
            for p in super::grids::line_samples(&ents, step) {
                cells.entry(key(p)).or_default().push(p);
            }
            if closely {
                pieces = Pieces::new(straight_pieces(&ents), PIECE_CELL_IN * k_in);
            }
        }
        FloorLines { cell, cells, pieces, k_in }
    }

    pub(super) fn in_box(&self, r: [f64; 4]) -> Vec<cadaddy_geom::Vec2> {
        let (x0, y0, x1, y1) = (
            (r[0] / self.cell).floor() as i64,
            (r[1] / self.cell).floor() as i64,
            (r[2] / self.cell).floor() as i64,
            (r[3] / self.cell).floor() as i64,
        );
        if (x1 - x0 + 1) * (y1 - y0 + 1) > 400 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(v) = self.cells.get(&(x, y)) {
                    out.extend(v.iter().filter(|p| p.x >= r[0] && p.x <= r[2] && p.y >= r[1] && p.y <= r[3]));
                }
            }
        }
        out
    }
}

/// How far (inches) a view's linework is pulled onto the floor's in each round of [`refine_fit`]:
/// a coarse fit is a tolerance apart (half of six inches), then closer.
pub(super) const REFINE_REACH_IN: [f64; 6] = [4.0, 3.0, 2.0, 1.5, 1.0, 1.0];
/// A view's sample this close (inches) to the floor's lines after [`refine_fit`] lies on them.
pub(super) const REFINE_ON_IN: f64 = 1.0;
/// A refined fit's residual is measured on the samples this close (inches) to the floor's lines.
pub(super) const REFINE_RESIDUAL_IN: f64 = 3.0;

/// How well a view's refined laying ([`refine_fit`]) lies on the floor's lines: the residual (the
/// median distance of its samples from the floor's lines, of those within
/// [`REFINE_RESIDUAL_IN`]; inches), and how many of its samples (`of`) lie within
/// [`REFINE_ON_IN`] of them (`on`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FitQuality {
    pub(super) residual_in: f64,
    pub(super) on: usize,
    pub(super) of: usize,
}

/// A view's laying ([`rigid_room_fit`]'s, a tolerance apart) moved onto the floor's lines to a
/// fraction of an inch: each of the view's samples (`view_pts`) is pulled to the floor's nearest
/// straight piece within reach, across it only (a sample on a wall says how far across the wall,
/// nothing along it), and the shift closing those gaps best (least squares) is taken, a few
/// rounds with the reach narrowing ([`REFINE_REACH_IN`]); a way no piece runs across keeps the
/// laying's own. With how well it then lies ([`FitQuality`]). The laying as it was when the floor
/// keeps no pieces near it.
pub(super) fn refine_fit(fit: RoomFit, view_pts: &[cadaddy_geom::Vec2], floor: &FloorLines) -> (RoomFit, Option<FitQuality>) {
    let k_in = floor.k_in;
    if !fit.rigid || floor.pieces.is_empty() || k_in.is_nan() || k_in <= 0.0 || view_pts.is_empty() {
        return (fit, None);
    }
    let stride = (view_pts.len() / MAX_FIT_SAMPLES).max(1);
    let few: Vec<cadaddy_geom::Vec2> = view_pts.iter().step_by(stride).map(|p| turn_vec(*p - fit.from, fit.k)).collect();
    let mut to = fit.to;
    for reach in REFINE_REACH_IN.map(|r| r * k_in) {
        // Σ n nᵀ and Σ n·gap over the pulled samples.
        let (mut axx, mut axy, mut ayy, mut bx, mut by) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for t in &few {
            let Some((gap, n)) = floor.pieces.nearest(to + *t, reach) else { continue };
            axx += n.x * n.x;
            axy += n.x * n.y;
            ayy += n.y * n.y;
            bx -= n.x * gap;
            by -= n.y * gap;
        }
        // The shift along the ways the pieces run across (an eigen-direction the pieces barely
        // cross is left as it was).
        let tr = axx + ayy;
        if tr <= 0.0 {
            break;
        }
        let half = 0.5 * (axx - ayy);
        let root = (half * half + axy * axy).sqrt();
        let (l1, l2) = (0.5 * tr + root, 0.5 * tr - root);
        let e1 = if axy.abs() > 1e-12 {
            cadaddy_geom::Vec2::new(l1 - ayy, axy)
        } else if axx >= ayy {
            cadaddy_geom::Vec2::new(1.0, 0.0)
        } else {
            cadaddy_geom::Vec2::new(0.0, 1.0)
        };
        let e1 = e1 * (1.0 / e1.len());
        let e2 = cadaddy_geom::Vec2::new(-e1.y, e1.x);
        let b = cadaddy_geom::Vec2::new(bx, by);
        let mut step = e1 * (b.dot(e1) / l1);
        if l2 > 0.05 * l1 {
            step += e2 * (b.dot(e2) / l2);
        }
        if !step.is_finite() || step.len() > reach {
            break;
        }
        to += step;
        if step.len() < 0.01 * k_in {
            break;
        }
    }
    let mut gaps: Vec<f64> =
        few.iter().filter_map(|t| floor.pieces.nearest(to + *t, REFINE_RESIDUAL_IN * k_in)).map(|(g, _)| g.abs() / k_in).collect();
    if gaps.is_empty() {
        return (fit, None);
    }
    gaps.sort_by(f64::total_cmp);
    let on = gaps.iter().filter(|g| **g <= REFINE_ON_IN).count();
    let residual_in = gaps[gaps.len() / 2];
    let quality = FitQuality { residual_in, on, of: few.len() };
    (RoomFit { to, fine: Some(quality), ..fit }, Some(quality))
}

/// Points binned by `tol` cells, for [`fit_hit`].
pub(super) fn fit_grid(pts: &[cadaddy_geom::Vec2], tol: f64) -> std::collections::HashMap<(i64, i64), Vec<cadaddy_geom::Vec2>> {
    let mut g: std::collections::HashMap<(i64, i64), Vec<cadaddy_geom::Vec2>> = std::collections::HashMap::new();
    for p in pts {
        g.entry(((p.x / tol).floor() as i64, (p.y / tol).floor() as i64)).or_default().push(*p);
    }
    g
}

/// Whether a point of [`fit_grid`]'s lies within `tol` of `p`.
pub(super) fn fit_hit(g: &std::collections::HashMap<(i64, i64), Vec<cadaddy_geom::Vec2>>, p: cadaddy_geom::Vec2, tol: f64) -> bool {
    let (cx, cy) = ((p.x / tol).floor() as i64, (p.y / tol).floor() as i64);
    (-1..=1).any(|dx| (-1..=1).any(|dy| g.get(&(cx + dx, cy + dy)).is_some_and(|v| v.iter().any(|q| q.dist(p) <= tol))))
}

/// The view's linework (`view_pts`, samples of its block `view` every [`FIT_SAMPLE_IN`]) laid on
/// the floor's around a room (`room`, its outline's box) at the printed scale: each of the eight
/// turns, the offsets most samples agree on (to `tol`), each then laid to a fraction of an inch on
/// the floor's lines ([`refine_fit`]). The turn whose lines match best both ways at `tol` wins,
/// laid at its offset whose lines match best both ways at the close match, the view's middle kept
/// over the room: a wall is about as thick as the vote's tolerance, so a view laid one wall face
/// over agrees with the floor at `tol` nearly as well as the true laying, and only the close match
/// tells them apart. Other turns within [`NEAR_TIE_PCT`] of the best are kept in the fit's `ties`
/// (a symmetric room). `None` when too few agree (another scale, or no linework to go by).
pub(super) fn rigid_room_fit(
    view_pts: &[cadaddy_geom::Vec2],
    view: [f64; 4],
    room: [f64; 4],
    floor: &FloorLines,
    margin: f64,
    tol: f64,
) -> Option<(RoomFit, usize)> {
    rigid_room_fit_turns(view_pts, view, room, floor, margin, tol, &[0, 1, 2, 3, 4, 5, 6, 7])
}

/// The spacing (inches) of the samples the callers of [`rigid_room_fit`] take of a view's lines.
pub(super) const FIT_SAMPLE_IN: f64 = 12.0;

/// Two layings of a view whose close-match scores ([`rigid_room_fit`]) are within this share (%)
/// of each other read the same: a symmetric room.
pub(super) const NEAR_TIE_PCT: usize = 5;

/// The layings [`rigid_room_fit_turns`] lays closer: those scoring at least this share (%) of the
/// best at the vote's tolerance.
pub(super) const CLOSE_LOOK_PCT: usize = 80;

/// One laying [`rigid_room_fit_turns`] weighs: the fit (refined), the samples that voted for its
/// offset, its score at the vote's tolerance and at the close match.
pub(super) struct FitCandidate {
    pub(super) fit: RoomFit,
    pub(super) votes: usize,
    pub(super) coarse: usize,
    pub(super) close: usize,
}

/// [`rigid_room_fit`] trying only the turns `turns` (of [`turn_vec`]'s eight).
pub(super) fn rigid_room_fit_turns(
    view_pts: &[cadaddy_geom::Vec2],
    view: [f64; 4],
    room: [f64; 4],
    floor: &FloorLines,
    margin: f64,
    tol: f64,
    turns: &[u8],
) -> Option<(RoomFit, usize)> {
    if view_pts.len() < MIN_FIT_SAMPLES || tol.is_nan() || tol <= 0.0 {
        return None;
    }
    let from = cadaddy_geom::Vec2::new((view[0] + view[2]) / 2.0, (view[1] + view[3]) / 2.0);
    let near = floor.in_box([room[0] - margin, room[1] - margin, room[2] + margin, room[3] + margin]);
    if near.len() < MIN_FIT_SAMPLES {
        return None;
    }
    let stride = (view_pts.len() / MAX_FIT_SAMPLES).max(1);
    let few: Vec<cadaddy_geom::Vec2> = view_pts.iter().step_by(stride).copied().collect();
    // Each turn's likeliest offsets (the most sample/line pairs agreeing), then the turn and
    // offset whose lines match both ways: the view's samples on the floor's lines and the room's
    // own lines explained by the view, each counted once. Pair counts alone can't tell a turn from
    // its mirror when the walls are alike and only the bath and the door differ.
    let floor_grid = fit_grid(&near, tol);
    let inside: Vec<cadaddy_geom::Vec2> =
        near.iter().filter(|f| f.x >= room[0] && f.x <= room[2] && f.y >= room[1] && f.y <= room[3]).copied().take(4 * MAX_FIT_SAMPLES).collect();
    // The view's own straight pieces (its samples in a row), to say how much of the room's lines
    // a close laying explains.
    let k_in = floor.k_in;
    let view_pieces = Pieces::new(sample_pieces(view_pts, (FIT_SAMPLE_IN + 0.5) * k_in), PIECE_CELL_IN * k_in);
    let close = REFINE_ON_IN * k_in;
    // Each turn's likeliest offsets with their scores at the vote's tolerance first; only those
    // near the best of them are laid closer (a laying a wall face off scores about as well there,
    // a wrong turn far worse).
    let mut coarse_cands: Vec<(u8, cadaddy_geom::Vec2, usize, usize)> = Vec::new();
    for &k in turns.iter().filter(|k| **k < 8) {
        let turned: Vec<cadaddy_geom::Vec2> = few.iter().map(|p| turn_vec(*p - from, k)).collect();
        let mut votes: std::collections::HashMap<(i64, i64), usize> = std::collections::HashMap::new();
        for t in &turned {
            for f in &near {
                let to = *f - *t;
                if to.x < room[0] || to.x > room[2] || to.y < room[1] || to.y > room[3] {
                    continue;
                }
                *votes.entry(((to.x / tol).round() as i64, (to.y / tol).round() as i64)).or_default() += 1;
            }
        }
        // Its best few offsets (ties to the smaller key: a hash map's order differs run to run).
        let mut ranked: Vec<((i64, i64), usize)> = votes.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (o, votes) in ranked.into_iter().take(FIT_OFFSETS_TRIED) {
            // Only an offset enough samples agree on counts (the vote the fit was always accepted
            // by): the two-way scores rank those, they never turn a fit away.
            if votes * 100 < few.len() * MIN_FIT_SHARE_PCT {
                continue;
            }
            let to = cadaddy_geom::Vec2::new(o.0 as f64 * tol, o.1 as f64 * tol);
            let placed: Vec<cadaddy_geom::Vec2> = turned.iter().map(|t| to + *t).collect();
            let on_lines = placed.iter().filter(|p| fit_hit(&floor_grid, **p, tol)).count();
            let placed_grid = fit_grid(&placed, tol);
            let explained = inside.iter().filter(|f| fit_hit(&placed_grid, **f, tol)).count();
            let coarse = on_lines + explained * few.len() / inside.len().max(1);
            coarse_cands.push((k, to, votes, coarse));
        }
    }
    let top = coarse_cands.iter().map(|c| c.3).max()?;
    let mut cands: Vec<FitCandidate> = Vec::new();
    for (k, to, votes, coarse) in coarse_cands.into_iter().filter(|c| c.3 * 100 >= top * CLOSE_LOOK_PCT) {
        let (fit, quality) = refine_fit(RoomFit { k, from, to, rigid: true, fine: None, ties: 0 }, view_pts, floor);
        // The same both ways at the close match: the view's samples on the floor's pieces, and
        // the room's lines on the laid view's pieces.
        let close_score = quality.map_or(0, |q| {
            let explained = inside.iter().filter(|f| view_pieces.nearest(fit.from + unturn_vec(**f - fit.to, k), close).is_some()).count();
            q.on * few.len() / q.of.max(1) + explained * few.len() / inside.len().max(1)
        });
        cands.push(FitCandidate { fit, votes, coarse, close: close_score });
    }
    // The turn the vote's tolerance ranks best (the two-way score that always chose it: the
    // close match can prefer a mirror whose walls happen to land on more lines, Q6834), laid at
    // that turn's best close match; another turn within NEAR_TIE_PCT of it is a tie.
    let turn_score = |k: u8| cands.iter().filter(|c| c.fit.k == k).map(|c| c.coarse).max().unwrap_or(0);
    // (Equal scores: the first tried, as the vote always took it.)
    let best_turn =
        cands.iter().enumerate().max_by(|(i, a), (j, b)| a.coarse.cmp(&b.coarse).then_with(|| a.close.cmp(&b.close)).then_with(|| j.cmp(i)))?.1.fit.k;
    let best = cands
        .iter()
        .enumerate()
        .filter(|(_, c)| c.fit.k == best_turn)
        .max_by(|(i, a), (j, b)| a.close.cmp(&b.close).then_with(|| a.coarse.cmp(&b.coarse)).then_with(|| j.cmp(i)))?
        .1;
    let top = turn_score(best_turn);
    let ties = (0..8u8).filter(|k| *k != best_turn && turn_score(*k) * 100 >= top * (100 - NEAR_TIE_PCT)).fold(0u8, |m, k| m | (1 << k));
    Some((RoomFit { ties, ..best.fit }, best.votes))
}

/// [`rigid_room_fit`]'s offset set by the room's own outline (`outline`: its walls' inner faces,
/// which the view draws too) within `tol` of the fit's, to `fine`: each piece of the outline says
/// the offset across it (a wall running up tells how far across, one running across how far up),
/// the view's samples voting. The floor's other lines (furniture, the neighbours' walls) can pull
/// the fit a wall's width or more off; the outline can't. The fit as it was when the outline says
/// nothing.
pub(super) fn outline_fit(fit: RoomFit, view_pts: &[cadaddy_geom::Vec2], outline: &[cadaddy_geom::Vec2], tol: f64, fine: f64) -> RoomFit {
    if !fit.rigid || outline.len() < 3 || fine.is_nan() || fine <= 0.0 || tol.is_nan() || tol <= 0.0 {
        return fit;
    }
    // The outline's samples every `fine * 12`, each with what it tells: across (x) or up (y).
    let step = fine * 12.0;
    let mut room: Vec<(cadaddy_geom::Vec2, bool)> = Vec::new();
    for (a, b) in outline.iter().zip(outline.iter().cycle().skip(1)).take(MAX_OUTLINE_EDGES) {
        let d = *b - *a;
        let len = d.len();
        if !len.is_finite() || len <= 1e-9 {
            continue;
        }
        let across = d.x.abs() < d.y.abs();
        let n = ((len / step).ceil() as usize).clamp(1, MAX_EDGE_SAMPLES);
        for i in 0..=n {
            room.push((*a + d * (i as f64 / n as f64), across));
        }
    }
    let stride = (view_pts.len() / MAX_FIT_SAMPLES).max(1);
    let (mut xs, mut ys): (BTreeMap<i64, Vec<f64>>, BTreeMap<i64, Vec<f64>>) = (BTreeMap::new(), BTreeMap::new());
    for p in view_pts.iter().step_by(stride) {
        let t = turn_vec(*p - fit.from, fit.k);
        for (r, across) in &room {
            let o = *r - t;
            if (o.x - fit.to.x).abs() > tol || (o.y - fit.to.y).abs() > tol {
                continue;
            }
            if *across {
                xs.entry((o.x / fine).round() as i64).or_default().push(o.x);
            } else {
                ys.entry((o.y / fine).round() as i64).or_default().push(o.y);
            }
        }
    }
    let peak = |m: &BTreeMap<i64, Vec<f64>>| {
        let (k, _) = m.iter().max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| b.0.cmp(a.0)))?;
        let near: Vec<f64> = m.range(k - 1..=k + 1).flat_map(|(_, v)| v.iter().copied()).collect();
        (!near.is_empty()).then(|| near.iter().sum::<f64>() / near.len() as f64)
    };
    match (peak(&xs), peak(&ys)) {
        (Some(x), Some(y)) => RoomFit { to: cadaddy_geom::Vec2::new(x, y), ..fit },
        _ => fit,
    }
}

/// A room outline's edges an [`outline_fit`] looks at, and samples of one edge, at most.
pub(super) const MAX_OUTLINE_EDGES: usize = 2_000;
pub(super) const MAX_EDGE_SAMPLES: usize = 2_000;

/// A one-room plan's room where the rooms stage's trace of it leaked: the plan draws the whole
/// room, so a traced outline larger than the view's drawn unit (`unit`, either way round) is no
/// outline of that room (a trace that ran out under a tag's box into the rooms beside it). The
/// view is laid instead round the room's own tag (`tag`: only a laying whose unit holds it), and
/// the room is the view's unit laid there. `None` when the trace fits the view, or no
/// fit round the tag holds the tag.
#[allow(clippy::too_many_arguments)]
pub(super) fn one_room_round_its_tag(
    d: &cadaddy_doc::Drawing,
    lines: &[cadaddy_geom::Vec2],
    view: [f64; 4],
    unit: [f64; 4],
    traced: [f64; 4],
    tag: cadaddy_geom::Vec2,
    margin: f64,
    tol: f64,
) -> Option<(RoomFit, Vec<cadaddy_geom::Vec2>)> {
    let (uw, uh) = (unit[2] - unit[0], unit[3] - unit[1]);
    let (tw, th) = (traced[2] - traced[0], traced[3] - traced[1]);
    let fits = |w: f64, h: f64| tw <= w + margin && th <= h + margin;
    if !(uw > 0.0 && uh > 0.0 && tag.is_finite()) || fits(uw, uh) || fits(uh, uw) {
        return None;
    }
    // Only a laying whose unit holds the tag: each turn's offsets doing so are a box (the tag less
    // the unit's corners turned), small enough to try every offset in it: by the view's samples
    // on the floor's lines, then each turn's likeliest few both ways (the floor's lines inside
    // the laid unit explained by the view, to tell a turn from its mirror). The votes of the
    // wider fit can't be used: the neighbours' long walls outvote the room's own.
    let from = cadaddy_geom::Vec2::new((view[0] + view[2]) / 2.0, (view[1] + view[3]) / 2.0);
    let corners = [[unit[0], unit[1]], [unit[2], unit[1]], [unit[2], unit[3]], [unit[0], unit[3]]].map(|c| cadaddy_geom::Vec2::new(c[0], c[1]));
    let reach = uw.hypot(uh);
    let search = [tag.x - reach - margin, tag.y - reach - margin, tag.x + reach + margin, tag.y + reach + margin];
    let floor = FloorLines::new(d, &[search], 0.0, 2.0 * tol);
    let near = floor.in_box(search);
    if lines.len() < MIN_FIT_SAMPLES || near.len() < MIN_FIT_SAMPLES || tol.is_nan() || tol <= 0.0 {
        return None;
    }
    let few: Vec<cadaddy_geom::Vec2> = lines.iter().step_by((lines.len() / MAX_FIT_SAMPLES).max(1)).copied().collect();
    let floor_grid = fit_grid(&near, tol);
    let mut best: Option<(usize, RoomFit, Vec<cadaddy_geom::Vec2>)> = None;
    // The plan of one room draws that room, never its mirror image (a typical room's plan is laid
    // into its mirrored units too; a numbered room's has no mirrored twin).
    for k in 0..4u8 {
        let laid = |to: cadaddy_geom::Vec2| corners.map(|c| to + turn_vec(c - from, k));
        let holds =
            laid(cadaddy_geom::Vec2::new(0.0, 0.0)).iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
                [b[0].min(tag.x - q.x), b[1].min(tag.y - q.y), b[2].max(tag.x - q.x), b[3].max(tag.y - q.y)]
            });
        let turned: Vec<cadaddy_geom::Vec2> = few.iter().map(|p| turn_vec(*p - from, k)).collect();
        let (nx, ny) = (((holds[2] - holds[0]) / tol).floor() as i64, ((holds[3] - holds[1]) / tol).floor() as i64);
        let mut ranked: Vec<(usize, cadaddy_geom::Vec2)> = (0..=nx)
            .flat_map(|i| (0..=ny).map(move |j| cadaddy_geom::Vec2::new(holds[0] + i as f64 * tol, holds[1] + j as f64 * tol)))
            .map(|to| (turned.iter().filter(|t| fit_hit(&floor_grid, to + **t, tol)).count(), to))
            .collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.x.total_cmp(&b.1.x)).then_with(|| a.1.y.total_cmp(&b.1.y)));
        for (on_lines, to) in ranked.into_iter().take(FIT_OFFSETS_TRIED) {
            let outline = laid(to).to_vec();
            let inside: Vec<cadaddy_geom::Vec2> = near.iter().filter(|f| cadaddy_geom::point_in_polygon(&outline, **f)).copied().collect();
            let placed = fit_grid(&turned.iter().map(|t| to + *t).collect::<Vec<_>>(), tol);
            let explained = inside.iter().filter(|f| fit_hit(&placed, **f, tol)).count();
            let score = on_lines + explained * few.len() / inside.len().max(1);
            if on_lines * 100 >= few.len() * MIN_FIT_SHARE_PCT && best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, RoomFit { k, from, to, rigid: true, fine: None, ties: 0 }, outline));
            }
        }
    }
    let (_, fit, outline) = best?;
    cadaddy_geom::point_in_polygon(&outline, tag).then_some((fit, outline))
}

/// Where the rooms stage read a room's tag (its `at`): by its level and number (its name when it
/// has none).
pub(super) fn job_room_tag(job: &GuidedJob, level: &str, number: &str, name: &str) -> Option<cadaddy_geom::Vec2> {
    let rooms = job.stage(StageName::Rooms).and_then(|st| st.result.as_ref()).and_then(|r| r.get("rooms")).and_then(Value::as_array)?;
    rooms
        .iter()
        .find(|r| {
            let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim();
            s("level") == level.trim()
                && if number.trim().is_empty() {
                    s("name").eq_ignore_ascii_case(name.trim())
                } else {
                    s("number").eq_ignore_ascii_case(number.trim())
                }
        })
        .and_then(|r| r.get("at"))
        .and_then(|a| Some(cadaddy_geom::Vec2::new(a.get(0)?.as_f64()?, a.get(1)?.as_f64()?)))
}

/// The offsets each turn of a view is tried at (its most agreed-on), for the two-way match.
pub(super) const FIT_OFFSETS_TRIED: usize = 3;

/// [`rigid_room_fit`]'s offset made finer (it is voted a tolerance apart): across and up apart,
/// the offset most pairs of the view's samples and the floor's agree on within `tol` of the
/// fit's, to `fine` (a wall across the view tells its offset up, one up it across).
pub(super) fn finer_fit(
    fit: RoomFit,
    view_pts: &[cadaddy_geom::Vec2],
    room: [f64; 4],
    floor: &FloorLines,
    margin: f64,
    tol: f64,
    fine: f64,
) -> RoomFit {
    if !fit.rigid || fine.is_nan() || fine <= 0.0 || tol.is_nan() || tol <= 0.0 {
        return fit;
    }
    let near = floor.in_box([room[0] - margin, room[1] - margin, room[2] + margin, room[3] + margin]);
    let stride = (view_pts.len() / MAX_FIT_SAMPLES).max(1);
    let (mut xs, mut ys): (BTreeMap<i64, Vec<f64>>, BTreeMap<i64, Vec<f64>>) = (BTreeMap::new(), BTreeMap::new());
    for p in view_pts.iter().step_by(stride) {
        let t = turn_vec(*p - fit.from, fit.k);
        for f in &near {
            let o = *f - t;
            if (o.x - fit.to.x).abs() <= tol && (o.y - fit.to.y).abs() <= tol {
                xs.entry((o.x / fine).round() as i64).or_default().push(o.x);
                ys.entry((o.y / fine).round() as i64).or_default().push(o.y);
            }
        }
    }
    // The cell of the most votes (ties to the smaller key), then the mean of the offsets in it and
    // its two neighbours; none: the fit as it was.
    let peak = |m: &BTreeMap<i64, Vec<f64>>| {
        let (k, _) = m.iter().max_by(|a, b| a.1.len().cmp(&b.1.len()).then_with(|| b.0.cmp(a.0)))?;
        let near: Vec<f64> = m.range(k - 1..=k + 1).flat_map(|(_, v)| v.iter().copied()).collect();
        (!near.is_empty()).then(|| near.iter().sum::<f64>() / near.len() as f64)
    };
    match (peak(&xs), peak(&ys)) {
        (Some(x), Some(y)) => RoomFit { to: cadaddy_geom::Vec2::new(x, y), ..fit },
        _ => fit,
    }
}

/// How far round a room its floor's linework is looked at to lay a typical view in it, feet.
pub(super) const ROOM_FIT_MARGIN_FT: f64 = 3.0;

/// A typical view's samples looked at for its fit into a room, at most; at least this many on each
/// side; and the share of them (%) that must land on the floor's lines.
pub(super) const MAX_FIT_SAMPLES: usize = 600;
pub(super) const MIN_FIT_SAMPLES: usize = 20;
pub(super) const MIN_FIT_SHARE_PCT: usize = 35;

/// How far round a room its floor plan's door swings are looked for, feet (a door's hinge is on
/// its wall; a neighbour's entry beside it is no further than that wall).
pub(super) const ROOM_SWING_FT: f64 = 1.0;

/// A typical room's device this close to the room's outline (feet) is on its wall.
pub(super) const ROOM_WALL_FT: f64 = 1.5;

/// Where a symbol's block reference is inserted (None: not a block reference).
pub(super) fn symbol_insert(d: &cadaddy_doc::Drawing, h: cadaddy_doc::Handle) -> Option<cadaddy_geom::Vec2> {
    match d.model.get(h).map(|e| &e.kind) {
        Some(cadaddy_doc::EntityKind::Insert(ins)) => Some(ins.insert.xy()),
        _ => None,
    }
}

/// Whether a read "receptacle" is a circuit or panel name in a keynote's box (its number drawn in
/// it): its symbol block is a plain box ([`plain_box`]; `shapes` caches each block's answer).
pub(super) fn keynote_receptacle(d: &cadaddy_doc::Drawing, dv: &super::readers::ReadDevice, shapes: &mut BTreeMap<String, bool>) -> bool {
    if dv.kind != "receptacle" {
        return false;
    }
    let Some(cadaddy_doc::EntityKind::Insert(ins)) = cadaddy_doc::Handle::parse_hex(&dv.handle).and_then(|h| d.model.get(h)).map(|e| &e.kind) else {
        return false;
    };
    *shapes.entry(ins.block.clone()).or_insert_with(|| symbol_shape(d, &ins.block).is_some_and(|sh| plain_box(&sh)))
}

/// The door swings' hinges of a drawing's model space (`k` units per inch), for turning the
/// typical-room views into their rooms.
pub(super) fn plan_hinges(d: &cadaddy_doc::Drawing) -> Vec<cadaddy_geom::Vec2> {
    let k = super::perceive::units_per_inch(d);
    let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> =
        d.model.iter().filter(|e| matches!(e.kind, cadaddy_doc::EntityKind::Arc(_) | cadaddy_doc::EntityKind::LwPolyline(_))).collect();
    super::wallgen::swing_hinges(&ents, k)
}

/// The hinges among `all` inside `r` (`[x0, y0, x1, y1]`) grown by `m`.
pub(super) fn hinges_in(all: &[cadaddy_geom::Vec2], r: [f64; 4], m: f64) -> Vec<cadaddy_geom::Vec2> {
    all.iter().filter(|h| h.x >= r[0] - m && h.x <= r[2] + m && h.y >= r[1] - m && h.y <= r[3] + m).copied().collect()
}

/// How the placer put each sheet onto its level's plan (or why not): one entry per sheet and level.
pub(super) type PlacerLog = std::sync::Arc<std::sync::Mutex<Vec<Value>>>;

/// Sheets the placer's log lists at most.
pub(super) const MAX_PLACER_LOG: usize = 1_000;

pub(super) fn log_sheet(log: &PlacerLog, entry: Value) {
    if let Ok(mut l) = log.lock()
        && l.len() < MAX_PLACER_LOG
    {
        l.push(entry);
    }
}

/// Where a sheet point goes on its level's architectural plan (architecture is the rule), by the
/// first that holds: its view's grid intersections; the sheet's registration by shared door and
/// room numbers; the frame of a same-size architectural sheet, when the sheet's linework lies on
/// the plan's (a sheet of another building in the same title block doesn't); its view's
/// screened background laid over the floor plan (a fire alarm or low-voltage plan); the sheet's
/// own linework fitted onto the plan's ([`super::sheetreg`]). `None` when none holds, or the
/// point would land off the level's plan, or the level has no plan to land on.
/// `reference`: the discipline whose plans are the levels' (architecture, else the trade whose
/// plans the floors were taken from, Q6284). The log says how each sheet was placed.
/// `room_types`: the job's room types ([`room_types`]), whose typical-room views are no part of a
/// floor (Q6159): never fitted onto one as a view of their own (Q6640).
pub(super) fn arch_placer(
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)],
    enlarged: Vec<EnlargedFit>,
    plan_units: &[(String, f64)],
    reference: &str,
    sheet_views: &SheetViews,
    room_types: RoomTypes,
) -> (impl Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> + use<>, PlacerLog) {
    let log: PlacerLog = Default::default();
    let arch_ref = reference.eq_ignore_ascii_case("A");
    let reference_d = reference.to_string();
    let is_ref = move |b: &super::identity::SheetBox| b.discipline.eq_ignore_ascii_case(&reference_d);
    let sheets = super::identity::sheets_of(Some(sp));
    let sheet_rects: Vec<(String, [f64; 4])> = sheets.iter().map(|b| (cadaddy_mepfix::printlinks::norm_sheet(&b.number), b.rect)).collect();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let clock = web_time::Instant::now();
    let lap = |what: &str| progress_line(&format!("  placer: {what} at {:.1} s", clock.elapsed().as_secs_f64()));
    // Each level's plan (the region its floor was taken from).
    let level_key0 = |l: &str| {
        format!("{}{}", l.chars().filter(char::is_ascii_digit).collect::<String>(), {
            let u = l.trim().to_ascii_uppercase();
            u.contains("ROOF") || u == "R"
        })
    };
    let plans: Vec<(String, [f64; 4])> = sp
        .levels
        .iter()
        .filter_map(|l| Some((level_key0(&l.name), l.region.filter(|r| r.iter().all(|v| v.is_finite() && v.abs() <= 1.0e8))?)))
        .collect();
    // The levels the building has with no plan to land on (named by a device or a note only).
    let planless: BTreeSet<String> = sp.levels.iter().map(|l| level_key0(&l.name)).filter(|k| !plans.iter().any(|(p, _)| p == k)).collect();
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
    let mid = |r: &[f64; 4]| [0.5 * (r[0] + r[2]), 0.5 * (r[1] + r[3])];
    // A sheet holding its level's plan region is that level's plan.
    let level_plan = |level: &str, rect: &[f64; 4]| plans.iter().any(|(k, r)| *k == level_key0(level) && inside(rect, mid(r)));
    // A level's reference is the sheet its floor was taken from, then its plans' sheet with the
    // most tags (a code sheet's room numbers make it no reference).
    let reg = super::identity::register_onto(d, &sheets, upf, reference, &|t| level_plan(&t.level, &t.rect));
    lap("sheets registered by tags");
    // Each sheet's fit by its tags, and whether it places the sheet (the report says which fits
    // the build left to the sheet's grids, background or frame).
    for t in reg.transforms.iter().filter(|t| t.registered && t.method != "reference").take(MAX_SHEETS_REPORTED) {
        let (scale, turn) = (t.transform.scale(), t.transform.rotation_deg());
        let why_not = tag_fit_why_not(t.matched, scale, turn);
        progress_line(&format!(
            "  placer: {} on {} by {} tags: scale {scale:.3}, turned {turn:.2} deg: {}",
            t.sheet,
            t.level,
            t.matched,
            why_not.map_or_else(|| "used".to_string(), |w| format!("not used ({w})"))
        ));
        log_sheet(
            &log,
            json!({"sheet": t.sheet, "level": t.level, "onto": t.reference, "method": t.method, "matched": t.matched,
                "transform": {"a": t.transform.a, "b": t.transform.b, "tx": t.transform.tx, "ty": t.transform.ty},
                "scale": scale, "turn_deg": turn, "residual_units": t.residual, "used": why_not.is_none(), "why_not": why_not}),
        );
    }
    // The other sheets: their grid intersections, for views no tag fit reaches. With another
    // trade's plans for the floors, that trade's other sheets (its enlarged plans) are others too.
    let others: Vec<[f64; 4]> = sheets.iter().filter(|b| !is_ref(b) || (!arch_ref && !level_plan(&b.level, &b.rect))).map(|b| b.rect).collect();
    let level_key = |l: &str| {
        format!("{}{}", l.chars().filter(char::is_ascii_digit).collect::<String>(), {
            let u = l.trim().to_ascii_uppercase();
            u.contains("ROOF") || u == "R"
        })
    };
    // Architecture is the rule: a placed point must land on its level's plan (5% margin).
    let regions = level_plan_regions(sp);
    // Views that aren't plans (an elevation, a section, a riser diagram): what they draw is no plan
    // geometry, and their grid bubbles would place it on the plan all the same.
    // A view's region can take in its neighbour's linework: a point in any plan view's region stays
    // a plan's.
    let views = cadaddy_mepfix::sheet_facts::view_titles(d, &cadaddy_mepfix::sheet_facts::texts(d));
    let plan_word = |t: &str| t.to_ascii_uppercase().contains("PLAN");
    let not_plan_word =
        |t: &str| ["ELEVATION", "SECTION", "DETAIL", "RISER", "DIAGRAM", "SCHEDULE", "ISOMETRIC"].iter().any(|w| t.to_ascii_uppercase().contains(w));
    // A view not titled as something else is a plan ("MECHANICAL - 1ST FLOOR CORE AREA").
    let plan_views: Vec<[f64; 4]> = views.iter().filter(|v| plan_word(&v.title) || !not_plan_word(&v.title)).filter_map(|v| v.region).collect();
    let not_plan: Vec<[f64; 4]> = views.iter().filter(|v| !plan_word(&v.title) && not_plan_word(&v.title)).filter_map(|v| v.region).collect();
    lap(&format!("views read ({} plans, {} not plans)", plan_views.len(), not_plan.len()));
    // Each view's own grids (a sheet of enlarged views shows the same grids in each), its views
    // read off its sheet alone: over the whole job's drawing a cell of the view finder's grid is a
    // good part of a sheet, and a sheet's views run together.
    // And the views the job gave a level (a sheet's view of one floor), which the titles may miss.
    let view_rects: Vec<(String, [f64; 4])> =
        sp.sheets.iter().filter_map(|l| Some((level_key(l.level.as_deref()?), l.view.as_ref()?.rect))).collect();
    // Every sheet whose views the placer reads (the other sheets, each level's plan sheet), read
    // in one walk of the model, and none read again that the build's placers read before (Q6442).
    let mut wanted = others.clone();
    wanted.extend(plans.iter().filter_map(|(_, r)| sheets.iter().find(|b| inside(&b.rect, mid(r))).map(|b| b.rect)));
    drop(sheet_views.of(d, &wanted));
    lap("sheets' views read");
    let mut grid_views = sheet_plan_views(sheet_views, d, &others);
    grid_views.extend(view_rects.iter().map(|(_, r)| *r));
    let grid = std::sync::Arc::new(super::grids::GridPlacer::new(d, upf, &plans, &others, &grid_views));
    // A view's own grid lines place its points on a sheet placed view by view too (Q6887).
    let grid_v = grid.clone();
    lap("grid intersections read");
    progress_line(&format!("  grid intersections: {}", grid.summary()));
    // Each sheet's linework, its border and title block left out, and each level's plan's: to
    // check a placement by the frame and to fit a sheet nothing else places (Q6284).
    let k_in0 = super::perceive::units_per_inch(d);
    let lines = std::sync::Arc::new(super::sheetreg::SheetLines::new(d, &sheets.iter().map(|b| b.rect).collect::<Vec<_>>(), k_in0));
    // A level's plan linework leaves out what its sheet's other views draw (an elevation or a
    // detail beside the plan, Q6396: a trade's roof plan fitted onto the roof sheet's elevation
    // of a screen wall), each sheet's views read off it alone. A point in a plan view stays.
    // Each level's plan sheet's own views, read once (its plan views and its other views).
    let plan_sheet_views: Vec<(String, usize, [f64; 4], Vec<([f64; 4], String)>, Vec<[f64; 4]>)> = plans
        .iter()
        .filter_map(|(k, r)| {
            let i = sheets.iter().position(|b| inside(&b.rect, mid(r)))?;
            let (plan_v, other_v) = sheets.get(i).map(|b| own_views_titled(sheet_views, d, &b.rect)).unwrap_or_default();
            Some((k.clone(), i, *r, plan_v, other_v))
        })
        .collect();
    // The other plan views of the same floor on a level's plan sheet (Q6641: a reflected ceiling
    // plan printed under the floor plan): each one's middle off the level's plan, and the plan's
    // middle outside it; never a view of another level (one the job gave another level, or one
    // titled as the roof, the foundation or the site: rule data
    // `sheets.other_level_view_title_words`), whose outline lies on the plan all the same. Each is
    // fitted onto the plan beside it by its linework (`beside_fit`).
    let other_level = cadaddy_mepfix::wordrules::words("sheets.other_level_view_title_words");
    // Each trade sheet's titled views (its plan views with their titles, its other views), for
    // fitting a sheet of several plan views view by view (Q6640), and the views the job gave a
    // level.
    let mut trade_views: Vec<TitledViews> =
        sheets.iter().map(|b| if others.contains(&b.rect) { own_views_titled(sheet_views, d, &b.rect) } else { Default::default() }).collect();
    // A titled view is bounded by the sheet's ruled tables (Q6892): the schedules over a plan
    // are views of their own, never the plan's linework. Read on the sheets of titled plan views.
    {
        let titled: Vec<usize> = (0..trade_views.len()).filter(|i| trade_views.get(*i).is_some_and(|t| !t.0.is_empty())).collect();
        let rects: Vec<[f64; 4]> = titled.iter().filter_map(|i| sheets.get(*i).map(|b| b.rect)).collect();
        let mut said: Vec<String> = Vec::new();
        let reach = VIEW_REACH_CELLS * lines.block_cell();
        for (i, (tables, blocks)) in titled.into_iter().zip(sheet_tables(d, &rects)) {
            if let Some(t) = trade_views.get_mut(i) {
                let bounds = bounding_tables(&t.0, &tables);
                let n = bounds.len();
                t.1.extend(bounds);
                let others = t.1.clone();
                grown_views(&mut t.0, &others, &blocks, reach);
                if !tables.is_empty() && said.len() < MAX_SHEETS_REPORTED {
                    let views: Vec<String> = t.0.iter().map(|(r, title)| format!("{title:?} {:?}", r.map(f64::round))).collect();
                    said.push(format!(
                        "{}: {n} of {} tables, views {}",
                        sheets.get(i).map_or("?", |b| b.number.as_str()),
                        tables.len(),
                        views.join(", ")
                    ));
                }
            }
        }
        lap(&format!("trade sheets' tables bounding their views read ({})", if said.is_empty() { "none".to_string() } else { said.join("; ") }));
    }
    let view_rects_v = view_rects.clone();
    // Each view's linework and the plan's, sampled off the drawing itself (every 3"): the sheet's
    // linework for fits leaves out what its frame shares with the other sheets of its size, and a
    // set whose trade sheets print the floor's background in the same spot loses part of the
    // plan's walls with it, while its ceiling plan, drawn on no other sheet, keeps all of its own.
    let beside_views: std::sync::Arc<Vec<BesideViews>> = std::sync::Arc::new(
        plan_sheet_views
            .iter()
            .filter_map(|(k, i, r, plan_v, other_v)| {
                let views: Vec<[f64; 4]> = plan_v
                    .iter()
                    .filter(|(v, title)| {
                        !inside(r, mid(v))
                            && !inside(v, mid(r))
                            && !cadaddy_mepfix::sheet_reader::title_names(title, other_level)
                            && !view_rects.iter().any(|(vk, vr)| vk != k && inside(vr, mid(v)))
                    })
                    .take(MAX_BESIDE_VIEWS)
                    .map(|(v, _)| *v)
                    .collect();
                if views.is_empty() {
                    return None;
                }
                let mut rects = vec![*r];
                rects.extend(views.iter().copied());
                let mut samples = region_samples(d, &rects, 3.0 * k_in0).into_iter();
                let plan: Vec<cadaddy_geom::Vec2> =
                    samples.next().unwrap_or_default().into_iter().filter(|p| !other_v.iter().any(|v| inside(v, [p.x, p.y]))).collect();
                Some(BesideViews { level: k.clone(), sheet: *i, views: views.into_iter().zip(samples).collect(), plan })
            })
            .collect(),
    );
    let targets: std::sync::Arc<Vec<(String, usize, Vec<cadaddy_geom::Vec2>)>> = std::sync::Arc::new(
        plan_sheet_views
            .iter()
            .map(|(k, i, r, plan_v, other_v)| {
                let (i, r) = (*i, r);
                let pts = lines
                    .points(i, Some(r))
                    .into_iter()
                    .filter(|p| {
                        let at = [p.x, p.y];
                        plan_v.iter().any(|(v, _)| inside(v, at)) || !other_v.iter().any(|v| inside(v, at))
                    })
                    .collect();
                (k.clone(), i, pts)
            })
            .collect(),
    );
    drop(plan_sheet_views);
    lap("sheets' linework sampled");
    // Each sheet's plans in drawing units per foot (Q6396), as its import read them (`None`: a
    // sheet of one scale, read at it: the job's units per foot). A sheet whose plans came in at
    // another scale than its level's plan is fitted onto it at the ratio of the two, never one to
    // one, a sheet of one scale too ([`super::sheetreg::scale_ratio`]).
    let plan_upf: std::sync::Arc<Vec<Option<f64>>> =
        std::sync::Arc::new(sheets.iter().map(|b| plan_units.iter().find(|(n, _)| n.eq_ignore_ascii_case(&b.number)).map(|(_, u)| *u)).collect());
    // A level's plan whose units per foot aren't the job's: said, never silent, with the ratio a
    // sheet at the job's scale is fitted onto it at (each fit's line says the one it was tried at).
    for (_, i, _) in targets.iter() {
        if let (Some(Some(u)), Some(b)) = (plan_upf.get(*i), sheets.get(*i))
            && (u / upf - 1.0).abs() > 0.02
        {
            let r = super::sheetreg::scale_ratio(Some(*u), None, upf);
            let how = if (r - 1.0).abs() <= 1e-9 {
                "a ratio outside those tried, so its sheets are fitted onto it one to one".to_string()
            } else {
                format!("a sheet at the job's scale is fitted onto it at {r:.3}, one at another scale at the ratio of the two")
            };
            progress_line(&format!(
                "  placer: {} (level {}'s plan) prints {u:.2} drawing units per foot, the job {upf:.2}: {how}",
                b.number, b.level
            ));
        }
    }
    let target = {
        let targets = targets.clone();
        move |key: &str| targets.iter().find(|(k, _, _)| k == key).map(|(_, _, v)| v.clone()).unwrap_or_default()
    };
    // Each level's plan sheet.
    let plan_sheet = {
        let targets = targets.clone();
        move |key: &str| targets.iter().find(|(k, _, _)| k == key).map(|(_, i, _)| *i)
    };
    // Whether a sheet's frame placement onto its level's plan holds, and whether it holds alone
    // (once per sheet and level, [`FrameCheck`]).
    let frame_checks: std::sync::Mutex<std::collections::HashMap<(usize, String), FrameCheck>> = Default::default();
    let (lines_f, target_f, log_f, planless_f) = (lines.clone(), target.clone(), log.clone(), planless.clone());
    // The parts of the site each sheet's lettering names (BUILDING 2 - UNIT 6).
    let part_texts = cadaddy_mepfix::sheet_facts::texts(d);
    let parts: Vec<BTreeSet<(String, String)>> = sheets.iter().map(|b| super::sheetreg::site_parts(&part_texts, &b.rect)).collect();
    drop(part_texts);
    let parts = std::sync::Arc::new(parts);
    let parts_f = parts.clone();
    let frame_holds =
        move |i: usize, onto_i: usize, number: &str, onto: &str, level: &str, key: &str, m: &cadaddy_mepfix::tagid::Sim| -> FrameCheck {
            let id = (i, key.to_string());
            if let Some(h) = frame_checks.lock().ok().and_then(|c| c.get(&id).copied()) {
                return h;
            }
            // A level with no plan: no frame puts anything on it.
            let planless = planless_f.contains(key);
            // A sheet of another part of the site (its views say so): never on this plan.
            let other = match (parts_f.get(i), parts_f.get(onto_i)) {
                (Some(a), Some(b)) => super::sheetreg::other_parts(a, b),
                _ => None,
            };
            let share = if planless || other.is_some() { None } else { lines_f.frame_share(i, m, &target_f(key)) };
            // Too little linework to tell: the frame, as drawn alike.
            let holds = !planless && other.is_none() && share.is_none_or(|(a, b)| super::sheetreg::frame_holds(a, b));
            // Held alone (Q6908): its lines on the plan's both ways as a sibling's are (Q6801). Else a
            // guess that the two sheets draw the building in the same spot, weighed against the
            // sheet's other placements by how much of its drawing each lands on the building.
            let alone = holds && share.is_some_and(|(a, b)| frame_alone(a, b));
            let why_not = if planless {
                Some("its level has no plan to put it onto".to_string())
            } else if let Some(o) = &other {
                Some(format!("its views name another part of the site: {o}"))
            } else {
                (!holds).then(|| "its linework doesn't lie on the plan's (another part of the site on the same size of sheet)".to_string())
            };
            progress_line(&format!(
                "  placer: {number} on {level} by the frame of {onto}: {}{}",
                match share {
                    None if planless || other.is_some() => String::new(),
                    None => "no linework to check it by, ".to_string(),
                    Some((a, b)) => format!("{:.0}% of its linework on the plan's, {:.0}% of the plan's on its, ", a * 100.0, b * 100.0),
                },
                why_not.as_ref().map_or_else(
                    || if alone {
                        "used".to_string()
                    } else {
                        format!(
                            "used unless another placement of it lands more of its drawing on the building (under {:.0}% both ways)",
                            super::sheetreg::SIBLING_SHARE * 100.0
                        )
                    },
                    |w| format!("not used ({w})")
                )
            ));
            log_sheet(
                &log_f,
                json!({"sheet": number, "level": level, "onto": onto, "method": "frame", "transform": {"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty},
                "linework_on_plan": share.map(|s| s.0), "plan_on_linework": share.map(|s| s.1), "used": holds, "alone": alone, "why_not": why_not}),
            );
            let check = FrameCheck { holds, alone };
            if let Ok(mut c) = frame_checks.lock() {
                c.insert(id, check);
            }
            check
        };
    // A sheet its view's grid lines place is registered by them: said once per sheet and level, so
    // the log names every way a sheet was placed (Q6679: a report of a mark left out tells a sheet
    // with no registration from one whose registration puts the mark off the plan).
    let (log_g, grid_said) = (log.clone(), std::sync::Mutex::new(BTreeSet::<(usize, String)>::new()));
    // The sheet's placement by its grid lines, its tags or its frame; `true` with a frame that
    // doesn't hold alone (Q6908).
    let place = move |p: [f64; 2], level: &str| -> Option<(cadaddy_mepfix::tagid::Sim, bool)> {
        if not_plan.iter().any(|r| inside(r, p)) && !plan_views.iter().any(|r| inside(r, p)) {
            return None;
        }
        let (si, sheet) = sheets.iter().enumerate().find(|(_, b)| inside(&b.rect, p))?;
        let on = |t: &&cadaddy_mepfix::tagid::SheetTransform| t.registered && t.sheet.eq_ignore_ascii_case(&sheet.number);
        let ts: Vec<_> = reg.transforms.iter().filter(on).collect();
        // Another level's fit, but never for a point in this level's own view of a sheet of
        // several levels' plans: that fit is the other view's.
        let own_view = view_rects.iter().any(|(k, r)| *k == level_key(level) && inside(r, p));
        let fit = ts.iter().find(|t| level_key(&t.level) == level_key(level)).or(ts.first().filter(|_| !own_view));
        // The grid lines its own view shows first: a sheet of enlarged plans has views at their
        // own scales, and one fit of the whole sheet by its tags puts at most one of them right.
        if let Some((k, t)) = grid.place(p, &level_key(level)) {
            if grid_said.lock().is_ok_and(|mut g| g.insert((si, level_key(level)))) {
                log_sheet(&log_g, json!({"sheet": sheet.number, "level": level, "method": "grid", "scale": k, "used": true}));
            }
            return Some((cadaddy_mepfix::tagid::Sim::scale_offset(k, t), false));
        }
        // Else the sheet's fit by its tags; one on a few tags or off 1:1 is no fit.
        if let Some(t) = fit.filter(|t| tag_fit_holds(t.matched, t.transform.scale(), t.transform.rotation_deg())) {
            // The fit puts the sheet onto its reference plan, which for a several-level sheet
            // may be another level's: from there onto this level's own plan, by their frames.
            let mut m = t.transform;
            let own = |b: &&super::identity::SheetBox| {
                is_ref(b)
                    && level_key(&b.level) == level_key(level)
                    && reg.transforms.iter().any(|x| x.sheet.eq_ignore_ascii_case(&b.number) && x.method == "reference")
            };
            if let (Some(from), Some(to)) = (sheets.iter().find(|b| b.number.eq_ignore_ascii_case(&t.reference)), sheets.iter().find(own))
                && !from.number.eq_ignore_ascii_case(&to.number)
            {
                m.tx += to.rect[0] - from.rect[0];
                m.ty += to.rect[1] - from.rect[1];
            }
            return Some((m, false));
        }
        // Else the frame: a sheet the size of the level's architectural plan sheet has
        // its plan in the same place on the page.
        let size = |b: &super::identity::SheetBox| [b.rect[2] - b.rect[0], b.rect[3] - b.rect[1]];
        let alike = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() <= 0.01 * b[0] && (a[1] - b[1]).abs() <= 0.01 * b[1];
        let arch = sheets.iter().find(|b| {
            is_ref(b)
                && level_key(&b.level) == level_key(level)
                && alike(size(b), size(sheet))
                && reg.transforms.iter().any(|t| t.sheet.eq_ignore_ascii_case(&b.number) && t.method == "reference")
        })?;
        let m = cadaddy_mepfix::tagid::Sim::scale_offset(1.0, [arch.rect[0] - sheet.rect[0], arch.rect[1] - sheet.rect[1]]);
        // The plan itself, or a sheet whose linework lies on it there.
        let ai = sheets.iter().position(|b| std::ptr::eq(b, arch)).unwrap_or(si);
        if std::ptr::eq(arch, sheet) {
            return Some((m, false));
        }
        let check = frame_holds(si, ai, &sheet.number, &arch.number, level, &level_key(level), &m);
        check.holds.then_some((m, !check.alone))
    };
    // A view with neither grids nor tags: its screened background laid over the floor plan.
    let backgrounds = std::sync::Arc::new(super::grids::Backgrounds::new(d, &others));
    let backgrounds_w = backgrounds.clone();
    lap("backgrounds grouped");
    // Each level's floor plan linework (points every foot), for laying a view's background on it.
    let k_in = super::perceive::units_per_inch(d);
    let plan_lines: Vec<(String, Vec<cadaddy_geom::Vec2>)> = plans
        .iter()
        .map(|(key, r)| {
            let mine: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = super::bspec::plan_objects(d)
                .into_iter()
                .filter(|e| {
                    super::bspec::centre(d, e)
                        .is_some_and(|c| c.x >= r[0].min(r[2]) && c.x <= r[0].max(r[2]) && c.y >= r[1].min(r[3]) && c.y <= r[1].max(r[3]))
                })
                .collect();
            (key.clone(), super::grids::line_samples(&mine, 12.0 * k_in))
        })
        .collect();
    lap("floor plan linework sampled");
    // The level views of sheets that print several levels' plans (each its own level's part of
    // the sheet): their linework, for laying a view onto its level's plan when nothing else does.
    let level_views: Vec<(String, [f64; 4], Vec<cadaddy_geom::Vec2>)> = {
        let views: Vec<(String, [f64; 4])> = sp.sheets.iter().filter_map(|l| Some((level_key(l.level.as_deref()?), l.view.as_ref()?.rect))).collect();
        let mut mine: Vec<Vec<&std::sync::Arc<cadaddy_doc::Entity>>> = vec![Vec::new(); views.len()];
        if !views.is_empty() {
            for e in super::bspec::plan_objects(d) {
                if let Some(c) = super::bspec::centre(d, e)
                    && let Some(i) = views.iter().position(|(_, r)| inside(r, [c.x, c.y]))
                {
                    mine[i].push(e);
                }
            }
        }
        // Its plan: the biggest block of its lines (a legend, notes and the title stand apart).
        views
            .into_iter()
            .zip(mine)
            .map(|((k, r), es)| (k, r, super::grids::largest_block(&super::grids::line_samples(&es, 12.0 * k_in), 48.0 * k_in)))
            .collect()
    };
    lap("level views sampled");
    let view_fits: std::sync::Mutex<std::collections::HashMap<usize, Option<cadaddy_mepfix::tagid::Sim>>> = Default::default();
    // Each level's base point (where the building's origin is on its plan), once the build has
    // registered the storeys (shell corners alone are feet off: a fit moved by them lost devices).
    let bases: Vec<(String, [f64; 2])> =
        sp.levels.iter().filter_map(|l| Some((level_key(&l.name), l.base.filter(|b| b.iter().all(|v| v.is_finite()))?))).collect();
    let plan_lines_v = plan_lines.clone();
    let level_views = std::sync::Arc::new(level_views);
    // A level's view (one of `level_views`) laid on its level's plan by its whole linework; once
    // per view.
    let level_view_fit = {
        let level_views = level_views.clone();
        std::sync::Arc::new(move |i: usize, level: &str| -> Option<cadaddy_mepfix::tagid::Sim> {
            if let Some(f) = view_fits.lock().ok()?.get(&i) {
                return *f;
            }
            let (key, rect, pts) = level_views.get(i)?;
            let tgt = plan_lines_v.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_slice()).unwrap_or(&[]);
            // Sheets are imported at their printed scales: a level's view lies on its plan one to
            // one (another scale is another drawing that happens to share lines with it).
            let fit = super::grids::linework_fit_within(pts, tgt, k_in, 0.97, 1.03).or_else(|| {
                // An enlarged view of a part of the floor (a few guest rooms) lies on its part.
                part_of_plan(pts, tgt).then(|| super::grids::linework_fit_part(pts, tgt, k_in, 0.97, 1.03)).flatten()
            });
            if fit.is_none() {
                progress_line(&format!(
                    "  level view {:?} onto level {level}: no fit ({} view points, {} plan points)",
                    rect.map(f64::round),
                    pts.len(),
                    tgt.len()
                ));
            }
            if let Some((sc, t, score, margin)) = fit {
                progress_line(&format!(
                    "  level view {:?} onto level {level}: scale {sc:.3}, offset {:?}, {:.0}% on the plan, {:.0} points over the next best",
                    rect.map(f64::round),
                    [t.x.round(), t.y.round()],
                    score * 100.0,
                    margin * 100.0
                ));
            }
            // A fit a few percent off one to one is its sampling's error (lengths would shrink with
            // it): one to one. Where, by the fit weighed at one to one (Q6606: scales a percent
            // apart tie, so which won was noise; restoring a window's lines on the plan swapped a
            // two-level sheet's 0.999 and 0.989 and moved both views); else about the view's
            // middle.
            let mid = pts.iter().fold(cadaddy_geom::Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / pts.len().max(1) as f64);
            let got = fit.filter(|f| f.2 >= LEVEL_VIEW_F1 && f.3 >= 0.03).map(|(s, t, score, _)| {
                let (s, t) = if (s - 1.0).abs() < 0.03 {
                    match super::grids::at_printed_scale(pts, tgt, k_in, 1.0, s, t, score) {
                        Some(e) => {
                            progress_line(&format!(
                                "  level view {:?} onto level {level}: weighed at one to one, offset [{:.0}, {:.0}], {:.0}% on the plan",
                                rect.map(f64::round),
                                e.offset.x,
                                e.offset.y,
                                e.score * 100.0
                            ));
                            (1.0, e.offset)
                        }
                        None => (1.0, t + mid * (s - 1.0)),
                    }
                } else {
                    (s, t)
                };
                cadaddy_mepfix::tagid::Sim::scale_offset(s, [t.x, t.y])
            });
            view_fits.lock().ok()?.insert(i, got);
            got
        })
    };
    let fits: std::sync::Mutex<std::collections::HashMap<(i64, i64, String), Option<cadaddy_mepfix::tagid::Sim>>> = Default::default();
    let sheet_fits: std::sync::Mutex<std::collections::HashMap<(usize, String), Option<cadaddy_mepfix::tagid::Sim>>> = Default::default();
    let sheet_names: Vec<String> = super::identity::sheets_of(Some(sp)).into_iter().map(|b| b.number).collect();
    let log_p = log.clone();
    let (parts_c, plan_of) = (parts.clone(), plan_sheet.clone());
    let log_bg = log.clone();
    // The printed scales' ratio of a sheet to its level's plan, for a view's background fit.
    let ratio_bg = {
        let (plan_upf, plan_sheet) = (plan_upf.clone(), plan_sheet.clone());
        move |i: usize, key: &str| {
            super::sheetreg::scale_ratio(plan_sheet(key).and_then(|j| plan_upf.get(j).copied().flatten()), plan_upf.get(i).copied().flatten(), upf)
        }
    };
    // Architecture is the rule, the building's shell first: a placed point lands inside its
    // level's shell (within reach of its walls: a wall pack, a condenser by the wall), else
    // (a level with no shell: the roof) on its level's plan.
    let shells: Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)> = shells.iter().map(|(l, r)| (level_key(l), r.clone())).collect();
    let reach = SHELL_REACH_FT * upf;
    // The levels that have a shell, and a point on its level's plan (Q6679: a registered sheet's
    // point no way puts inside the shell is tried again onto the plan).
    let shelled: BTreeSet<String> = shells.iter().map(|(k, _)| k.clone()).collect();
    let on_plan_at = {
        let regions = regions.clone();
        move |key: &str, q: [f64; 2]| regions.iter().filter(|(k, _)| k == key).any(|(_, r)| inside(r, q))
    };
    let lands_at = std::sync::Arc::new(move |key: &str, q: [f64; 2]| -> bool {
        if let Some((_, rects)) = shells.iter().find(|(k, _)| k == key) {
            return rects.iter().any(|[a, b]| q[0] >= a.x - reach && q[0] <= b.x + reach && q[1] >= a.y - reach && q[1] <= b.y + reach);
        }
        // A level the building has but no plan of (named by its devices only): nothing to land on.
        regions.iter().filter(|(k, _)| k == key).any(|(_, r)| inside(r, q)) || (regions.iter().all(|(k, _)| k != key) && !planless.contains(key))
    });
    // For each view's own fit (Q6640): the levels' plan linework, plan sheets and the sheets'
    // printed scales, as the whole sheet's fit has them.
    let (target_v, plan_sheet_v, plan_upf_v, parts_v) = (target.clone(), plan_sheet.clone(), plan_upf.clone(), parts.clone());
    // A sheet's own linework laid on its level's plan (Q6284: a trade plan whose tags are few or
    // disagree draws the floor plan's walls all the same); once per sheet and level.
    let own_fit = {
        let lines = lines.clone();
        let log_p = log_p.clone();
        let sheet_names = sheet_names.clone();
        move |i: usize, level: &str, key: &str| -> Option<cadaddy_mepfix::tagid::Sim> {
            let id = (i, key.to_string());
            if let Some(f) = sheet_fits.lock().ok()?.get(&id) {
                return *f;
            }
            let tgt = target(key);
            let started = web_time::Instant::now();
            // A sheet of another part of the site than the plan's: never fitted onto it.
            let other = plan_sheet(key).and_then(|j| match (parts.get(i), parts.get(j)) {
                (Some(a), Some(b)) if i != j => super::sheetreg::other_parts(a, b),
                _ => None,
            });
            let ratio = super::sheetreg::scale_ratio(
                plan_sheet(key).and_then(|j| plan_upf.get(j).copied().flatten()),
                plan_upf.get(i).copied().flatten(),
                upf,
            );
            // Why a sheet fits nowhere comes from the same fits (never weighed again to say it).
            let (fit, why) = match other {
                Some(_) => (None, String::new()),
                None => match lines.fit_why(i, &tgt, ratio, &mut super::grids::FitStats::default()) {
                    Ok(f) => (Some(f), String::new()),
                    Err(why) => (None, why),
                },
            };
            let number = sheet_names.get(i).cloned().unwrap_or_default();
            progress_line(&format!(
                "  placer: {number} on {level} by its linework at {ratio:.3} of its plan: {} ({:.1} s)",
                fit.as_ref().map_or_else(
                    || other
                        .as_ref()
                        .map_or_else(|| format!("no fit ({why})"), |o| format!("not fitted (its views name another part of the site: {o})")),
                    |f| format!(
                        "scale {:.3}, offset [{:.0}, {:.0}], {:.0}% on the plan, {:.0} points over the next best{}",
                        f.sim.scale(),
                        f.sim.tx,
                        f.sim.ty,
                        f.score * 100.0,
                        f.margin * 100.0,
                        f.off_scale.map_or_else(String::new, |k| format!(
                            "; drawn {:.1}% {} than its printed scale (placed at the scale it is drawn at)",
                            (k - 1.0).abs() * 100.0,
                            if k < 1.0 { "smaller" } else { "larger" }
                        ))
                    )
                ),
                started.elapsed().as_secs_f64()
            ));
            log_sheet(
                &log_p,
                match &fit {
                    Some(f) => {
                        json!({"sheet": number, "level": level, "method": "linework", "transform": {"a": f.sim.a, "b": f.sim.b, "tx": f.sim.tx, "ty": f.sim.ty},
                        "scale": f.sim.scale(), "ratio": ratio, "score": f.score, "margin": f.margin, "drawn_off_scale": f.off_scale, "used": true})
                    }
                    None => json!({"sheet": number, "level": level, "method": "none", "used": false, "ratio": ratio,
                    "linework": (!why.is_empty()).then_some(&why),
                    "why_not": if tgt.is_empty() {
                        "its level has no plan to put it onto".to_string()
                    } else if let Some(o) = &other {
                        format!("its views name another part of the site than its level's plan ({o}): its elements are left out")
                    } else {
                        "no tags, grid lines, frame or linework put it onto its level's plan: its elements are left out".to_string()
                    }}),
                },
            );
            let got = fit.map(|f| f.sim);
            sheet_fits.lock().ok()?.insert(id, got);
            got
        }
    };
    // Each trade sheet cut into its views ([`sheet_cut`]), once per sheet: for fitting a view on
    // its own, and for what the views' titles say of the levels the sheet draws (Q6887).
    let trade_views = std::sync::Arc::new(trade_views);
    let cut_of = {
        let (lines, trade_views) = (lines.clone(), trade_views.clone());
        let cuts: std::sync::Mutex<std::collections::HashMap<usize, std::sync::Arc<Vec<SheetCut>>>> = Default::default();
        std::sync::Arc::new(move |i: usize| -> std::sync::Arc<Vec<SheetCut>> {
            let Ok(mut c) = cuts.lock() else { return std::sync::Arc::new(trade_views.get(i).map_or_else(Vec::new, |t| sheet_cut(&lines, i, t))) };
            match c.get(&i) {
                Some(v) => std::sync::Arc::clone(v),
                None => {
                    let v = std::sync::Arc::new(trade_views.get(i).map_or_else(Vec::new, |t| sheet_cut(&lines, i, t)));
                    c.insert(i, std::sync::Arc::clone(&v));
                    v
                }
            }
        })
    };
    // What a sheet's view titles say of placing a point of it (`Some`), or the sheet as a whole
    // (`None`: [`ViewLevel::Never`] for a sheet of this level's view beside another level's plan),
    // onto a level (Q6887: a kitchen equipment sheet filed on the mezzanine for its small mezzanine
    // view had its kitchen plan laid on the mezzanine's walls); once per sheet, level and view. A
    // sheet of this level's view beside another level's plan is said once per level.
    let view_level_of = {
        let (cut_of, target, log, names) = (cut_of.clone(), target_v.clone(), log.clone(), sheet_names.clone());
        let memo: std::sync::Mutex<std::collections::HashMap<(usize, String, Option<usize>), ViewLevel>> = Default::default();
        let said: std::sync::Mutex<BTreeSet<(usize, String)>> = Default::default();
        std::sync::Arc::new(move |i: usize, p: Option<[f64; 2]>, level: &str| -> ViewLevel {
            // A sheet of no titled plan view (the architect's own, a sheet of blocks) is free.
            if trade_views.get(i).is_none_or(|t| t.0.is_empty()) {
                return ViewLevel::Free;
            }
            let cut = cut_of(i);
            let at = p.and_then(|p| view_at(&cut, p));
            let id = (i, level.to_string(), at);
            if let Some(v) = memo.lock().ok().and_then(|m| m.get(&id).copied()) {
                return v;
            }
            let (codes, plan) = (level_codes(level), target(&level_key(level)));
            let v = view_level(&cut, at, &codes, &plan);
            if let Ok(mut m) = memo.lock() {
                m.insert(id, v);
            }
            if said.lock().is_ok_and(|mut s| s.insert((i, level.to_string()))) && view_level(&cut, None, &codes, &plan) == ViewLevel::Never {
                let titles = |here: bool| -> Vec<String> {
                    cut.iter().filter(|v| v.plan).filter_map(|v| v.title.clone()).filter(|t| title_levels(t).is_disjoint(&codes) != here).collect()
                };
                let number = names.get(i).cloned().unwrap_or_default();
                progress_line(&format!(
                    "  placer: {number} on {level}: its view {:?} is this level's, beside another level's plan {:?}: only that view's own fit places it onto {level}, nothing else on the sheet",
                    titles(true),
                    titles(false)
                ));
                log_sheet(
                    &log,
                    json!({"sheet": number, "level": level, "method": "views by level", "level_views": titles(true), "other_views": titles(false),
                        "used": true, "why": "a sheet of this level's view beside another level's plan: never registered whole onto this level"}),
                );
            }
            v
        })
    };
    // A sheet its own linework can't place, through another trade's sheet of the level that its
    // own places, when the two lie on each other by their frames: one consultant's sheets draw
    // the same background in the same spot on the page, and a dense plan can leave one of them
    // too close to call.
    // A sheet whose own linework fit lands off the building (Q6801: a lighting plan laid a room's
    // depth off its floor, every device outside the shell) while a sibling's placement lands it:
    // the sibling's. A sibling is placed by its own linework or by its level view's (one
    // consultant's power plan placed by its view, its lighting plan by nothing else).
    let sheet_levels: Vec<String> = super::identity::sheets_of(Some(sp)).into_iter().map(|b| level_key(&b.level)).collect();
    let sheet_boxes: Vec<[f64; 4]> = sheet_rects.iter().map(|(_, r)| *r).collect();
    let chained: std::sync::Mutex<std::collections::HashMap<(usize, String), Option<cadaddy_mepfix::tagid::Sim>>> = Default::default();
    let (lines_c, log_c, names_c, lands_c, level_views_c, level_view_fit_c, view_level_c) =
        (lines.clone(), log_p.clone(), sheet_names.clone(), lands_at.clone(), level_views.clone(), level_view_fit.clone(), view_level_of.clone());
    let fit_of = move |i: usize, level: &str, key: &str| -> Option<cadaddy_mepfix::tagid::Sim> {
        let id = (i, key.to_string());
        if let Some(f) = chained.lock().ok()?.get(&id) {
            return *f;
        }
        let own = own_fit(i, level, key);
        // Another part of the site is left out however alike its sheet is drawn (a unit of the
        // same type draws the same background in the same spot).
        let other = |a: usize, b: usize| matches!((parts_c.get(a), parts_c.get(b)), (Some(x), Some(y)) if a != b && super::sheetreg::other_parts(x, y).is_some());
        if own.is_none() && plan_of(key).is_some_and(|p| other(i, p)) {
            return None;
        }
        // How much of a sheet's linework a placement puts on the building.
        let land = |k: usize, m: &cadaddy_mepfix::tagid::Sim| lines_c.land_share(k, m, &|q| lands_c(key, q));
        let own_land = own.as_ref().and_then(|m| land(i, m));
        // Every placement of each sibling, through it.
        // (Looked for only when the sheet's own fit could give way: one that lands most of its
        // lines stays, and its siblings are not fitted for it.)
        let mut through: Vec<(usize, cadaddy_mepfix::tagid::Sim, f64, f64, f64)> = Vec::new();
        let look = own.is_none() || sibling_lands_better(own_land, 1.0);
        // Never through a sheet of this level's view beside another level's plan (Q6887): its own
        // fit is the whole sheet's, no fit of this level's view.
        for j in (0..names_c.len())
            .filter(|j| {
                look && *j != i
                    && !other(i, *j)
                    && sheet_levels.get(*j).is_some_and(|l| l == key)
                    && view_level_c(*j, None, level) != ViewLevel::Never
            })
            .take(MAX_SIBLING_SHEETS)
        {
            let views = sheet_boxes.get(j).map_or_else(Vec::new, |b| {
                (0..level_views_c.len())
                    .filter(|v| level_views_c.get(*v).is_some_and(|(k, r, _)| k == key && inside(b, mid(r))))
                    .take(MAX_SIBLING_VIEWS)
                    .collect::<Vec<_>>()
            });
            let placements = own_fit(j, level, key).into_iter().chain(views.into_iter().filter_map(|v| level_view_fit_c(v, level)));
            for mj in placements {
                if let Some((m, on, under)) = lines_c.through_sibling(i, j, &mj) {
                    let l = land(i, &m).unwrap_or(0.0);
                    through.push((j, m, on, under, l));
                }
            }
        }
        // The sibling placement that lands the sheet best, of those near it the one drawn most alike.
        let most = through.iter().map(|t| t.4).fold(0.0_f64, f64::max);
        let best = through.into_iter().filter(|t| t.4 >= most - SIBLING_LAND_TIE).max_by(|a, b| a.2.min(a.3).total_cmp(&b.2.min(b.3)));
        let name = |k: usize| names_c.get(k).cloned().unwrap_or_default();
        let got = match (own, best) {
            (Some(m), Some((j, s, on, under, l))) if sibling_lands_better(own_land, l) => {
                let own_pct = own_land.unwrap_or(0.0) * 100.0;
                progress_line(&format!(
                    "  placer: {} on {level} through {}: {:.0}% of its linework on that sheet's, {:.0}% of that sheet's on its, {:.0}% of its linework on the building (its own linework fit {own_pct:.0}%): used",
                    name(i),
                    name(j),
                    on * 100.0,
                    under * 100.0,
                    l * 100.0
                ));
                log_sheet(
                    &log_c,
                    json!({"sheet": name(i), "level": level, "method": "sibling", "onto": name(j), "transform": {"a": s.a, "b": s.b, "tx": s.tx, "ty": s.ty},
                        "linework_on_sheet": on, "sheet_on_linework": under, "on_building": l, "used": true,
                        "own_fit": {"transform": {"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty}, "on_building": own_land, "used": false,
                            "why_not": "its own linework fit lands its lines off the building, where a sibling sheet drawing the same background lands them"}}),
                );
                Some(s)
            }
            (Some(m), _) => Some(m),
            (None, Some((j, s, on, under, l))) => {
                progress_line(&format!(
                    "  placer: {} on {level} through {}: {:.0}% of its linework on that sheet's, {:.0}% of that sheet's on its: used",
                    name(i),
                    name(j),
                    on * 100.0,
                    under * 100.0
                ));
                log_sheet(
                    &log_c,
                    json!({"sheet": name(i), "level": level, "method": "sibling", "onto": name(j), "transform": {"a": s.a, "b": s.b, "tx": s.tx, "ty": s.ty},
                        "linework_on_sheet": on, "sheet_on_linework": under, "on_building": l, "used": true}),
                );
                Some(s)
            }
            (None, None) => None,
        };
        chained.lock().ok()?.insert(id, got);
        got
    };
    // Another plan view of the floor on its level's own plan sheet (Q6641: a reflected ceiling
    // plan under the floor plan): the sheet's frame puts the plan view on itself and leaves the
    // view beside it off the building, and the sheet can't be fitted onto itself. The view's
    // linework (its biggest block: its title and notes stand apart) laid on the plan view's at
    // the sheet's scale, one to one, as a separate sheet of the same floor would be.
    let beside_fit = {
        let (log, names) = (log.clone(), sheet_names.clone());
        let fits: std::sync::Mutex<std::collections::HashMap<(usize, usize), Option<cadaddy_mepfix::tagid::Sim>>> = Default::default();
        move |p: [f64; 2], level: &str| -> Option<cadaddy_mepfix::tagid::Sim> {
            let key = level_key(level);
            let (bi, b) = beside_views.iter().enumerate().find(|(_, b)| b.level == key && b.views.iter().any(|(v, _)| inside(v, p)))?;
            let vi = b.views.iter().position(|(v, _)| inside(v, p))?;
            if let Some(f) = fits.lock().ok()?.get(&(bi, vi)) {
                return *f;
            }
            let (view, pts) = b.views.get(vi)?;
            let (si, tgt) = (&b.sheet, b.plan.as_slice());
            let src = super::grids::largest_block(pts, 48.0 * k_in0);
            let fit = if src.is_empty() || tgt.is_empty() { None } else { super::grids::linework_fit_within(&src, tgt, k_in0, 0.97, 1.03) };
            let got = fit.filter(|f| f.2 >= BESIDE_VIEW_F1 && f.3 >= 0.03).map(|(s, t, score, _)| {
                let mid = src.iter().fold(cadaddy_geom::Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / src.len().max(1) as f64);
                let t = super::grids::at_printed_scale(&src, tgt, k_in0, 1.0, s, t, score).map_or(t + mid * (s - 1.0), |e| e.offset);
                cadaddy_mepfix::tagid::Sim::scale_offset(1.0, [t.x, t.y])
            });
            let number = names.get(*si).cloned().unwrap_or_default();
            progress_line(&format!(
                "  placer: {number}'s plan view {:?} onto level {level}'s plan beside it: {}",
                view.map(f64::round),
                match (&fit, &got) {
                    (Some((_, _, score, margin)), Some(m)) => format!(
                        "offset [{:.0}, {:.0}], {:.0}% on the plan, {:.0} points over the next best: used",
                        m.tx,
                        m.ty,
                        score * 100.0,
                        margin * 100.0
                    ),
                    (Some((s, _, score, margin)), None) => format!(
                        "best at scale {s:.3}, {:.0}% on the plan, {:.0} points over the next best: not used (too weak or too close to call)",
                        score * 100.0,
                        margin * 100.0
                    ),
                    _ => format!("no fit at its sheet's scale ({} view points, {} plan points)", src.len(), tgt.len()),
                }
            ));
            log_sheet(
                &log,
                json!({"sheet": number, "level": level, "method": "plan view beside the plan", "view": view,
                    "transform": got.map(|m| json!({"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty})),
                    "score": fit.map(|f| f.2), "margin": fit.map(|f| f.3), "used": got.is_some(),
                    "why_not": got.is_none().then_some("its linework doesn't lie on the plan beside it at the sheet's scale")}),
            );
            fits.lock().ok()?.insert((bi, vi), got);
            got
        }
    };
    // A sheet of several plan views (Q6640: a power plan beside a lighting plan of the floor, a
    // mezzanine's plan beside the floor below's) is no one drawing of its level's plan: each view
    // its own linework laid on the plan, as a sheet of one view would be. Each view the sheet's
    // titles name ([`own_views_titled`], a plan or not) holds the linework nearer its region than
    // any other's (a title's region can be a part of its view: a row of rooms the corridor parts
    // from the next); a sheet with no titled views is cut into its blocks of linework
    // ([`super::sheetreg::SheetLines::view_blocks`]). Never a view titled as another level (the
    // roof, the site: rule data `sheets.other_level_view_title_words`) unless its level is one,
    // nor a typical room's or one room's view (stamped into its rooms, Q6159), nor one the job
    // gave another level, nor a view that is most of its sheet (weighed whole already). Once per
    // view and level.
    let view_fit = {
        let (lines, log, names) = (lines.clone(), log.clone(), sheet_names.clone());
        let view_rects = view_rects_v;
        let fits: std::sync::Mutex<std::collections::HashMap<(usize, usize, String), Option<cadaddy_mepfix::tagid::Sim>>> = Default::default();
        move |p: [f64; 2], level: &str| -> Option<cadaddy_mepfix::tagid::Sim> {
            let key = level_key(level);
            let i = lines.sheet_at(p)?;
            // The sheet's views, once.
            let cut = cut_of(i);
            let far = |r: &[f64; 4]| (r[0] - p[0]).max(p[0] - r[2]).max(0.0).hypot((r[1] - p[1]).max(p[1] - r[3]).max(0.0));
            let vi = (0..cut.len()).min_by(|a, b| far(&cut[*a].seed).total_cmp(&far(&cut[*b].seed)))?;
            let v = cut.get(vi)?;
            // A mark past every titled view's reach lies in none of them (Q6892: the notes, a
            // legend, the schedules), never placed by the nearest view's fit.
            if cut.iter().any(|c| c.title.is_some()) && far(&v.seed) > VIEW_REACH_CELLS * lines.block_cell() {
                return None;
            }
            let titled_as_another = v.title.as_deref().is_some_and(|t| {
                cadaddy_mepfix::sheet_reader::title_names(t, other_level) && !cadaddy_mepfix::sheet_reader::title_names(level, other_level)
            });
            let of_rooms = v.title.as_deref().is_some_and(|t| room_view(t, &room_types.0, &room_types.1));
            if !v.plan || v.whole || titled_as_another || of_rooms || view_rects.iter().any(|(vk, vr)| *vk != key && inside(vr, mid(&v.seed))) {
                return None;
            }
            // A mark outside the view's drawing (a legend's list of tags, a schedule beside the
            // plan) is none of the view's: its fit places what its linework holds (Q6887).
            let margin = VIEW_MARK_REACH_FT * 12.0 * lines.k_in();
            let d = v.drawn;
            if p[0] < d[0] - margin || p[0] > d[2] + margin || p[1] < d[1] - margin || p[1] > d[3] + margin {
                return None;
            }
            let id = (i, vi, key.clone());
            if let Some(f) = fits.lock().ok()?.get(&id) {
                return *f;
            }
            let tgt = target_v(&key);
            let other = plan_sheet_v(&key).and_then(|j| match (parts_v.get(i), parts_v.get(j)) {
                (Some(a), Some(b)) if i != j => super::sheetreg::other_parts(a, b),
                _ => None,
            });
            if tgt.is_empty() || other.is_some() {
                fits.lock().ok()?.insert(id, None);
                return None;
            }
            let ratio = super::sheetreg::scale_ratio(
                plan_sheet_v(&key).and_then(|j| plan_upf_v.get(j).copied().flatten()),
                plan_upf_v.get(i).copied().flatten(),
                upf,
            );
            let started = web_time::Instant::now();
            let fit = lines.fit_view_why(i, &v.pts, &tgt, ratio, &mut super::grids::FitStats::default());
            let number = names.get(i).cloned().unwrap_or_default();
            let region = {
                let b = cadaddy_geom::Bounds2::from_points(v.pts.iter().copied());
                if b.is_empty() { v.seed } else { [b.min.x, b.min.y, b.max.x, b.max.y] }
            };
            progress_line(&format!(
                "  placer: {number}'s view {} {:?} on {level} by its linework at {ratio:.3} of its plan: {} ({} view points, {} plan points, {:.1} s)",
                v.title.as_deref().map_or_else(|| "(untitled block)".to_string(), |t| format!("{t:?}")),
                region.map(f64::round),
                match &fit {
                    Ok(f) => format!(
                        "scale {:.3}, offset [{:.0}, {:.0}], {:.0}% on the plan, {:.0} points over the next best: used",
                        f.sim.scale(),
                        f.sim.tx,
                        f.sim.ty,
                        f.score * 100.0,
                        f.margin * 100.0
                    ),
                    Err(why) => format!("no fit ({why})"),
                },
                v.pts.len(),
                tgt.len(),
                started.elapsed().as_secs_f64()
            ));
            let got = fit.as_ref().ok().map(|f| f.sim);
            log_sheet(
                &log,
                json!({"sheet": number, "level": level, "method": "linework view", "view": v.title, "region": region,
                    "view_points": v.pts.len(), "plan_points": tgt.len(), "ratio": ratio,
                    "transform": got.map(|m| json!({"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty})),
                    "scale": got.map(|m| m.scale()), "score": fit.as_ref().ok().map(|f| f.score), "margin": fit.as_ref().ok().map(|f| f.margin),
                    "drawn_off_scale": fit.as_ref().ok().and_then(|f| f.off_scale), "used": got.is_some(), "why_not": fit.err()}),
            );
            fits.lock().ok()?.insert(id, got);
            got
        }
    };
    let lines_pl = lines.clone();
    // A view's screened background laid on its level's floor plan; once per background and level.
    let background_fit = move |p: [f64; 2], level: &str| -> Option<cadaddy_mepfix::tagid::Sim> {
        let bg = backgrounds.around(p)?;
        let key = level_key(level);
        let id = (bg.min.x.round() as i64, bg.min.y.round() as i64, key.clone());
        if let Some(f) = fits.lock().ok()?.get(&id) {
            return *f;
        }
        // The same view fitted for another level: the levels' plans lie apart by their
        // base points (a view of the typical floor is asked for each of its levels).
        let base = |k: &str| bases.iter().find(|(b, _)| b == k).map(|(_, v)| *v);
        let fitted = fits.lock().ok()?.iter().find(|((x, y, k), _)| *x == id.0 && *y == id.1 && *k != key).map(|((_, _, k), f)| (k.clone(), *f));
        if let Some((k, f)) = fitted
            && let (Some(from), Some(to)) = (base(&k), base(&key))
        {
            let got = f.map(|m| cadaddy_mepfix::tagid::Sim { tx: m.tx + to[0] - from[0], ty: m.ty + to[1] - from[1], ..m });
            fits.lock().ok()?.insert(id, got);
            return got;
        }
        let tgt = plan_lines.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_slice()).unwrap_or(&[]);
        let started = web_time::Instant::now();
        let pts = backgrounds.points_in(&bg);
        // A whole floor's background at any scale, a near tie settled by the scale its sheet
        // prints (Q6606); else a part of one (an enlarged view of a few rooms) at its
        // sheet's scale.
        let ratio = lines.sheet_at(p).map_or(1.0, |i| ratio_bg(i, &key));
        let whole = super::grids::whole_view_fit(&pts, tgt, k_in, ratio, 0.9, 0.03);
        let fitd =
            whole.fit().or_else(|| part_of_plan(&pts, tgt).then(|| super::grids::linework_fit_part_detail(&pts, tgt, k_in, 0.95, 1.05)).flatten());
        let fit = fitd.map(|f| (f.scale, f.offset, f.score, f.margin));
        progress_line(&format!("  placer: a view's background fitted in {:.1} s", started.elapsed().as_secs_f64()));
        let at = [bg.min.x.round(), bg.min.y.round()];
        let said = |f: &super::grids::LineworkFit| {
            format!(
                "scale {:.3}, offset [{:.0}, {:.0}], {:.0}% on the plan, {:.0} points over the next best{}",
                f.scale,
                f.offset.x,
                f.offset.y,
                f.score * 100.0,
                f.margin * 100.0,
                f.runner.map_or_else(String::new, |(s2, t2, sc2)| format!(
                    " (next: scale {s2:.3}, offset [{:.0}, {:.0}], {:.0}%)",
                    t2.x,
                    t2.y,
                    sc2 * 100.0
                ))
            )
        };
        let how = match (&whole, &fitd) {
            (super::grids::ViewFit::PrintedScale { tie, .. }, Some(f)) => format!(
                "{}; over every scale a near tie ({}), settled by the scale its sheet prints (ratio {ratio:.3})",
                said(f),
                tie.as_ref().map_or_else(|| "no fit".to_string(), said)
            ),
            (super::grids::ViewFit::Uncertain { tie, at_scale }, None) => format!(
                "uncertain, left for review: over every scale {}; at the scale its sheet prints (ratio {ratio:.3}) {}",
                tie.as_ref().map_or_else(|| "no fit".to_string(), said),
                at_scale.as_ref().map_or_else(|| "no fit".to_string(), said)
            ),
            (_, Some(f)) => said(f),
            (_, None) => "no fit".to_string(),
        };
        progress_line(&format!("  background view at {at:?} onto level {level}: {how}"));
        log_sheet(
            &log_bg,
            json!({"background": at, "level": level, "method": "background", "used": fitd.is_some(),
                "near_tie": !matches!(whole, super::grids::ViewFit::Decisive(_)), "how": how}),
        );
        // 90% of both ways, and 3 points over the best placement 10' or more away: a floor of
        // repeating bays one bay over scores close behind (only its ends differ).
        let part = part_of_plan(&pts, tgt);
        // A part of the floor fitted a few percent off one to one: its sampling's error (a
        // few rooms can't tell 3% apart), so one to one about the view's middle.
        let mid = pts.iter().fold(cadaddy_geom::Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / pts.len().max(1) as f64);
        let got = fit.filter(|f| (f.2 >= 0.9 || (f.2 >= LEVEL_VIEW_F1 && part)) && f.3 >= 0.03).map(|(s, t, _, _)| {
            let (s, t) = if part && (s - 1.0).abs() < 0.05 { (1.0, t + mid * (s - 1.0)) } else { (s, t) };
            cadaddy_mepfix::tagid::Sim::scale_offset(s, [t.x, t.y])
        });
        fits.lock().ok()?.insert(id, got);
        got
    };
    // The ways after the sheet's grid lines, tags and frame, in turn, each placement that lands
    // `p`: the first alone, or (`all`) every one, for a frame that doesn't hold alone to be weighed
    // against (Q6908); or (`Ways::Sheet`) every placement of the sheet holding `p` that no point
    // chooses: each of its views' background fits, its level views' and its linework's.
    let lines_lw = lines_pl.clone();
    let later_ways = move |p: [f64; 2], level: &str, lands: &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool, ways_of: Ways| {
        let key = level_key(level);
        if ways_of == Ways::Sheet {
            let (rect, outlines) = backgrounds_w.outlines_at(p, MAX_WEIGHED_BACKGROUNDS).unwrap_or(([p[0], p[1], p[0], p[1]], Vec::new()));
            let mut got: Vec<(&'static str, cadaddy_mepfix::tagid::Sim)> = Vec::new();
            got.extend(outlines.iter().filter_map(|b| background_fit([b.center().x, b.center().y], level)).map(|m| ("its view's background fit", m)));
            got.extend(
                (0..level_views.len())
                    .filter(|v| level_views.get(*v).is_some_and(|(k, r, _)| *k == key && inside(&rect, mid(r))))
                    .take(MAX_SIBLING_VIEWS)
                    .filter_map(|v| level_view_fit(v, level))
                    .map(|m| ("its level view's fit", m)),
            );
            got.extend(lines_lw.sheet_at(p).and_then(|i| fit_of(i, level, &key)).map(|m| ("its linework's fit", m)));
            return got;
        }
        let all = ways_of == Ways::All;
        let ways: [(&'static str, &dyn Fn() -> Option<cadaddy_mepfix::tagid::Sim>); 4] = [
            ("its view's background fit", &|| background_fit(p, level)),
            // A level's view on a sheet of several levels' plans: its whole linework laid on the
            // level's plan.
            ("its level view's fit", &|| level_view_fit(level_views.iter().position(|(k, r, _)| *k == key && inside(r, p))?, level)),
            // Another plan view of the floor beside the plan on its own sheet (Q6641).
            ("its plan view's fit beside the plan", &|| beside_fit(p, level)),
            // The sheet's own linework laid on its level's plan (Q6284: a trade plan whose tags
            // are few or disagree draws the floor plan's walls all the same), or a sibling's.
            ("its linework's fit", &|| fit_of(lines_lw.sheet_at(p)?, level, &key)),
        ];
        let mut got: Vec<(&'static str, cadaddy_mepfix::tagid::Sim)> = Vec::new();
        for (name, way) in ways {
            if let Some(m) = way().filter(|m| lands(m)) {
                got.push((name, m));
                if !all {
                    break;
                }
            }
        }
        got
    };
    // A frame placement that doesn't hold alone is a guess that the two sheets draw the building
    // in the same spot (Q6908: a plumbing plan laid by the architect's frame 30' off, its view's
    // background fit at 98%): weighed against the sheet's other placements by the share of its
    // drawing each lands on the building ([`frame_gives_way`]), never taken on order alone.
    let land_memo: std::sync::Mutex<std::collections::HashMap<(usize, String, [u64; 4]), Option<f64>>> = Default::default();
    let weighed_said: std::sync::Mutex<BTreeSet<(usize, String, [i64; 2])>> = Default::default();
    let verdicts: std::sync::Mutex<std::collections::HashMap<(usize, String), bool>> = Default::default();
    let (lines_w, lands_w, log_w, names_w) = (lines_pl.clone(), lands_at.clone(), log.clone(), sheet_names.clone());
    let place = move |p: [f64; 2], level: &str, lands: &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool| {
        let frame = match place(p, level).filter(|(m, _)| lands(m)) {
            Some((m, false)) => return Some(m),
            Some((m, true)) => Some(m),
            None => None,
        };
        let Some(fm) = frame else { return later_ways(p, level, lands, Ways::First).first().map(|w| w.1) };
        let Some(i) = lines_w.sheet_at(p) else { return Some(fm) };
        let key = level_key(level);
        let land = |m: &cadaddy_mepfix::tagid::Sim| -> Option<f64> {
            let id = (i, key.clone(), [m.a.to_bits(), m.b.to_bits(), m.tx.to_bits(), m.ty.to_bits()]);
            if let Some(l) = land_memo.lock().ok().and_then(|c| c.get(&id).copied()) {
                return l;
            }
            let l = lines_w.land_share(i, m, &|q| lands_w(&key, q));
            if let Ok(mut c) = land_memo.lock()
                && c.len() < MAX_PLACER_MEMO
            {
                c.insert(id, l);
            }
            l
        };
        let on_frame = land(&fm);
        let pct = |l: Option<f64>| l.map_or_else(|| "too little linework to tell".to_string(), |l| format!("{:.0}%", l * 100.0));
        let tf = |m: &cadaddy_mepfix::tagid::Sim| json!({"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty});
        let number = names_w.get(i).cloned().unwrap_or_default();
        // Whether the frame gives way, for the whole sheet (never point by point: one sheet laid
        // two ways would draw its fixtures twice): once per sheet and level.
        let lost = match verdicts.lock().ok().and_then(|v| v.get(&(i, key.clone())).copied()) {
            Some(l) => l,
            None => {
                let weighed: Vec<(&'static str, cadaddy_mepfix::tagid::Sim, Option<f64>)> =
                    later_ways(p, level, lands, Ways::Sheet).into_iter().map(|(n, m)| (n, m, land(&m))).collect();
                let best = most_landed(&weighed);
                let lost = best.is_some_and(|b| frame_gives_way(on_frame, b.2));
                progress_line(&format!(
                    "  placer: {number} on {level} by the frame, under {:.0}% both ways, weighed by its drawing on the building: its frame (offset [{:.0}, {:.0}]) {}{}: {}",
                    super::sheetreg::SIBLING_SHARE * 100.0,
                    fm.tx,
                    fm.ty,
                    pct(on_frame),
                    weighed.iter().map(|(n, m, l)| format!(", {n} (offset [{:.0}, {:.0}]) {}", m.tx, m.ty, pct(*l))).collect::<String>(),
                    if lost {
                        format!("the frame not used, {} lands more", best.map_or("another placement", |b| b.0))
                    } else if weighed.is_empty() {
                        "the frame used, no other placement of it".to_string()
                    } else {
                        format!("the frame used, no other lands {:.0} points more", FRAME_LAND_GAIN * 100.0)
                    }
                ));
                log_sheet(
                    &log_w,
                    json!({"sheet": number, "level": level, "method": "frame weighed", "frame": {"transform": tf(&fm), "on_building": on_frame},
                        "others": weighed.iter().map(|(n, m, l)| json!({"way": n, "transform": tf(m), "on_building": l})).collect::<Vec<_>>(),
                        "used": !lost, "why_not": lost.then_some("another placement of the sheet lands clearly more of its drawing on the building")}),
                );
                if let Ok(mut v) = verdicts.lock() {
                    v.insert((i, key.clone()), lost);
                }
                lost
            }
        };
        if !lost {
            return Some(fm);
        }
        // The frame given way: of the placements that land the point, the one landing most of the
        // sheet's drawing; none, and the point is left to the ways after (its level's plan).
        let weighed: Vec<(&'static str, cadaddy_mepfix::tagid::Sim, Option<f64>)> =
            later_ways(p, level, lands, Ways::All).into_iter().map(|(n, m)| (n, m, land(&m))).collect();
        let used = most_landed(&weighed).or(weighed.first()).map(|w| w.1)?;
        if weighed_said
            .lock()
            .is_ok_and(|mut s| s.len() < MAX_PLACER_MEMO && s.insert((i, key.clone(), [used.tx.round() as i64, used.ty.round() as i64])))
        {
            log_sheet(
                &log_w,
                json!({"sheet": number, "level": level, "method": "frame given way", "transform": tf(&used),
                    "others": weighed.iter().map(|(n, m, l)| json!({"way": n, "transform": tf(m), "on_building": l})).collect::<Vec<_>>()}),
            );
        }
        Some(used)
    };
    // Each way of placing it is tried in turn until one lands on the building ([`lands_at`]; a
    // tag fit that puts a second level's view of the sheet off the building leaves it to the
    // view's own fit).
    // A point no way puts inside its level's shell, on a level that has one, is tried again by the
    // same ways in the same order, landing on its level's plan (Q6679): the shell chooses between
    // the ways (a second level's view of a sheet goes to its own fit, not the sheet's), it never
    // takes a registered sheet's patio, entry canopy or walk by the door off the floor. A mark off
    // the plan altogether (a title block, a key plan) still lands nowhere.
    // A point in a view titled for another level is never placed onto this one; on a sheet of
    // this level's view beside another level's plan, the view's own fit alone places it, and
    // nothing else on that sheet goes onto this level (Q6887, [`view_level`]).
    let placed = move |p: [f64; 2], level: &str| {
        let key = level_key(level);
        let rule = lines_pl.sheet_at(p).map_or(ViewLevel::Free, |i| view_level_of(i, Some(p), level));
        if rule == ViewLevel::Never {
            return None;
        }
        let whole_sheet = rule == ViewLevel::Free;
        let lands = |m: &cadaddy_mepfix::tagid::Sim| lands_at(&key, m.apply(p));
        let on_plan = |m: &cadaddy_mepfix::tagid::Sim| on_plan_at(&key, m.apply(p));
        let ways = |lands: &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool| {
            whole_sheet
                .then(|| place(p, level, lands))
                .flatten()
                // On a sheet placed view by view, the grid lines its own view shows.
                .or_else(|| {
                    (!whole_sheet)
                        .then(|| grid_v.place(p, &key))
                        .flatten()
                        .map(|(k, t)| cadaddy_mepfix::tagid::Sim::scale_offset(k, t))
                        .filter(|m| lands(m))
                })
                .or_else(|| {
                    // An enlarged view the sheet map registered on its overall plan (by the box drawn
                    // round its part of the floor): onto that plan, then from there as its points go.
                    let sheet = sheet_rects.iter().find(|(_, r)| inside(r, p)).map(|(n, _)| n.as_str())?;
                    let e = enlarged.iter().find(|e| {
                        cadaddy_mepfix::printlinks::norm_sheet(&e.sheet) == sheet && inside(&e.reach, p) && !e.inner.iter().any(|r| inside(r, p))
                    })?;
                    let q = e.fit.apply(p);
                    let lands_q = |m: &cadaddy_mepfix::tagid::Sim| lands(&e.fit.then(m));
                    place(q, level, &lands_q).map(|m| e.fit.then(&m))
                })
                // Else the plan view holding it, on its own (Q6640): last, after the enlarged views the
                // sheet map registered (its registration of a view is the job's, by the box round it).
                .or_else(|| view_fit(p, level).filter(|m| lands(m)))
        };
        ways(&lands).or_else(|| if shelled.contains(&key) { ways(&on_plan) } else { None })
    };
    // A point is placed once: the build asks again (to place it, to say why not, to stamp).
    let memo: std::sync::Mutex<std::collections::HashMap<(u64, u64, String), Option<cadaddy_mepfix::tagid::Sim>>> = Default::default();
    let place = move |p: [f64; 2], level: &str| {
        let id = (p[0].to_bits(), p[1].to_bits(), level.to_string());
        if let Some(m) = memo.lock().ok().and_then(|c| c.get(&id).copied()) {
            return m;
        }
        let m = placed(p, level);
        if let Ok(mut c) = memo.lock()
            && c.len() < MAX_PLACER_MEMO
        {
            c.insert(id, m);
        }
        m
    };
    (place, log)
}

/// A level's plan sheet's other plan views of the same floor (Q6641), each with its linework,
/// and the plan view's linework, both sampled off the drawing.
pub(super) struct BesideViews {
    pub(super) level: String,
    pub(super) sheet: usize,
    pub(super) views: Vec<([f64; 4], Vec<cadaddy_geom::Vec2>)>,
    pub(super) plan: Vec<cadaddy_geom::Vec2>,
}

/// The plan linework of each of `rects` (an object in the first that holds its middle), sampled
/// every `step` drawing units.
pub(super) fn region_samples(d: &cadaddy_doc::Drawing, rects: &[[f64; 4]], step: f64) -> Vec<Vec<cadaddy_geom::Vec2>> {
    let inside = |r: &[f64; 4], x: f64, y: f64| x >= r[0] && x <= r[2] && y >= r[1] && y <= r[3];
    let mut on: Vec<Vec<&std::sync::Arc<cadaddy_doc::Entity>>> = vec![Vec::new(); rects.len()];
    for e in super::bspec::plan_objects(d) {
        if let Some(c) = super::bspec::centre(d, e)
            && let Some(i) = rects.iter().position(|r| inside(r, c.x, c.y))
            && let Some(v) = on.get_mut(i)
        {
            v.push(e);
        }
    }
    on.iter()
        .map(|es| {
            let all = super::grids::line_samples(es, step);
            let stride = (all.len() / MAX_BESIDE_POINTS).max(1);
            all.into_iter().step_by(stride).collect()
        })
        .collect()
}

/// The score a plan view beside its floor's plan must reach on it (Q6641): the same floor drawn
/// again lies almost wholly on it; a view of a part of it, or of another floor, doesn't.
pub(super) const BESIDE_VIEW_F1: f64 = 0.9;

/// Points of a view's or its plan's linework a beside-view fit keeps at most (thinned evenly).
pub(super) const MAX_BESIDE_POINTS: usize = 200_000;

/// Other plan views of the floor a level's plan sheet fits onto its plan, at most (Q6641).
pub(super) const MAX_BESIDE_VIEWS: usize = 8;

/// A view holding this share of its sheet's linework is the sheet's drawing, weighed whole
/// already: not fitted again on its own (Q6640).
pub(super) const VIEW_OF_ITS_SHEET: f64 = 0.9;

/// Points a job's placer remembers at most.
pub(super) const MAX_PLACER_MEMO: usize = 500_000;

/// Sheets whose fit by tags the placer reports at most.
pub(super) const MAX_SHEETS_REPORTED: usize = 200;
/// Other sheets of a level weighed for placing a sheet its own linework can't.
pub(super) const MAX_SIBLING_SHEETS: usize = 24;

/// A sibling sheet's level views tried as its placement at most.
pub(super) const MAX_SIBLING_VIEWS: usize = 8;

/// Sibling placements landing this share of a sheet's linework below the best's are weighed
/// alike (Q6801): the one drawn most like the sheet of them.
pub(super) const SIBLING_LAND_TIE: f64 = 0.1;

/// A sheet's own linework fit gives way to a sibling's placement (Q6801) landing at least twice
/// its share of the sheet's linework on the building, and this much more of it.
pub(super) const SIBLING_LAND_GAIN: f64 = 0.2;

/// Whether a sibling sheet's placement landing `sibling` of a sheet's linework on the building
/// beats the sheet's own linework fit landing `own` of it (`None`: too little linework to tell,
/// so the sheet's own fit stays). Q6801: a lighting plan whose own fit laid it a room's depth
/// off its floor, beside a power plan drawing the same background that its view placed.
pub(super) fn sibling_lands_better(own: Option<f64>, sibling: f64) -> bool {
    own.is_some_and(|o| sibling >= 2.0 * o && sibling - o >= SIBLING_LAND_GAIN)
}

/// A sheet's frame placement onto its level's plan, as weighed ([`super::sheetreg::frame_holds`]):
/// whether it holds, and whether it holds alone ([`frame_alone`]); one that holds but not alone
/// gives way to another placement of the sheet landing at least as much of its drawing on the
/// building ([`frame_gives_way`], Q6908).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FrameCheck {
    pub(super) holds: bool,
    pub(super) alone: bool,
}

/// Whether a frame placement whose lines lie `on_plan` on the plan's and the plan's `on_sheet` on
/// its holds alone (Q6908): both ways as a sibling sheet's must ([`super::sheetreg::SIBLING_SHARE`],
/// Q6801). Under it, the two sheets may draw the building a room's depth apart in the same frame
/// (a plumbing plan at 41% and 49% laid 30' off its floor, its own view's background fit at 98%).
pub(super) fn frame_alone(on_plan: f64, on_sheet: f64) -> bool {
    on_plan.min(on_sheet) >= super::sheetreg::SIBLING_SHARE
}

/// Another placement of a sheet lands this much more of its drawing on the building than its
/// frame for the frame to give way (Q6908): placements a few inches apart land within it of each
/// other (a retail set's plumbing plans laid by their frames and by their views' fits a foot
/// apart landed 51% and 51%, 58% and 58%), a sheet laid a room's depth off far more (a plumbing
/// plan by its frame 27%, by its view's background fit 49%).
pub(super) const FRAME_LAND_GAIN: f64 = 0.03;

/// Whether a frame placement that doesn't hold alone, landing `frame` of the sheet's drawing on
/// the building, gives way to another placement of it landing `other` (`None`: too little
/// linework to tell, so the frame stays): one landing [`FRAME_LAND_GAIN`] more. The frame is a
/// guess the other placements are weighed against, never taken on order alone (Q6908).
pub(super) fn frame_gives_way(frame: Option<f64>, other: Option<f64>) -> bool {
    matches!((frame, other), (Some(f), Some(o)) if o >= f + FRAME_LAND_GAIN)
}

/// Which of the ways after a sheet's grid lines, tags and frame are asked for (Q6908).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ways {
    /// The first that lands the point.
    First,
    /// Every one that lands the point.
    All,
    /// Every placement of the sheet holding the point, whatever it lands.
    Sheet,
}

/// A sheet's views' backgrounds weighed against its frame at most (Q6908).
pub(super) const MAX_WEIGHED_BACKGROUNDS: usize = 8;

/// The placement landing most of a sheet's drawing on the building, the earliest of a tie (`None`:
/// none can tell).
pub(super) fn most_landed<'a, T>(weighed: &'a [(&'static str, T, Option<f64>)]) -> Option<&'a (&'static str, T, Option<f64>)> {
    weighed
        .iter()
        .filter(|w| w.2.is_some())
        .fold(None, |b: Option<&'a (&'static str, T, Option<f64>)>, w| if b.is_none_or(|b| w.2 > b.2) { Some(w) } else { b })
}

/// Fewest tags a sheet's fit by its tags is taken on.
pub(super) const TAG_FIT_MIN: usize = 4;
/// The scales a fit on many tags may have (a sheet a little off its printed scale).
pub(super) const TAG_FIT_SCALES: std::ops::RangeInclusive<f64> = 0.85..=1.18;
/// How far off one to one (a share) a fit on a few tags ([`cadaddy_mepfix::tagid::FEW_TAGS`]) may
/// be: sheets come in at their printed scales, so a handful of tags that need a stretch (11% on
/// five tags) matched the wrong tags, and placing a plan by it puts its ducts and grilles feet
/// from where it draws them. A few tags turned off square are no fit either
/// ([`cadaddy_mepfix::tagid::few_tags_off_square`]).
pub(super) const TAG_FIT_FEW_SCALE: f64 = 0.05;

/// Whether a sheet's fit by its tags (`matched` tags, at `scale`, turned `turn_deg`) places it,
/// else why not.
pub(super) fn tag_fit_why_not(matched: usize, scale: f64, turn_deg: f64) -> Option<&'static str> {
    use cadaddy_mepfix::tagid;
    if matched < TAG_FIT_MIN {
        Some("too few tags")
    } else if !TAG_FIT_SCALES.contains(&scale) {
        Some("off its printed scale")
    } else if tagid::few_tags_off_square(matched, turn_deg) || (matched < tagid::FEW_TAGS && (scale - 1.0).abs() > TAG_FIT_FEW_SCALE) {
        Some("a few tags that need a stretch or a turn")
    } else {
        None
    }
}

/// Whether a sheet's fit by its tags places it ([`tag_fit_why_not`]).
pub(super) fn tag_fit_holds(matched: usize, scale: f64, turn_deg: f64) -> bool {
    tag_fit_why_not(matched, scale, turn_deg).is_none()
}

/// A level's key for the placer: its name's digits, and whether it is the roof.
pub(super) fn plan_level_key(l: &str) -> String {
    let u = l.trim().to_ascii_uppercase();
    format!("{}{}", l.chars().filter(char::is_ascii_digit).collect::<String>(), u.contains("ROOF") || u == "R")
}

/// Each level's plan region (the architectural plan its floor was taken from) with a 5% margin, by
/// [`plan_level_key`]: where a placed point lands on its level's plan.
pub(super) fn level_plan_regions(sp: &cadaddy_walk3d::BuildingSpec) -> Vec<(String, [f64; 4])> {
    sp.levels
        .iter()
        .filter_map(|l| {
            let r = l.region.filter(|r| r.iter().all(|v| v.is_finite() && v.abs() <= 1.0e8))?;
            let (mx, my) = (0.05 * (r[2] - r[0]).abs(), 0.05 * (r[3] - r[1]).abs());
            Some((plan_level_key(&l.name), [r[0].min(r[2]) - mx, r[1].min(r[3]) - my, r[0].max(r[2]) + mx, r[1].max(r[3]) + my]))
        })
        .collect()
}

/// Whether `p` (placed on its level's plan) is off the building: more than [`OUTSIDE_SHELL_FT`]
/// outside its level's shell and off its level's plan as well (Q6679). What a registered sheet
/// draws on the floor plan outside the enclosed walls (a patio, an entry canopy, the walk by the
/// door) is on the floor and stays in the model; past the plan it is site work, or a reading put
/// in the wrong place.
pub(super) fn off_the_floor(
    shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)],
    regions: &[(String, [f64; 4])],
    level: &str,
    p: [f64; 2],
    upf: f64,
) -> bool {
    let key = plan_level_key(level);
    let on_plan = regions.iter().any(|(k, r)| *k == key && p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3]);
    !on_plan && outside_shell(shells, level, p, upf)
}

/// The view of its sheet a mark lies in, said for a report: the sheet's plan view by its title and
/// rectangle, a view that is no plan, or none (a title block, a margin, an untitled view).
pub(super) fn view_said(sheet: &str, at: [f64; 2], views: &TitledViews) -> String {
    let inside = |r: &[f64; 4]| at[0] >= r[0].min(r[2]) && at[0] <= r[0].max(r[2]) && at[1] >= r[1].min(r[3]) && at[1] <= r[1].max(r[3]);
    let area = |r: &[f64; 4]| ((r[2] - r[0]) * (r[3] - r[1])).abs();
    let rect = |r: &[f64; 4]| format!("[{:.0}, {:.0}, {:.0}, {:.0}]", r[0], r[1], r[2], r[3]);
    if let Some((r, title)) = views.0.iter().filter(|(r, _)| inside(r)).min_by(|a, b| area(&a.0).total_cmp(&area(&b.0))) {
        return format!("{sheet}'s view \"{}\" {}", title.trim(), rect(r));
    }
    if let Some(r) = views.1.iter().filter(|r| inside(r)).min_by(|a, b| area(a).total_cmp(&area(b))) {
        return format!("a view of {sheet} that is no plan {}", rect(r));
    }
    format!("no view of {sheet} its titles name (its title block, its margin or an untitled view)")
}

/// Why the placer left out a mark of `sheet` on `level` (Q6679), from its log: a sheet the placer
/// registered onto that level (its tags, grid lines, frame or linework, `used`) has a registration,
/// and its mark lies off the level's plan (and its shell) by it; else no registration holds for
/// the view the mark is in, which is named (`view`, [`view_said`]).
pub(super) fn unplaced_why(log: &[Value], sheet: &str, level: &str, view: &str) -> String {
    let key = plan_level_key(level);
    let mut how: Vec<String> = Vec::new();
    for e in log {
        let sheet_of = e.get("sheet").and_then(Value::as_str).unwrap_or("");
        let level_of = e.get("level").and_then(Value::as_str).unwrap_or("");
        let method = e.get("method").and_then(Value::as_str).unwrap_or("");
        if e.get("used").and_then(Value::as_bool) == Some(true)
            && !sheet_of.is_empty()
            && cadaddy_mepfix::printlinks::norm_sheet(sheet_of) == cadaddy_mepfix::printlinks::norm_sheet(sheet)
            && plan_level_key(level_of) == key
            && !method.is_empty()
            && !how.iter().any(|h| h == method)
        {
            how.push(method.to_string());
        }
    }
    if how.is_empty() {
        format!("no registration puts {sheet}'s marks there onto level {level}'s architectural plan (they lie in {view}): kept out of the model")
    } else {
        format!(
            "{sheet} is registered onto level {level}'s plan (by {}), and that puts this mark off the level's architectural plan and outside its walls (it lies in {view}): kept out of the model",
            how.join(", ")
        )
    }
}
