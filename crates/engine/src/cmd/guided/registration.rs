//! Registration and placement of trade sheets and enlarged views onto the floor plans.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;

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
    /// The level the sheet map gives the view (its title's, else its callout's plan's; Q6958).
    pub(super) level: String,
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
                level: e.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string(),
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
                let level = e.get(key::LEVEL).and_then(Value::as_str).map(str::trim).filter(|l| !l.is_empty())?.to_string();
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
        .map(|e| json!({"sheet": e.sheet, "detail": e.detail, "title": e.title, key::LEVEL: e.level, "devices": e.devices}))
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
            s(key::LEVEL) == level.trim()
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
    if dv.kind != Kind::Receptacle {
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
