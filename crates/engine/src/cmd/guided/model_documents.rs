//! Documented objects at their hosts, the typical rooms' keynote objects, and the structural
//! documents (headers, shear, corners, roof and floor framing).

use super::*;
use cadaddy_mepfix::key;

/// The visible attributes of the blocks inserted on a drawing, as texts where they are printed.
/// The objects the documents define and mark that no other step makes (Q6192,
/// [`super::doc_objects`]): each plan tag whose code a legend or abbreviation list gives one of
/// the rules data's classes, each keynote marker whose note calls for one, on its level's plan;
/// for a class nothing marks, one per the count of the note that names it, proposed. Each gets
/// the connection its notes give (an equipment connection box on the circuit named, a fire alarm
/// module, a data outlet); one the model already has there is left alone.
/// The trades' plans of the site, then the objects the documents define and mark.
///
/// The site (Q6358): pole lights, site gear where the site plan draws it, the buried runs
/// between them and the site circuits' home runs; before the feeder routes, so a site
/// transformer's feeder leaves from where the site plan puts it. Before the documented objects
/// (fix-note-proposal-beside-drawn-devices): a class the site plan draws (its EV chargers) is in
/// the model when a note names it, so the note proposes none beside the drawn ones.
///
/// The documented objects (Q6192): duct detectors, door holders, keynoted sensors and signs,
/// objects a connection note names.
pub(super) fn site_then_documented_objects(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    result: &mut Value,
) {
    let t = web_time::Instant::now();
    if let Err(e) = site_work_step(s, job, result) {
        result["site_work_error"] = json!(e.to_string());
    }
    bim_step(s, job, "site work", t);
    let t = web_time::Instant::now();
    if let Err(e) = doc_objects_step(s, job, pages, place, result) {
        result["doc_objects_error"] = json!(e.to_string());
    }
    bim_step(s, job, "documented objects", t);
}

/// A note putting a class's object at each host of a kind ([`place_at_hosts`]).
pub(super) struct HostCall<'a> {
    pub(super) class: &'static super::doc_objects::Class,
    /// How many at each host.
    pub(super) n: u32,
    pub(super) host: &'a super::doc_objects::Host,
    /// The note's sheet's level (empty: a general note, every level's).
    pub(super) level: &'a str,
    pub(super) number: &'a str,
    pub(super) cite: &'a str,
    pub(super) via: &'a str,
}

/// One object of the call's class at each host it names (fix-note-device-per-instance): the
/// model's elements whose words name the host (`LOW VOLTAGE OUTLET`) and what tells it apart
/// (`BEHIND THE TV`: its own words, or an object naming it within the rules' reach), in each room
/// of the note's room type (a room with one such host but nothing telling it apart: that one;
/// with none: one in the room, its place not drawn), else on the note's level. A host with the
/// class's object already at it gets none. Added to `found`; the report row (`placed` 0: the
/// note matched no host).
pub(super) fn place_at_hosts(
    call: &HostCall,
    hosts: &[HostEl],
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
    existing: &[(String, String, String, cadaddy_geom::Vec2, String)],
    found: &mut Vec<super::doc_objects::Found>,
    upf: f64,
) -> Value {
    use super::doc_objects::{self as dob, Found, How};
    use cadaddy_geom::Vec2;
    let r = dob::rules();
    let (class, h) = (call.class, call.host);
    let names = |e: &HostEl| dob::names_host(&h.words, &e.have);
    let reach = r.host_reach_ft.max(0.0) * upf;
    let told_apart = |i: usize, e: &HostEl| {
        h.qualifiers.iter().all(|q| {
            dob::names_host(q, &e.have)
                || hosts
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != i && same_level_name(&o.level, &e.level) && (o.at - e.at).len() <= reach && dob::names_host(q, &o.have))
        })
    };
    let had = |level: &str, p: Vec2, reach: f64, found: &[Found]| {
        found.iter().any(|f| f.kind == class.kind && same_level_name(&f.level, level) && (f.at - p).len() <= reach)
            || existing.iter().any(|(k, ty, l, at, _)| same_level_name(l, level) && (*at - p).len() <= reach && dob::is_class(class, k, ty))
    };
    let scope: Option<Vec<usize>> = (!h.rooms.is_empty()).then(|| dob::rooms_of_type(&h.rooms, rooms));
    // (host, room name) to set one at; the rooms of the type with no host.
    let mut chosen: Vec<(usize, String)> = Vec::new();
    let mut hostless: Vec<usize> = Vec::new();
    let mut matched = 0usize;
    match &scope {
        Some(in_rooms) => {
            for &ri in in_rooms.iter().take(r.max_elements.max(1)) {
                let Some((_, name, outline)) = rooms.get(ri) else { continue };
                if outline.len() < 3 {
                    continue;
                }
                let cand: Vec<usize> = hosts.iter().enumerate().filter(|(_, e)| e.room_at == Some(ri) && names(e)).map(|(i, _)| i).collect();
                matched += cand.len();
                let told: Vec<usize> = cand.iter().copied().filter(|&i| hosts.get(i).is_some_and(|e| told_apart(i, e))).collect();
                let pick = if !told.is_empty() || h.qualifiers.is_empty() || cand.len() != 1 { told } else { cand };
                if pick.is_empty() {
                    hostless.push(ri);
                }
                chosen.extend(pick.into_iter().map(|i| (i, name.clone())));
            }
        }
        None => {
            for (i, e) in hosts.iter().enumerate() {
                if (call.level.is_empty() || same_level_name(&e.level, call.level)) && names(e) {
                    matched += 1;
                    if told_apart(i, e) {
                        chosen.push((i, String::new()));
                    }
                }
            }
        }
    }
    let mut placed = 0usize;
    let mut already = 0usize;
    let mut in_rooms = 0usize;
    let cap = r.max_elements.max(1);
    let near = r.existing_reach_ft.max(0.0) * upf;
    if !chosen.is_empty() {
        for (i, room) in chosen.iter().take(cap) {
            let Some(e) = hosts.get(*i) else { continue };
            if had(&e.level, e.at, near, found) {
                already += 1;
                continue;
            }
            let (at, bottom) = at_host(e, &h.place, h.offset_in, class, upf);
            for k in 0..call.n {
                found.push(Found {
                    kind: class.kind.clone(),
                    how: How::Host,
                    sheet: call.number.to_string(),
                    level: e.level.clone(),
                    meaning: class.name.clone(),
                    source: format!("{} (one {} each {}: {})", call.cite, h.relation.to_ascii_lowercase(), h.said().to_ascii_lowercase(), e.label),
                    at: at + Vec2::new(0.0, f64::from(k) * 2.0 * upf),
                    via: call.via.to_string(),
                    via_source: if call.via.is_empty() { String::new() } else { call.cite.to_string() },
                    room: room.clone(),
                    host: e.label.clone(),
                    bottom_ft: bottom,
                    host_connects: e.outlet,
                    ..Found::default()
                });
            }
            placed += 1;
        }
        // A room of the type without such a host: one in it, its place not drawn.
        for &ri in hostless.iter().take(cap) {
            let Some((level, name, outline)) = rooms.get(ri) else { continue };
            let held = |p: Vec2| cadaddy_geom::point_in_polygon(outline, p);
            if found.iter().any(|f| f.kind == class.kind && same_level_name(&f.level, level) && held(f.at))
                || existing.iter().any(|(k, ty, l, at, _)| same_level_name(l, level) && held(*at) && dob::is_class(class, k, ty))
            {
                continue;
            }
            let Some(mid) = cadaddy_geom::polygon_centroid(outline).filter(|c| held(*c)).or_else(|| outline.first().copied()) else { continue };
            found.push(Found {
                kind: class.kind.clone(),
                how: How::Rooms,
                sheet: call.number.to_string(),
                level: level.clone(),
                meaning: class.name.clone(),
                source: format!(
                    "{} (in each {} room: {name}; no {} found in it)",
                    call.cite,
                    h.rooms.join(" ").to_ascii_lowercase(),
                    h.said().to_ascii_lowercase()
                ),
                at: mid,
                via: call.via.to_string(),
                via_source: if call.via.is_empty() { String::new() } else { call.cite.to_string() },
                room: name.clone(),
                ..Found::default()
            });
            in_rooms += 1;
        }
    }
    let why = match (&scope, matched, chosen.len()) {
        (Some(v), _, _) if v.is_empty() => format!("no room of the type {} in the model", h.rooms.join(" ").to_ascii_lowercase()),
        (_, 0, _) => format!("no {} in the model", h.words.join(" ").to_ascii_lowercase()),
        (_, _, 0) => format!("no {} told apart by {}", h.words.join(" ").to_ascii_lowercase(), h.said().to_ascii_lowercase()),
        _ => String::new(),
    };
    json!({
        key::KIND: class.kind, "relation": h.relation, "place": h.place, key::HOST: h.said(), "room_type": h.rooms.join(" "),
        "rooms": scope.as_ref().map(Vec::len), "hosts_named": matched, "hosts_matched": chosen.len(), "placed": placed + in_rooms,
        "at_hosts": placed, "already_there": already, "in_rooms_without_host": in_rooms, "offset_in": h.offset_in,
        "note": call.cite, "sheet": call.number, "why_none": why,
    })
}

/// Each keynote object whose keynote puts it at a host (`… ACCESS POINT MOUNTED OVER OUTLET`)
/// moved to that host: the nearest one its words name within `reach` of the marker, in the
/// object's own room when the marker is in one, each host one object's (nearest pairs first); at
/// the host's place and height. How many moved.
pub(super) fn keynote_objects_to_hosts(
    found: &mut [super::doc_objects::Found],
    hosts: &[HostEl],
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
    reach: f64,
    upf: f64,
) -> usize {
    use super::doc_objects::{self as dob, How};
    let room_of = |level: &str, p: cadaddy_geom::Vec2| {
        rooms
            .iter()
            .enumerate()
            .filter(|(_, (l, _, o))| same_level_name(l, level) && o.len() >= 3 && cadaddy_geom::point_in_polygon(o, p))
            .min_by(|a, b| cadaddy_geom::shoelace(&a.1.2).abs().total_cmp(&cadaddy_geom::shoelace(&b.1.2).abs()))
            .map(|(i, _)| i)
    };
    // (distance, object, host); each object's host phrase.
    let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
    let mut asks: Vec<Option<dob::Host>> = vec![None; found.len()];
    for (i, f) in found.iter().enumerate() {
        let Some(h) = f
            .keynote
            .as_ref()
            .filter(|_| f.how == How::Keynote)
            .and_then(|(_, t)| dob::note_objects(t).into_iter().find(|n| n.class.kind == f.kind))
            .and_then(|n| n.host)
        else {
            continue;
        };
        let own = room_of(&f.level, f.at);
        for (j, e) in hosts.iter().enumerate() {
            let dd = (e.at - f.at).len();
            if dd <= reach
                && same_level_name(&e.level, &f.level)
                && dob::names_host(&h.words, &e.have)
                && own.is_none_or(|ri| e.room_at == Some(ri))
                && pairs.len() < 400_000
            {
                pairs.push((dd, i, j));
            }
        }
        if let Some(a) = asks.get_mut(i) {
            *a = Some(h);
        }
    }
    let paired = dob::pair_nearest(pairs, found.len(), &(0..hosts.len()).collect::<Vec<_>>());
    let mut moved = 0;
    for ((f, j), h) in found.iter_mut().zip(paired).zip(asks) {
        let (Some(j), Some(h)) = (j, h) else { continue };
        let (Some(e), Some(class)) = (hosts.get(j), dob::class_by_kind(&f.kind)) else { continue };
        let (at, bottom) = at_host(e, &h.place, h.offset_in, class, upf);
        f.at = at;
        f.bottom_ft = bottom;
        f.host = e.label.clone();
        f.host_connects = e.outlet;
        moved += 1;
    }
    moved
}

/// A model element a note can put a class's object at: the outlet a wireless access point goes
/// over, the door a door-ajar box goes above (fix-note-device-per-instance).
pub(super) struct HostEl {
    /// Its kind's and type's words, upper case.
    pub(super) have: Vec<String>,
    /// What it is, for the object's basis (`low voltage outlet TV (1A2B)`).
    pub(super) label: String,
    pub(super) level: String,
    pub(super) at: cadaddy_geom::Vec2,
    /// Its centre and its top above its floor, inches, where the model says.
    pub(super) centre_in: Option<f64>,
    pub(super) top_in: Option<f64>,
    /// The way a wall device's face looks (an object beside it goes along its wall).
    pub(super) normal: Option<cadaddy_geom::Vec2>,
    /// A low-voltage outlet: the data connection of an object set over it.
    pub(super) outlet: bool,
    /// The room it is in ([`host_room`]), an index of the step's rooms.
    pub(super) room_at: Option<usize>,
}

/// The room (an index of `rooms`: level, name, outline) a host on `level` at `at` is in: the one
/// its own `room` property names (its words in the room's name), else the one holding it, else
/// the nearest within `margin` (a wall device stands in its wall, just outside the room's outline).
pub(super) fn host_room(
    level: &str,
    at: cadaddy_geom::Vec2,
    prop: &str,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
    margin: f64,
) -> Option<usize> {
    use super::doc_objects::words;
    let on = |l: &str| same_level_name(l, level);
    let want = words(prop);
    if !want.is_empty()
        && let Some(i) = rooms.iter().position(|(l, n, o)| {
            let have = words(n);
            on(l) && o.len() >= 3 && want.iter().all(|w| have.contains(w))
        })
    {
        return Some(i);
    }
    let edge = |o: &[cadaddy_geom::Vec2]| {
        o.iter()
            .zip(o.iter().cycle().skip(1))
            .map(|(a, b)| {
                let ab = *b - *a;
                let l2 = ab.dot(ab);
                let t = if l2 > 1e-12 { ((at - *a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
                (at - (*a + ab * t)).len()
            })
            .fold(f64::INFINITY, f64::min)
    };
    // (inside: the smallest room holding it first; else the nearest edge within the margin)
    let mut best: Option<(f64, usize)> = None;
    for (i, (_, _, o)) in rooms.iter().enumerate().filter(|(_, (l, _, o))| on(l) && o.len() >= 3) {
        let dd = if cadaddy_geom::point_in_polygon(o, at) { -1.0 / cadaddy_geom::shoelace(o).abs().max(1e-9) } else { edge(o) };
        if dd <= margin && best.is_none_or(|(b, _)| dd < b) {
            best = Some((dd, i));
        }
    }
    best.map(|(_, i)| i)
}

/// The model's elements a note's host can be ([`HostEl`]): every element the build made but the
/// building's parts and runs (the rules' `host_not_kinds`), with its words and its height.
pub(super) fn model_hosts(
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    upf: f64,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
) -> Vec<HostEl> {
    use super::doc_objects as dob;
    let r = dob::rules();
    let cap = r.max_hosts.clamp(1, 200_000);
    let number = |t: String| t.split_whitespace().next().and_then(|x| x.trim_end_matches('"').parse::<f64>().ok()).filter(|v| v.is_finite());
    let mut out = Vec::new();
    for e in d.model.iter().take(2_000_000) {
        if out.len() >= cap {
            break;
        }
        if super::wallgen::made_as(e).is_none() {
            continue;
        }
        let Some(kind) = super::elemprops::element_kind(e) else { continue };
        let kind = super::elemprops::reported_kind(e, kind).as_str().to_ascii_lowercase();
        if dob::is_run_kind(&kind) || r.host_not_kinds.iter().any(|k| k.eq_ignore_ascii_case(&kind)) {
            continue;
        }
        let Some(level) = super::elemprops::level_of(e) else { continue };
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let ps = cadaddy_doc::props::read(&e.common.xdata);
        let text = |k: &str| ps.get(k).map(|p| p.text()).unwrap_or_default();
        let ty: Vec<String> = ["type", key::DEVICE_TYPE, "description", "fixture_description", "legend", "name", key::TYPE_MARK]
            .iter()
            .map(|k| text(k))
            .filter(|t| !t.trim().is_empty())
            .collect();
        let said = format!("{} {}", kind.replace('_', " "), ty.join(" "));
        // Its height: the model's mounting height (a device's centre), a door's head; else its body's.
        let mut centre_in = number(text(key::MOUNT_HEIGHT)).or_else(|| number(text("height_aff")));
        let mut top_in = match kind.as_str() {
            "door" => number(text("height")),
            _ => centre_in.map(|c| c + number(text("faceplate_h")).unwrap_or(4.5) / 2.0),
        };
        if centre_in.is_none()
            && top_in.is_none()
            && let cadaddy_doc::EntityKind::Mesh(m) = &e.kind
        {
            let elevation = sp.level(&level).map_or(0.0, |l| l.elevation_ft);
            let zs = m.vertices.iter().take(200_000).map(|v| v.z).filter(|z| z.is_finite());
            let (lo, hi) = zs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
            let (lo_in, hi_in) = ((lo / upf - elevation) * 12.0, (hi / upf - elevation) * 12.0);
            if lo_in.is_finite() && hi_in.is_finite() && lo_in >= -6.0 && hi_in <= 40.0 * 12.0 {
                centre_in = Some((lo_in + hi_in) / 2.0);
                top_in = Some(hi_in);
            }
        }
        let normal = text("face_normal").split_once(',').and_then(|(x, y)| {
            let v = cadaddy_geom::Vec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?);
            (v.is_finite() && v.len() > 0.5).then_some(v)
        });
        let at = b.center() - super::bspec::stacked_by(e);
        let room_at = host_room(&level, at, &text(key::ROOM), rooms, r.host_room_margin_ft.max(0.0) * upf);
        out.push(HostEl {
            have: dob::words(&said),
            label: format!("{} ({})", said.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase(), e.handle.hex()),
            level,
            at,
            centre_in,
            top_in,
            normal,
            outlet: super::conduitroute::lv::is_outlet(&said),
            room_at,
        });
    }
    out
}

/// Where an object of `class` goes at its host by the note's relation (`place`: `on`, `at`,
/// `above`, `below`, `beside`) and distance (`offset_in`, else the rules'): its plan point and
/// its bottom above the floor (feet); `None` for the bottom when the host's height isn't known
/// (the class's own mounting then).
pub(super) fn at_host(
    h: &HostEl,
    place: &str,
    offset_in: Option<f64>,
    class: &super::doc_objects::Class,
    upf: f64,
) -> (cadaddy_geom::Vec2, Option<f64>) {
    let r = super::doc_objects::rules();
    let tall = class.size_in[2].max(0.1);
    let off = offset_in.unwrap_or(r.host_offset_in).clamp(0.0, 120.0);
    let feet = |v: f64| Some((v / 12.0).max(0.0)).filter(|f| f.is_finite());
    match place {
        "above" => (h.at, h.top_in.or(h.centre_in).and_then(|t| feet(t + off))),
        "below" => {
            let under = h.centre_in.map(|c| c - (h.top_in.unwrap_or(c) - c).abs());
            (h.at, under.and_then(|u| feet(u - off - tall)))
        }
        "beside" => {
            let along = h.normal.map_or(cadaddy_geom::Vec2::new(1.0, 0.0), |n| cadaddy_geom::Vec2::new(-n.y, n.x) / n.len());
            let step = (off + class.size_in[0].max(0.0) / 2.0 + 2.0) / 12.0 * upf;
            (h.at + along * step, h.centre_in.and_then(|c| feet(c - tall / 2.0)))
        }
        _ => (h.at, h.centre_in.and_then(|c| feet(c - tall / 2.0))),
    }
}

/// A keynote a typical room's view marks, calling for one object ([`typical_keynote_objects`]).
pub(super) struct TypicalKeyMark {
    pub(super) class: &'static super::doc_objects::Class,
    pub(super) num: String,
    pub(super) text: String,
    pub(super) via: &'static str,
}

/// The objects a keynote calls for at its marker in a typical room's view (an enlarged unit plan's
/// `PROVIDE 30A 120V RECEPTACLE FOR RANGE` by its kitchenette, Q6547): each marker laid into every
/// room of the view's type ([`lay_into_typical_rooms`]), one object a room, at the marker there, on
/// the room's level, as the view's devices are stamped. A note over every one there is (`ALL …`)
/// calls for none; a class counts on the sheets its trade tags it on.
pub(super) fn typical_keynote_objects(d: &cadaddy_doc::Drawing, job: &GuidedJob) -> Vec<super::doc_objects::Found> {
    use super::doc_objects::{self as dob, Found, How};
    use super::keynotes;
    let named = |text: &str| dob::note_objects(text).into_iter().find(|x| !x.all);
    let has =
        |texts: &[cadaddy_mepfix::sheet_facts::TextItem]| keynotes::lists(texts).iter().any(|l| l.notes.iter().any(|n| named(&n.text).is_some()));
    let marks = |sub: &cadaddy_doc::Drawing, texts: &[cadaddy_mepfix::sheet_facts::TextItem]| -> Vec<ViewMark<TypicalKeyMark>> {
        let lists = keynotes::lists(texts);
        let (segs, boxes, rounds) = keynote_marker_shapes(sub, texts);
        let mut out = Vec::new();
        for (li, list) in lists.iter().enumerate() {
            for (num, at) in keynotes::owned_tags(texts, &segs, &boxes, &rounds, &lists, li) {
                let Some(n) = list.notes.iter().find(|n| n.number == num) else { continue };
                let Some(x) = named(&n.text) else { continue };
                let at = cadaddy_geom::Vec2::new(at[0], at[1]);
                let text = n.text.chars().take(KEYNOTE_TEXT_CHARS).collect();
                out.push(ViewMark { view_at: at, at, what: TypicalKeyMark { class: x.class, num, text, via: x.via } });
            }
        }
        out
    };
    let cap = dob::rules().max_elements.max(1);
    let k_in = super::perceive::units_per_inch(d);
    let mut found: Vec<Found> = Vec::new();
    lay_into_typical_rooms(
        d,
        job,
        TYPICAL_MARKER_MARGIN,
        &has,
        &marks,
        &mut |m: &ViewMark<TypicalKeyMark>, sheet: &str, title: &str, ri: usize, room: &JobRoom, q| {
            let k = &m.what;
            if found.len() >= cap || !dob::tagged_on(k.class, &cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(sheet))) {
                return;
            }
            let (name, level, outline, number) = room;
            let q = into_own_room(q, outline, 6.0 * k_in);
            found.push(Found {
                kind: k.class.kind.clone(),
                how: How::Keynote,
                sheet: sheet.to_string(),
                enlarged: true,
                level: level.clone(),
                meaning: k.text.clone(),
                source: format!("{sheet} keynote {}", k.num),
                at: q,
                keynote: Some((k.num.clone(), k.text.clone())),
                via: k.via.to_string(),
                via_source: if k.via.is_empty() { String::new() } else { format!("{sheet} keynote {}: {}", k.num, k.text) },
                typical: format!("{sheet} {title}, room {}", stamped_room(name, number, ri)),
                room: stamped_room(name, number, ri),
                ..Found::default()
            });
        },
    );
    found
}

/// The most review items one build asks for notes whose count isn't the plans'.
pub(super) const MAX_NOTE_COUNT_RFIS: usize = 50;

/// A level's plan region when it is a place in the building: finite, with area, and not a
/// placeholder far off every sheet (the no-plan region a level only the MEP plans give takes, an
/// empty extent) (Q6290).
pub(super) fn plan_region_of(g: Option<[f64; 4]>) -> Option<[f64; 4]> {
    g.filter(|r| r.iter().all(|v| v.is_finite() && v.abs() <= 1.0e8) && r[0] != r[2] && r[1] != r[3])
}

/// The panel and circuit a note names (`… CIRCUIT LA-12`, `PANEL LA CKT 9`), by the panel
/// schedules' names.
pub(super) fn circuit_of(text: &str, panels: &[String]) -> Option<(String, String)> {
    super::dampers::circuit_in(text, panels).filter(|(p, c)| !p.is_empty() && !c.is_empty())
}

pub(super) fn attribute_texts(d: &cadaddy_doc::Drawing) -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= 400_000 {
            break;
        }
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
        for a in ins.attribs.iter().take(64).filter(|a| !a.invisible) {
            let (value, at, h, rot) = (a.text.value.trim().to_string(), a.text.insert.xy(), a.text.height, a.text.rotation);
            if value.is_empty() || !at.is_finite() || !(h.is_finite() && h > 0.0) {
                continue;
            }
            out.push(cadaddy_mepfix::sheet_facts::TextItem { value, at, height: h, rotation: if rot.is_finite() { rot } else { 0.0 } });
        }
    }
    out
}

/// The texts in the blocks inserted on a drawing (a PDF import makes each drawing repeated on a
/// page a block: a damper tag drawn three times is one), where each insert puts them.
pub(super) fn block_texts(d: &cadaddy_doc::Drawing) -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
    use cadaddy_geom::Vec2;
    let mut out = Vec::new();
    for e in d.model.iter() {
        if out.len() >= 200_000 {
            break;
        }
        let cadaddy_doc::EntityKind::Insert(ins) = &e.kind else { continue };
        let Some(b) = d.block(&ins.block) else { continue };
        if b.entities.len() > 400 {
            continue;
        }
        let m = ins.transform(b.base.xy());
        for be in b.entities.iter() {
            let (value, at, height, rotation) = match &be.kind {
                cadaddy_doc::EntityKind::Text(t) => (t.value.trim().to_string(), t.insert.xy(), t.height, t.rotation),
                cadaddy_doc::EntityKind::MText(t) => (t.contents.trim().to_string(), t.insert.xy(), t.height, t.rotation),
                _ => continue,
            };
            if value.is_empty() || !at.is_finite() || !(height.is_finite() && height > 0.0) {
                continue;
            }
            let rot = if rotation.is_finite() { rotation } else { 0.0 };
            let p = m.apply(at);
            let up = m.apply(at + Vec2::new(-rot.sin(), rot.cos()) * height) - p;
            let along = m.apply(at + Vec2::new(rot.cos(), rot.sin())) - p;
            let h = up.len();
            if !(p.is_finite() && h.is_finite() && h > 0.0) {
                continue;
            }
            out.push(cadaddy_mepfix::sheet_facts::TextItem { value, at: p, height: h, rotation: along.y.atan2(along.x) });
        }
    }
    out
}

/// A floor built with at least this many walls is a real floor plan's worth of them ...
pub(super) const FEW_OPENINGS_MIN_WALLS: u64 = 50;
/// ... and one with fewer than a door or window per this many walls has its openings drawn on a
/// plan the build didn't read: a building's rooms have doors (a floor of rooms has about one per
/// five walls), its outside walls windows.
pub(super) const WALLS_PER_OPENING: u64 = 25;

/// A job finding for each level `model.build` (its `openings_by_level`) built with many walls and
/// almost no doors or windows: the plan it was built from draws few (another trade's plan, a
/// framing plan), or its swings weren't read. Says whether the level has an architectural floor
/// plan in the set as read, and how many pages classify couldn't identify (where it may be).
/// What the build made of the doors' hardware, the furniture and the casework (Q6835): read and
/// built counts, and why a part has none.
pub fn furnishings_summary(built: &Value) -> Value {
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let hw = &built["tradeChecks"]["doorHardware"];
    let doors = n(&hw["doors"]);
    let items = n(&hw["items_from_sets"]) + n(&hw["items_trade_practice"]);
    let hw_why = if doors == 0 {
        "no doors built"
    } else if n(&hw["sets_read"]) == 0 {
        "no hardware set read from the documents (no hardware schedule or specification sets given or found): every door took the trade-practice set, inferred, asked as an RFI"
    } else if n(&hw["trade_practice_set"]) > 0 {
        "some doors have no set the documents read give them: those took the trade-practice set, inferred, asked as an RFI"
    } else {
        ""
    };
    let part = |v: &Value, none: &str| {
        let (read, built_n) = (n(&v["read"]), n(&v["built"]));
        let why = if built_n > 0 {
            String::new()
        } else if v.is_null() {
            "not built: the build has no such step".to_string()
        } else {
            let notes: Vec<String> = v["notes"].as_array().into_iter().flatten().filter_map(Value::as_str).take(2).map(str::to_string).collect();
            if notes.is_empty() { none.to_string() } else { format!("{none}; {}", notes.join("; ")) }
        };
        json!({"read": read, "built": built_n, "repeated": n(&v["repeated"]), "why_none": why})
    };
    json!({
        "door_hardware": {
            "doors": doors, "sets_read": n(&hw["sets_read"]), "items_built": items,
            "set_by_door_list": n(&hw["set_by_door_list"]), "set_by_door_schedule": n(&hw["set_by_door_schedule"]),
            "set_by_size": n(&hw["set_by_size"]), "trade_practice_set": n(&hw["trade_practice_set"]), "why": hw_why,
        },
        "furniture": part(&built["furniture"], "no furniture read: none drawn as a furniture block, on a furniture layer, labelled, or in a room's linework at a furniture size"),
        "casework": part(&built["casework"], "no casework read from the plans or their casework schedule"),
    })
}

/// [`furnishings_summary`] as the job's progress line.
pub(super) fn furnishings_line(f: &Value) -> String {
    let hw = &f["door_hardware"];
    let part = |name: &str, v: &Value| {
        let why = v["why_none"].as_str().filter(|w| !w.is_empty()).map(|w| format!(" ({w})")).unwrap_or_default();
        format!("{name} read {} built {}{why}", v["read"], v["built"])
    };
    let hw_why = hw["why"].as_str().filter(|w| !w.is_empty()).map(|w| format!(" ({w})")).unwrap_or_default();
    format!(
        "  door hardware: {} doors, {} sets read, {} items built (set by door list {}, by door schedule {}, by size {}, trade practice {}){hw_why}; {}; {}",
        hw["doors"],
        hw["sets_read"],
        hw["items_built"],
        hw["set_by_door_list"],
        hw["set_by_door_schedule"],
        hw["set_by_size"],
        hw["trade_practice_set"],
        part("furniture", &f["furniture"]),
        part("casework", &f["casework"])
    )
}

/// The structural sheets' header schedule and opening details (Q6741), read off the set's
/// structural sheets that aren't plans (their typical details and schedules) and kept in the
/// spec's trades (`trades.headers`) for the framing layout.
/// The structural sheets' texts it read are handed on (the shear walls' schedules are on them too).
pub(super) fn header_documents_step(s: &mut Session, job: &GuidedJob) -> Result<Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)>> {
    let t = web_time::Instant::now();
    let r = super::tradeatoms::Rules::default();
    let mut docs = super::tradeatoms::headers::Docs::default();
    // The sections' typical framing details (Q6789), off the same sheets.
    let mut sections = super::tradeatoms::sections::Docs::default();
    let mut read = 0usize;
    let mut pages = Vec::new();
    for disc in cadaddy_mepfix::wordrules::words("sheets.header_disciplines") {
        for (number, d) in non_plan_pages(job, disc) {
            read += 1;
            let texts = cadaddy_mepfix::sheet_facts::texts(&d);
            if docs.schedule.is_none() {
                docs.schedule = super::tradeatoms::headers::read_schedule(&texts, &number, &r);
            }
            docs.details.extend(super::tradeatoms::headers::read_details(&texts, &number, &r, &guest_room_name));
            sections.details.extend(super::tradeatoms::sections::read_details(&texts, &number, &r));
            pages.push((number, texts));
        }
    }
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(pages) };
    let rows: usize = docs.schedule.iter().flat_map(|x| &x.columns).map(|c| c.rows.len()).sum();
    progress_line(&format!(
        "  opening headers from the structural sheets ({read} read): {}; {} detail(s) naming a header{} ({:.1} s)",
        docs.schedule.as_ref().map_or_else(
            || "no header schedule".to_string(),
            |x| format!(
                "{} ({} column(s): {}; {rows} rows)",
                x.source,
                x.columns.len(),
                x.columns.iter().map(|c| c.wall.clone().unwrap_or_else(|| "every wall".into())).collect::<Vec<_>>().join(", ")
            )
        ),
        docs.details.len(),
        if docs.details.is_empty() {
            String::new()
        } else {
            format!(": {}", docs.details.iter().map(|d| format!("{} ({})", d.source, d.beam.text)).collect::<Vec<_>>().join("; "))
        },
        t.elapsed().as_secs_f64()
    ));
    // The framing plans' notes naming a hanger at a beam (Q6789): off the job's drawing, which
    // keeps the plans (their sheets' spans of it).
    let mut plans_read = 0usize;
    for disc in cadaddy_mepfix::wordrules::words("sheets.header_disciplines") {
        let spans: Vec<&SheetSpan> = job
            .sheet_spans
            .iter()
            .filter(|sp| cadaddy_mepfix::sheet_facts::discipline_of(&sheet_key(&sp.sheet)).eq_ignore_ascii_case(disc))
            .collect();
        let Ok(d) = s.doc() else { break };
        for sp in spans.into_iter().take(MAX_PAGES_READ_AGAIN * 4) {
            plans_read += 1;
            let texts: Vec<cadaddy_mepfix::sheet_facts::TextItem> = d
                .model
                .iter()
                .filter(|e| (sp.lo..sp.hi).contains(&e.handle.0))
                .filter_map(|e| {
                    let (value, at, height, rotation) = match &e.kind {
                        cadaddy_doc::EntityKind::Text(t) => (t.value.clone(), t.insert.xy(), t.height, t.rotation),
                        cadaddy_doc::EntityKind::MText(t) => (t.contents.clone(), t.insert.xy(), t.height, t.rotation),
                        _ => return None,
                    };
                    (at.is_finite() && height.is_finite() && height > 0.0).then(|| cadaddy_mepfix::sheet_facts::TextItem {
                        value: value.trim().to_string(),
                        at,
                        height,
                        rotation: if rotation.is_finite() { rotation } else { 0.0 },
                    })
                })
                .take(MAX_SECTION_NOTE_TEXTS)
                .collect();
            sections.notes.extend(super::tradeatoms::sections::read_notes(&texts, &sp.sheet, &r));
        }
    }
    let laid: Vec<&super::tradeatoms::sections::Detail> = sections.by_condition().collect();
    progress_line(&format!(
        "  framing details from the structural sections: {} detail(s) with parts read; {} laid in by their condition{}; beam hanger {} ({plans_read} framing plan(s) read)",
        sections.details.len(),
        laid.len(),
        if laid.is_empty() {
            String::new()
        } else {
            format!(
                ": {}",
                laid.iter()
                    .map(|d| format!("{} ({})", d.source, d.parts.iter().map(|p| p.item()).collect::<Vec<_>>().join(", ")))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        },
        sections.beam_hanger().map_or_else(|| "named by no plan note".to_string(), |(p, src)| format!("{} ({src})", p.item()))
    ));
    docs.store(&mut sp);
    sections.store(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(pages)
}

/// The shear walls the structural sheets give (Q6790): the shear wall schedule, the anchor
/// schedule and the wall sheathing note off the structural sheets (`pages`: those that aren't
/// plans, as read for the headers; the plans' own texts too), and each framing plan's shear wall
/// and hold-down tags (texts that are the schedules' marks) put onto its levels' plans by `place`;
/// kept in the spec (`trades.shear`) for the framing layout.
/// Most structural plan views the shear walls' step reads.
pub(super) const MAX_STRUCTURAL_PLANS: usize = 40;

pub(super) fn shear_documents_step(
    s: &mut Session,
    job: &GuidedJob,
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
    mut pages: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)>,
) -> Result<()> {
    use super::tradeatoms::shear;
    let t = web_time::Instant::now();
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let r = super::tradeatoms::Rules::default();
    let discs = cadaddy_mepfix::wordrules::words("sheets.header_disciplines");
    let refs: Vec<super::printmep::SheetRef> =
        job_sheet_refs(job).into_iter().filter(|x| discs.iter().any(|d| d.eq_ignore_ascii_case(&x.discipline)) && x.is_plan()).collect();
    // Each structural plan's texts (its whole sheet: a schedule beside its plan view), read once
    // per sheet for all its views.
    let mut plans: Vec<(super::printmep::SheetRef, usize)> = Vec::new();
    let mut sheet_texts: Vec<Vec<cadaddy_mepfix::sheet_facts::TextItem>> = Vec::new();
    {
        let d = s.doc()?;
        let mut seen: Vec<(String, [i64; 4])> = Vec::new();
        for x in refs.into_iter().take(MAX_STRUCTURAL_PLANS) {
            let key = (x.number.clone(), x.rect.map(|v| v.round() as i64));
            let i = match seen.iter().position(|k| *k == key) {
                Some(i) => i,
                None => {
                    let whole = super::printmep::SheetRef { view: None, ..x.clone() };
                    let sub = super::printmep::sheet_drawing(d, &whole);
                    // A tag the import made a symbol's attribute (a mark printed again and again)
                    // is read with the sheet's own lettering.
                    let mut texts = cadaddy_mepfix::sheet_facts::texts_with_tags(&sub);
                    texts.extend(block_texts(&sub));
                    pages.push((x.number.clone(), texts.clone()));
                    seen.push(key);
                    sheet_texts.push(texts);
                    sheet_texts.len() - 1
                }
            };
            plans.push((x, i));
        }
    }
    let (mut docs, boxes) = shear::read_sheets(&pages, &r);
    let (mut unplaced, mut off_plan) = (0usize, 0usize);
    // What each structural plan gave (for the job's log).
    let mut read_on: Vec<String> = Vec::new();
    if docs.schedule.is_some() || !docs.anchors.is_empty() {
        // Each sheet once, its marks put on every building level its views are of (a view the
        // set misreads, such as a part of the plan taken for an enlarged view of no level, still
        // lies on the sheet's plan: the placer says where).
        for (i, texts) in sheet_texts.iter().enumerate() {
            let views: Vec<&super::printmep::SheetRef> = plans.iter().filter(|p| p.1 == i).map(|p| &p.0).collect();
            let Some(first) = views.first() else { continue };
            let mut codes: Vec<String> = Vec::new();
            for x in views.iter().filter(|x| x.builds()) {
                for l in std::iter::once(&x.level).chain(&x.levels) {
                    if super::printmep::building_level(l) && !codes.iter().any(|c| c.eq_ignore_ascii_case(l)) {
                        codes.push(l.clone());
                    }
                }
            }
            if codes.is_empty() {
                read_on.push(format!("{} {} (level {:?}: not a building level's plan)", first.number, first.kind, first.level));
                continue;
            }
            let (mut found, mut in_view, mut put) = (0usize, 0usize, 0usize);
            let mine: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)> = boxes.iter().filter(|b| b.0 == first.number).map(|b| (b.1, b.2)).collect();
            let rects: Vec<[f64; 4]> = views.iter().map(|x| x.view.unwrap_or(x.rect)).collect();
            let inside = |p: cadaddy_geom::Vec2| {
                rects.iter().any(|[x0, y0, x1, y1]| p.x >= x0.min(*x1) && p.x <= x0.max(*x1) && p.y >= y0.min(*y1) && p.y <= y0.max(*y1))
            };
            for (mark, holdown, at) in shear::plan_marks(texts, &docs, &mine) {
                found += 1;
                if !inside(at) {
                    continue;
                }
                in_view += 1;
                for code in &codes {
                    let level = super::printmep::level_name(code);
                    let Some(sim) = place.and_then(|p| p([at.x, at.y], &level)) else {
                        unplaced += 1;
                        continue;
                    };
                    let on = sim.apply([at.x, at.y]);
                    let by_region = sp.levels.iter().find(|l| {
                        l.region
                            .is_some_and(|g| on[0] >= g[0].min(g[2]) && on[0] <= g[0].max(g[2]) && on[1] >= g[1].min(g[3]) && on[1] <= g[1].max(g[3]))
                    });
                    let Some(lv) = by_region.or_else(|| sp.levels.iter().find(|l| same_level_name(&l.name, &level))) else {
                        off_plan += 1;
                        continue;
                    };
                    let tag = shear::Tag { level: lv.name.clone(), mark: mark.clone(), at: on, sheet: first.number.clone() };
                    let list = if holdown { &mut docs.holdowns } else { &mut docs.tags };
                    if !list.iter().any(|o| o.level == tag.level && o.mark == tag.mark && (o.at[0] - on[0]).hypot(o.at[1] - on[1]) < 1.0) {
                        list.push(tag);
                        put += 1;
                    }
                }
            }
            read_on.push(format!("{} {} on {}: {found} marks, {in_view} in its views, {put} placed", first.number, first.kind, codes.join("/")));
        }
    }
    let per_level = |list: &[shear::Tag]| -> String {
        let mut m: BTreeMap<&str, usize> = BTreeMap::new();
        for x in list {
            *m.entry(x.level.as_str()).or_default() += 1;
        }
        if m.is_empty() { "none".to_string() } else { m.iter().map(|(l, n)| format!("{l} {n}")).collect::<Vec<_>>().join(", ") }
    };
    progress_line(&format!(
        "  shear walls from the structural sheets ({} read): {}; anchors {}; wall sheathing note {}; shear wall tags placed {}; hold-down tags placed {}{}{} ({:.1} s)",
        pages.len(),
        docs.schedule.as_ref().map_or_else(|| "no shear wall schedule".to_string(), |x| format!("{} ({} rows)", x.source, x.rows.len())),
        if docs.anchors.is_empty() { "none".to_string() } else { format!("{} ({} marks)", docs.anchor_source, docs.anchors.len()) },
        docs.panel.as_ref().map_or_else(|| "none".to_string(), |p| format!("{}\" ({})", p.0, p.1)),
        per_level(&docs.tags),
        per_level(&docs.holdowns),
        if unplaced + off_plan > 0 {
            format!("; {unplaced} not put onto a level's plan (no registration), {off_plan} off every level's plan")
        } else {
            String::new()
        },
        if read_on.is_empty() { String::new() } else { format!(" [{}]", read_on.join("; ")) },
        t.elapsed().as_secs_f64()
    ));
    docs.store(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(())
}

/// The layer values the set's legends and typical details state (Q6780), read off the sections,
/// details, legends and schedules of the disciplines the rules name and kept in the spec's trades
/// (`trades.layer_docs`) for the trades' layout; and, off the same sheets and the job's approved
/// window submittals, each window's frame depth and installed plane (Q6828, `trades.window_frames`)
/// for the windows' bodies.
pub(super) fn layer_documents_step(s: &mut Session, job: &GuidedJob) -> Result<()> {
    let t = web_time::Instant::now();
    let r = super::tradeatoms::Rules::default();
    let disciplines = r.words("layer_docs.disciplines");
    let kinds: Vec<String> = r.words("layer_docs.sheet_kinds").iter().map(|k| k.to_ascii_lowercase()).collect();
    let titles = r.words("layer_docs.title_words");
    let cap = r.num("layer_docs.max_pages", 40.0).clamp(0.0, 200.0) as usize;
    let rank = |_: &str, d: &str, kind: &str, title: &str| {
        let up = title.to_ascii_uppercase();
        (disciplines.iter().any(|x| x.eq_ignore_ascii_case(d))
            && (kinds.iter().any(|k| kind.contains(k.as_str())) || titles.iter().any(|w| up.contains(w.as_str()))))
        .then_some(0u8)
    };
    let mut docs = super::tradeatoms::details::LayerDocs::default();
    // The window details on the same sheets and the approved window submittals: each window's
    // frame depth and the plane it is set at (Q6828).
    let marks = super::bspec::current(s, "bim_build").map(|(sp, _)| super::wallgen::winframe::window_marks(&sp)).unwrap_or_default();
    let mut frames = super::wallgen::winframe::WindowFrames::default();
    let mut read = 0usize;
    for (number, d) in sheet_pages_ranked(job, &rank, false, cap, &BTreeSet::new()) {
        read += 1;
        let texts = cadaddy_mepfix::sheet_facts::texts(&d);
        docs.extend(super::tradeatoms::details::read(&texts, &number, &r));
        frames.extend(super::wallgen::winframe::read_sheet(&texts, &number, &marks));
    }
    frames.extend(super::wallgen::winframe::read_submittals(&job.submittals, &marks));
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    progress_line(&format!(
        "  layer values from the legends and typical details ({read} sheets read): {}; {} ({:.1} s)",
        docs.summary(),
        frames.summary(),
        t.elapsed().as_secs_f64()
    ));
    docs.store(&mut sp);
    frames.store(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(())
}

/// The notes that call for an item at every exposed corner (Q6869: `PROVIDE … CORNER GUARDS AT
/// ALL EXPOSED CORNERS`) and for a rail on the walls of a room type (Q6914: `BUMPER ON WALLS IN
/// CORRIDOR`), read off the plans of the disciplines the rules name (each plan's note covers its
/// levels; a finish plan's general notes also the floors no finish plan is drawn for) and off
/// their sheets that aren't plans (a general sheet's covers every level), and kept in the spec
/// (`trades.corner_notes`, `trades.wall_notes`; Q6937 the blocking notes, `trades.blocking_notes`, for
/// the framing) for the specialties' layout. Read every run (a
/// resumed job's spec may predate the reader).
pub(super) fn corner_documents_step(s: &mut Session, job: &GuidedJob) -> Result<()> {
    use super::tradeatoms::{corners, mountblock, wallnotes};
    let t = web_time::Instant::now();
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let r = super::tradeatoms::Rules::default();
    let discs = r.words("specialties.corner_note_disciplines");
    let is_disc = |d: &str| discs.iter().any(|x| x.eq_ignore_ascii_case(d));
    let finish_words = r.words("specialties.wall_rail_finish_plan_words");
    let is_finish_plan = |title: &str| {
        let t = title.to_ascii_uppercase();
        finish_words.iter().any(|w| t.contains(w.as_str()))
    };
    let mut docs = corners::Docs::default();
    let mut rails = wallnotes::Docs::default();
    // And the notes calling for blocking behind what hangs on the walls (Q6937).
    let mut blocking = mountblock::Notes::default();
    // The levels the set's finish plans are of.
    let mut finish_levels: Vec<String> = Vec::new();
    let (mut plans, mut others) = (0usize, 0usize);
    // Each plan sheet once (its views share its notes), its notes over every building level its
    // views are of.
    {
        let d = s.doc()?;
        let refs: Vec<super::printmep::SheetRef> = job_sheet_refs(job).into_iter().filter(|x| is_disc(&x.discipline) && x.is_plan()).collect();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for x in refs.iter().take(MAX_STRUCTURAL_PLANS * 4) {
            if !seen.insert(x.number.to_ascii_uppercase()) {
                continue;
            }
            let mut levels: Vec<String> = Vec::new();
            for v in refs.iter().filter(|v| v.number.eq_ignore_ascii_case(&x.number) && v.builds()) {
                for code in std::iter::once(&v.level).chain(&v.levels) {
                    if !super::printmep::building_level(code) {
                        continue;
                    }
                    let name = super::printmep::level_name(code);
                    let level = sp.levels.iter().find(|l| same_level_name(&l.name, &name)).map_or(name, |l| l.name.clone());
                    if !levels.iter().any(|l| l.eq_ignore_ascii_case(&level)) {
                        levels.push(level);
                    }
                }
            }
            if levels.is_empty() {
                continue;
            }
            let whole = super::printmep::SheetRef { view: None, ..x.clone() };
            let sub = super::printmep::sheet_drawing(d, &whole);
            let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
            plans += 1;
            docs.extend(corners::read_notes(&x.number, &levels, &texts, &r));
            let finish_plan = x.kind == "plan" && is_finish_plan(&x.title);
            if finish_plan {
                for l in &levels {
                    if !finish_levels.iter().any(|f| f.eq_ignore_ascii_case(l)) {
                        finish_levels.push(l.clone());
                    }
                }
            }
            rails.extend(wallnotes::read_notes(&x.number, &levels, finish_plan, &texts, &r));
            blocking.extend(mountblock::read_notes(&x.number, &levels, &texts, &r));
        }
    }
    // The general sheets and the disciplines' other sheets: every level.
    let cap = r.num("specialties.corner_note_max_pages", 12.0).clamp(0.0, 60.0) as usize;
    let rank = |_: &str, d: &str, _: &str, _: &str| is_disc(d).then_some(0u8);
    for (number, d) in sheet_pages_ranked(job, &rank, false, cap, &BTreeSet::new()) {
        others += 1;
        let texts = cadaddy_mepfix::sheet_facts::texts(&d);
        docs.extend(corners::read_notes(&number, &[], &texts, &r));
        rails.extend(wallnotes::read_notes(&number, &[], false, &texts, &r));
        blocking.extend(mountblock::read_notes(&number, &[], &texts, &r));
    }
    // A finish plan's general notes cover the floors no finish plan is drawn for.
    let building: Vec<String> = sp.levels.iter().filter(|l| !super::wallgen::roof_level(&sp.levels, &l.name)).map(|l| l.name.clone()).collect();
    rails.cover_undrawn_floors(&building, &finish_levels, &r.source_text("specialties.wall_rail_finish_plan_source"));
    progress_line(&format!(
        "  notes for every exposed corner and on the walls of a room type ({plans} plans, {others} other sheets read): {}; {}; {} ({:.1} s)",
        docs.summary(),
        rails.summary(),
        blocking.summary(),
        t.elapsed().as_secs_f64()
    ));
    docs.store(&mut sp);
    rails.store(&mut sp);
    blocking.store(&mut sp);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(())
}

pub(super) fn roof_documents(s: &mut Session, job: &GuidedJob) -> Result<Value> {
    let (mut sp, true) = super::bspec::current(s, "bim_build")? else { return Ok(Value::Null) };
    let roofs: Vec<String> = sp.levels.iter().filter(|l| super::wallgen::roof_level(&sp.levels, &l.name)).map(|l| l.name.clone()).collect();
    if roofs.is_empty() {
        return Ok(Value::Null);
    }
    let index_levels: Vec<Value> = job.index.as_ref().and_then(|i| i.get("levels")).and_then(Value::as_array).cloned().unwrap_or_default();
    let rect = |r: [f64; 4]| {
        cadaddy_geom::Bounds2::new(cadaddy_geom::Vec2::new(r[0].min(r[2]), r[1].min(r[3])), cadaddy_geom::Vec2::new(r[0].max(r[2]), r[1].max(r[3])))
    };
    let mut out = Vec::new();
    let mut general_deck: Option<Option<(f64, String)>> = None;
    // The truss layout among the submittals (Q6690): the trusses it draws frame the main roof
    // (the lowest roof level), not a spacing across it. Several files are one layout.
    let main_roof = roofs
        .iter()
        .min_by(|a, b| {
            let el = |n: &str| sp.level(n).map_or(f64::INFINITY, |l| l.elevation_ft);
            el(a).total_cmp(&el(b))
        })
        .cloned();
    let truss_layout = {
        let (layouts, unread) = super::trusslayout::read_files(&job.submittals);
        for (f, e) in unread.iter().take(20) {
            progress_line(&format!("  truss layout: {f} not read: {e}"));
        }
        let mut all: Option<cadaddy_walk3d::TrussLayout> = None;
        for l in layouts {
            progress_line(&format!(
                "  truss layout {}: {} plan page(s), {} drawn trusses, {} designs",
                l.doc,
                l.pages.len(),
                l.pages.iter().map(|p| p.trusses.len()).sum::<usize>(),
                l.designs.len()
            ));
            match all.as_mut() {
                None => all = Some(l),
                Some(a) => {
                    a.doc = format!("{}; {}", a.doc, l.doc).chars().take(400).collect();
                    a.pages.extend(l.pages);
                    for d in l.designs {
                        if !a.designs.iter().any(|x| x.label.eq_ignore_ascii_case(&d.label)) {
                            a.designs.push(d);
                        }
                    }
                }
            }
        }
        all
    };
    for roof in &roofs {
        let of_level =
            |r: &SheetRegion| std::iter::once(&r.level).chain(r.levels.iter()).any(|l| !l.is_empty() && level_name(l).eq_ignore_ascii_case(roof));
        let mut regions: Vec<(String, cadaddy_geom::Bounds2)> = Vec::new();
        for r in job.sheet_regions.iter().filter(|r| r.not_built.is_empty() && of_level(r)) {
            // The whole sheet inside its border: the framing notes stand beside the plan.
            let b = rect(r.area.unwrap_or(r.rect));
            if !regions.iter().any(|(n, x)| *n == r.number && *x == b) {
                regions.push((r.number.clone(), b));
            }
        }
        let mut framing = super::exterior::read_framing(s.doc()?, &regions, roof);
        if let Some(layout) = truss_layout.clone().filter(|_| main_roof.as_ref() == Some(roof)) {
            match framing.as_mut() {
                Some(f) => f.layout = Some(layout),
                None => {
                    // No note names the framing: the layout's trusses, as deep as its tallest
                    // design (else the rule's usual), at the rule's spacing for what it doesn't draw.
                    let rule = super::exterior::framing_rule();
                    let tallest = layout.designs.iter().filter_map(|d| d.height_in).fold(None, |m: Option<f64>, h| Some(m.map_or(h, |m| m.max(h))));
                    let st = |read: bool| Some(if read { cadaddy_walk3d::ValueStatus::Read } else { cadaddy_walk3d::ValueStatus::Default });
                    framing = Some(cadaddy_walk3d::RoofFraming {
                        level: roof.clone(),
                        member: "truss".into(),
                        spacing_in: rule.spacing_in,
                        depth_in: tallest.unwrap_or(rule.depth_in),
                        spacing_status: st(false),
                        depth_status: st(tallest.is_some()),
                        bearing_ft: None,
                        deck_in: None,
                        deck_status: None,
                        source: format!("truss layout {}", layout.doc.chars().take(120).collect::<String>()),
                        layout: Some(layout),
                        area_members: Vec::new(),
                    });
                }
            }
        }
        if let Some(f) = framing.as_mut() {
            // No deck on its own sheets: the structural general notes' roof deck, read once.
            if f.deck_status != Some(cadaddy_walk3d::ValueStatus::Read) {
                let deck = general_deck.get_or_insert_with(|| structural_notes_deck(job));
                super::exterior::deck_from_general_notes(f, deck.as_ref());
            }
            super::exterior::settle_deck(s.doc()?, &sp, f);
        }
        // The level's elevation (the sections' top of plate or truss bearing) is where the
        // framing bears; the roof's surface, its level's floor, is on the members and deck.
        let assembly = super::exterior::assembly_ft(framing.as_ref());
        if let Some(f) = framing.as_mut()
            && let Some(level) = sp.levels.iter_mut().find(|l| l.name.eq_ignore_ascii_case(roof))
        {
            f.bearing_ft = Some(level.elevation_ft);
            level.elevation_ft += assembly;
            sp.exterior.framing.retain(|x| !x.level.eq_ignore_ascii_case(roof));
            sp.exterior.framing.push(f.clone());
        }
        let parapets: Vec<f64> = index_levels
            .iter()
            .find(|l| l.get("name").and_then(Value::as_str).is_some_and(|n| level_name(n).eq_ignore_ascii_case(roof)))
            .and_then(|l| l.get("parapets_ft"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0).collect())
            .unwrap_or_default();
        // Each top with the facade whose elevation marks it (none: a section's), so a parapet
        // that steps keeps a top per facade; an index without them gives the tops alone.
        let tops: Vec<(f64, Option<cadaddy_walk3d::Side>)> = index_levels
            .iter()
            .find(|l| l.get("name").and_then(Value::as_str).is_some_and(|n| level_name(n).eq_ignore_ascii_case(roof)))
            .and_then(|l| l.get("parapet_tops"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        let h = t.get("height_ft").and_then(Value::as_f64).filter(|v| v.is_finite() && *v > 0.0)?;
                        let side = t.get("facade").and_then(|f| serde_json::from_value::<cadaddy_walk3d::Side>(f.clone()).ok());
                        Some((h, side))
                    })
                    .take(64)
                    .collect()
            })
            .unwrap_or_default();
        let mut parapet = Value::Null;
        if let Some(low) = parapets.first().copied()
            && sp.exterior.level_parapets(roof).next().is_none()
        {
            let h = (low - assembly).max(0.0);
            let by_facade: Vec<&(f64, Option<cadaddy_walk3d::Side>)> = tops.iter().filter(|(_, f)| f.is_some()).collect();
            if by_facade.is_empty() {
                sp.exterior.parapets.push(cadaddy_walk3d::LevelParapet { level: roof.clone(), height_ft: h, ..Default::default() });
            } else {
                for (t, f) in tops.iter() {
                    let height_ft = (t - assembly).max(0.0);
                    sp.exterior.parapets.push(cadaddy_walk3d::LevelParapet { level: roof.clone(), height_ft, facade: *f, ..Default::default() });
                }
            }
            let facades: Vec<Value> = by_facade
                .iter()
                .map(|(t, f)| json!({"facade": f.map(|f| f.name().to_ascii_lowercase()), "height_ft": ((t - assembly).max(0.0) * 100.0).round() / 100.0}))
                .collect();
            parapet = json!({
                "height_ft": (h * 100.0).round() / 100.0,
                "above_bearing_ft": parapets,
                "by_facade": facades,
                "note": if parapets.len() > 1 && by_facade.is_empty() {
                    format!("the parapet is built at its lowest top all round; the sections and elevations also mark {} above the bearing where it steps up", parapets.iter().skip(1).map(|v| cadaddy_walk3d::feet(*v)).collect::<Vec<_>>().join(", "))
                } else if parapets.len() > 1 {
                    "each facade's parapet is built at the top its elevation marks; an edge no elevation marks takes its neighbour's".to_string()
                } else {
                    String::new()
                },
            });
        }
        if framing.is_some() || !parapet.is_null() {
            out.push(json!({key::LEVEL: roof, "framing": framing, "parapet": parapet}));
        }
    }
    if out.is_empty() {
        return Ok(Value::Null);
    }
    // A trussed roof's girders bear on stud packs (Q6754): the structural sheets' girder bearing
    // detail, into the trades' facts the stud layout reads.
    let mut girder_detail = Value::Null;
    if sp.exterior.framing.iter().any(|f| f.member == "truss")
        && let Some(d) = structural_girder_detail(job)
    {
        progress_line(&format!(
            "  girder truss bearing: ({}) stud pack{} ({}: {})",
            d.studs,
            if d.continuous { ", continued down" } else { "" },
            d.sheet,
            d.quote
        ));
        girder_detail = json!({"studs": d.studs, "continuous": d.continuous, "sheet": d.sheet, "quote": d.quote});
        super::tradeatoms::store_girder_bearing_detail(&mut sp, &d);
    }
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(json!({"roofs": out, "girder_bearing": girder_detail}))
}

/// The girder bearing detail the set's structural sheets give (Q6754): their notes, details and
/// sections (not the plans), the details and typical-detail sheets first, read again from their
/// files.
pub(super) fn structural_girder_detail(job: &GuidedJob) -> Option<super::tradeatoms::GirderDetail> {
    let rank = |_: &str, discipline: &str, kind: &str, title: &str| {
        if !discipline.eq_ignore_ascii_case("s") || kind.contains("plan") {
            return None;
        }
        let t = title.to_ascii_uppercase();
        Some(if kind.contains("detail") || t.contains("DETAIL") || t.contains("TYPICAL") { 0 } else { 1 })
    };
    let pages = sheet_pages_ranked(job, &rank, true, MAX_PAGES_READ_AGAIN, &BTreeSet::new());
    let sheets: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> =
        pages.iter().map(|(n, d)| (n.clone(), cadaddy_mepfix::sheet_facts::texts(d))).collect();
    super::tradeatoms::girder_bearing_detail(&sheets)
}

/// The stud packs the set's structural sheets give (Q6792): their notes, details and sections
/// (not the plans), into the trades' facts the stud layout reads.
pub(super) fn wall_pack_documents(s: &mut Session, job: &GuidedJob) -> Result<Value> {
    let (mut sp, true) = super::bspec::current(s, "bim_build")? else { return Ok(Value::Null) };
    let rank = |_: &str, discipline: &str, kind: &str, title: &str| {
        if !discipline.eq_ignore_ascii_case("s") || kind.contains("plan") {
            return None;
        }
        let t = title.to_ascii_uppercase();
        Some(if kind.contains("detail") || t.contains("DETAIL") || t.contains("TYPICAL") { 0 } else { 1 })
    };
    let pages = sheet_pages_ranked(job, &rank, true, MAX_PAGES_READ_AGAIN, &BTreeSet::new());
    let sheets: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>)> =
        pages.iter().map(|(n, d)| (n.clone(), cadaddy_mepfix::sheet_facts::texts(d))).collect();
    let facts = super::tradeatoms::wall_pack_facts(&sheets);
    if facts.is_empty() {
        return Ok(Value::Null);
    }
    for f in facts.iter().take(12) {
        progress_line(&format!("  wall stud pack: {} [{}] ({}: {})", f.value, f.scope, f.source, f.quote));
    }
    let out = json!({"packs": facts.iter().map(super::tradeatoms::Fact::to_json).collect::<Vec<_>>()});
    super::tradeatoms::store_wall_packs(&mut sp, facts);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(out)
}

/// The roof deck the set's structural general notes give (`ROOF SHEATHING: NOMINAL 5/8"…`): the
/// structural sheets titled or typed as notes, read again from their files (the job's drawing
/// keeps the plans).
pub(super) fn structural_notes_deck(job: &GuidedJob) -> Option<(f64, String)> {
    let notes = |_: &str, discipline: &str, kind: &str, title: &str| {
        discipline.eq_ignore_ascii_case("s") && (kind.contains("note") || title.to_ascii_uppercase().contains("NOTES"))
    };
    let pages = pages_where(job, &notes);
    let texts: Vec<(String, String)> =
        pages.iter().flat_map(|(n, d)| cadaddy_mepfix::sheet_facts::texts(d).into_iter().map(move |t| (n.clone(), t.value))).collect();
    super::exterior::general_notes_deck(texts.iter().map(|(n, t)| (n.as_str(), t.as_str())))
}

/// Each framed floor's framing into the drafted spec (Q6400): the joists or floor trusses, their
/// depth and spacing as the notes on the floor's framing plans give them, by level (a building's
/// floors can be framed differently). The level's structural sheets are read first, else its
/// architectural ones; never another trade's (their notes name the joists they run between).
/// The lowest storey (on grade) and the roofs are not floors framed here. And each storey's
/// notes that say what its floor is built of (Q6408: its slab, its topping and deck), from the
/// same sheets, into the spec's floor notes. What was put in (null: nothing).
pub(super) fn floor_documents(s: &mut Session, job: &GuidedJob) -> Result<Value> {
    let (mut sp, true) = super::bspec::current(s, "bim_build")? else { return Ok(Value::Null) };
    let mut storeys: Vec<(String, f64)> = sp
        .levels
        .iter()
        .filter(|l| l.sheet.is_none() && !super::wallgen::roof_level(&sp.levels, &l.name))
        .map(|l| (l.name.clone(), l.elevation_ft))
        .collect();
    storeys.sort_by(|a, b| a.1.total_cmp(&b.1));
    let rect = |r: [f64; 4]| {
        cadaddy_geom::Bounds2::new(cadaddy_geom::Vec2::new(r[0].min(r[2]), r[1].min(r[3])), cadaddy_geom::Vec2::new(r[0].max(r[2]), r[1].max(r[3])))
    };
    let mut out = Vec::new();
    for (floor, _) in storeys.iter().skip(1).take(200) {
        let of_level =
            |r: &SheetRegion| std::iter::once(&r.level).chain(r.levels.iter()).any(|l| !l.is_empty() && level_name(l).eq_ignore_ascii_case(floor));
        let mut found = None;
        for discipline in ["S", "A"] {
            let mut regions: Vec<(String, cadaddy_geom::Bounds2)> = Vec::new();
            for r in job.sheet_regions.iter().filter(|r| r.not_built.is_empty() && r.discipline.eq_ignore_ascii_case(discipline) && of_level(r)) {
                // The whole sheet inside its border: the framing notes stand beside the plan.
                let b = rect(r.area.unwrap_or(r.rect));
                if !regions.iter().any(|(n, x)| *n == r.number && *x == b) {
                    regions.push((r.number.clone(), b));
                }
            }
            // The other views those sheets print (an enlarged plan of a stair, another level's
            // plan): the members labelled inside them are theirs, not this floor's (Q6822).
            let others: Vec<cadaddy_geom::Bounds2> = job
                .sheet_regions
                .iter()
                .filter(|r| r.discipline.eq_ignore_ascii_case(discipline) && !of_level(r) && regions.iter().any(|(n, _)| *n == r.number))
                .filter_map(|r| r.view.as_ref().map(|v| rect(v.rect)))
                .take(256)
                .collect();
            found = super::exterior::read_floor_framing(s.doc()?, &regions, &others, floor);
            if found.is_some() {
                break;
            }
        }
        if let Some(f) = found {
            sp.floor_framing.retain(|x| !x.level.eq_ignore_ascii_case(floor));
            out.push(json!({key::LEVEL: floor, "framing": f}));
            sp.floor_framing.push(f);
        }
    }
    // What each storey's floor is built of (Q6408), the lowest's slab among them: the notes on
    // its structural sheets, else its architectural ones, that give a slab or a floor's layers.
    // The lowest storey's slab, where its own sheets say none, from the structural sheets that
    // name no level (the general notes, a foundation plan).
    let notes = super::floorasm::plan_notes(s.doc()?);
    let lowest = storeys.first().map(|l| l.0.clone());
    let no_level = |r: &SheetRegion| r.level.trim().is_empty() && r.levels.iter().all(|l| l.trim().is_empty());
    // The storey on grade's slab is read from every sheet that prints it, not only the first
    // discipline's (the notes disagreeing are picked between by rank when its floor is built,
    // Q6771), with the notes giving its vapor barrier, welded wire or base.
    let grade_texts: Vec<(String, cadaddy_geom::Vec2)> = match lowest {
        Some(_) => {
            let ents: Vec<&std::sync::Arc<cadaddy_doc::Entity>> = s
                .doc()?
                .model
                .iter()
                .filter(|e| {
                    super::wallgen::made_as(e).is_none() && matches!(e.kind, cadaddy_doc::EntityKind::Text(_) | cadaddy_doc::EntityKind::MText(_))
                })
                .take(2_000_000)
                .collect();
            super::perceive::texts(&ents)
                .into_iter()
                .filter(|(_, t, _, _)| !super::tradeatoms::slab_note_facts(t, "").is_empty() && !super::floorasm::is_floor_note(t))
                .take(400)
                .map(|(_, t, at, _)| (t, at))
                .collect()
        }
        None => Vec::new(),
    };
    for (floor, _) in storeys.iter().take(200) {
        let of_level =
            |r: &SheetRegion| std::iter::once(&r.level).chain(r.levels.iter()).any(|l| !l.is_empty() && level_name(l).eq_ignore_ascii_case(floor));
        let general = lowest.as_deref() == Some(floor.as_str());
        let mut all: Vec<cadaddy_walk3d::FloorNote> = Vec::new();
        // The level's own S and A sheets; for the storey on grade, the S sheets that name no level
        // (their slab notes), then those of another level (a foundation plan shared with the roof
        // framing: their slab-on-grade notes).
        for (discipline, pass) in [("S", 0u8), ("A", 0), ("S", 1), ("S", 2)] {
            if pass > 0 && !general {
                continue;
            }
            let mut found: Vec<cadaddy_walk3d::FloorNote> = Vec::new();
            for r in job.sheet_regions.iter().filter(|r| {
                r.not_built.is_empty()
                    && r.discipline.eq_ignore_ascii_case(discipline)
                    && match pass {
                        0 => of_level(r),
                        1 => no_level(r),
                        _ => !no_level(r) && !of_level(r),
                    }
            }) {
                let b = rect(r.area.unwrap_or(r.rect));
                let mine = notes.iter().filter(|(_, at)| b.contains(*at)).filter(|(t, _)| match pass {
                    0 => true,
                    1 => super::floorasm::is_slab_note(t),
                    _ => super::floorasm::on_grade_note(t),
                });
                let facts = grade_texts
                    .iter()
                    .filter(|_| general)
                    .filter(|(_, at)| b.contains(*at))
                    .filter(|(t, _)| pass < 2 || super::floorasm::on_grade_note(t));
                for (t, _) in mine.chain(facts) {
                    let text: String = t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(240).collect();
                    if found.len() < 16 && !found.iter().chain(all.iter()).any(|n| n.text == text && n.source == r.number) {
                        found.push(cadaddy_walk3d::FloorNote { level: floor.clone(), text, source: r.number.clone() });
                    }
                }
            }
            all.extend(found);
            if !general && !all.is_empty() {
                break;
            }
        }
        if general {
            // The notes, sections, details and cover sheets that print the slab on grade, read
            // again from their files (the job's drawing keeps the plans).
            for (number, text) in slab_documents(job) {
                if all.len() < MAX_GRADE_NOTES && !all.iter().any(|n| n.text == text && n.source == number) {
                    all.push(cadaddy_walk3d::FloorNote { level: floor.clone(), text, source: number });
                }
            }
            // Structural sheets first (a fact the first note gives wins).
            all.sort_by_key(|n| u8::from(!cadaddy_mepfix::sheet_facts::discipline_of(&n.source).eq_ignore_ascii_case("S")));
        }
        if !all.is_empty() {
            sp.floor_notes.retain(|x| !x.level.eq_ignore_ascii_case(floor));
            let shown: Vec<String> = all.iter().take(8).map(|n| format!("{} ({})", n.text.chars().take(80).collect::<String>(), n.source)).collect();
            progress_line(&format!("  floor notes: {floor}: {} read: {}", all.len(), shown.join("; ")));
            out.push(json!({key::LEVEL: floor, "floor_notes": all.iter().map(|n| json!({"text": n.text, "sheet": n.source})).collect::<Vec<_>>()}));
            sp.floor_notes.extend(all);
        }
    }
    if out.is_empty() {
        return Ok(Value::Null);
    }
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(json!({"floors": out}))
}

/// Most notes kept for the storey on grade's floor, most sheets read again for them.
pub(super) const MAX_GRADE_NOTES: usize = 48;
pub(super) const MAX_SLAB_PAGES: usize = 24;

/// The notes about the slab on grade the set prints off its plans (Q6771): the structural
/// sheets' general notes, sections and details, the architectural sections and details, and the
/// cover and general sheets' scope notes, each read again from its file: (sheet, note). Each
/// note's lines are joined ([`super::floorasm::page_notes`]); kept are those giving a slab, or
/// its vapor barrier, welded wire or base.
pub(super) fn slab_documents(job: &GuidedJob) -> Vec<(String, String)> {
    let rank = |_: &str, discipline: &str, kind: &str, title: &str| {
        let t = title.to_ascii_uppercase();
        let notes = kind.contains("schedule") || kind.contains("specification") || t.contains("NOTES");
        let cut = ["detail", "section"].iter().any(|k| kind.contains(k)) || t.contains("SECTION") || t.contains("DETAIL");
        match discipline {
            "s" if notes => Some(0),
            "s" if cut => Some(1),
            "s" => Some(2),
            "a" if cut => Some(3),
            "a" | "g" if kind.contains("cover") || notes => Some(4),
            "g" | "t" => Some(5),
            _ if kind.contains("cover") => Some(5),
            _ => None,
        }
    };
    let pages = sheet_pages_ranked(job, &rank, false, MAX_SLAB_PAGES, &BTreeSet::new());
    let keep = |t: &str| super::floorasm::is_slab_note(t) || !super::tradeatoms::slab_note_facts(t, "").is_empty();
    let mut out = Vec::new();
    for (number, d) in &pages {
        for note in super::floorasm::page_notes(&cadaddy_mepfix::sheet_facts::texts(d), &keep) {
            if out.len() >= MAX_GRADE_NOTES {
                return out;
            }
            out.push((number.clone(), note.chars().take(240).collect()));
        }
    }
    out
}
