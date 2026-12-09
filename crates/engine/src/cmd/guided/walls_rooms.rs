//! Walls and rooms: rooms traced, numbered and named, building shells, storeys and wall types.

use super::*;
use cadaddy_mepfix::key;

/// What stamping the typical and one-room plans gave: the devices, how many by view, the rooms
/// a one-room plan is the authority in (level, outline, room), each stamped room's panels, the
/// level and outline of each room with panels, and the guest rooms stamped.
pub(super) struct StampedRooms {
    pub(super) devices: Vec<super::readers::ReadDevice>,
    pub(super) report: BTreeMap<String, usize>,
    pub(super) authority: Vec<(String, Vec<cadaddy_geom::Vec2>, String)>,
    pub(super) panels: BTreeMap<String, Vec<(String, [f64; 2])>>,
    pub(super) rooms: BTreeMap<String, (String, Vec<cadaddy_geom::Vec2>, bool)>,
    /// The rooms stamped from a typical plan of a room to sleep in (a guest room): level, outline.
    pub(super) sleeping: Vec<(String, Vec<cadaddy_geom::Vec2>)>,
    /// Each stamped unit's whole footprint (its plan's linework laid into the room: the bath and
    /// entry its label's room leaves out): level, room, footprint, the room's own outline.
    pub(super) footprints: Vec<Footprint>,
    /// The fixtures and switches a floor plan shows in a typical room otherwise than its type's
    /// enlarged plan.
    pub(super) differs: Vec<super::lighting::PlanDiff>,
    /// The floor plans' devices (by their index in `placed`) where a typical plan's copy landed:
    /// the same devices, left out; each by the copy's mark (its handle) and room.
    pub(super) duplicates: BTreeMap<usize, (String, String)>,
    /// The guest rooms of a type no typical plan is drawn for whose panels are the typical plan's
    /// of the type they vary ([`variant_of`]): by the room, the basis.
    pub(super) derived_panels: BTreeMap<String, String>,
    /// How each view was laid into each of its rooms.
    pub(super) fits: Vec<ViewFit>,
}

/// Where a level's plan sits in the drawing (its plan's base point, else its region's corner).
pub(super) fn level_anchor(l: &cadaddy_walk3d::Level) -> cadaddy_geom::Vec2 {
    l.base
        .map(|[x, y]| cadaddy_geom::Vec2::new(x, y))
        .or_else(|| l.region.map(|[x0, y0, x1, y1]| cadaddy_geom::Vec2::new(x0.min(x1), y0.min(y1))))
        .unwrap_or(cadaddy_geom::Vec2::ZERO)
}

/// The sheet of the set an object (by its handle) was imported for, among `spans`.
pub(super) fn sheet_of_handle<'a>(spans: &[(&'a str, u64, u64)], h: u64) -> &'a str {
    spans.iter().find(|(_, lo, hi)| (*lo..*hi).contains(&h)).map_or("", |(s, _, _)| *s)
}

/// Whether a typical room's type (its words, [`type_words`]) is a room to sleep in: a hotel's
/// guest room (QUEEN, KING, SUITE…) or a dwelling unit.
pub(super) fn sleeping_room(words: &BTreeSet<String>) -> bool {
    words.iter().any(|w| cadaddy_mepfix::wordrules::words("rooms.sleeping").contains(&w.as_str()))
}

/// A stamped room's name for its own circuits: its number, else its name and place in the list.
pub(super) fn stamped_room(name: &str, number: &str, i: usize) -> String {
    if number.trim().is_empty() { format!("{} {i}", name.trim()) } else { number.trim().to_string() }
}

/// Whether a view's title says it is a typical one (`TYPICAL`, `TYP.`): it goes into every room
/// of the type it names, whatever room numbers it gives.
pub(super) fn typical_title(title: &str) -> bool {
    let words = cadaddy_mepfix::wordrules::words("units.typical_title_words");
    title.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| words.contains(&w))
}

/// Whether a word is a floor's ordinal (`2ND`, `10TH`).
pub(super) fn ordinal_word(w: &str) -> bool {
    w.len() >= 3 && w.chars().next().is_some_and(|c| c.is_ascii_digit()) && ["ST", "ND", "RD", "TH"].iter().any(|e| w.ends_with(e))
}

/// The room numbers a view's title gives (`ENLARGED STORAGE ROOM #201`, `ROOMS 201, 301 AND
/// 401`): a number after `#` or after a word that leads one (ROOM, RM, NO.), and the numbers
/// listed after it. Upper case, in the title's order.
pub(super) fn titled_room_numbers(title: &str) -> Vec<String> {
    let lead = cadaddy_mepfix::wordrules::words("units.room_number_lead_words");
    let joiners = cadaddy_mepfix::wordrules::words("units.room_list_joiners");
    let up = title.to_ascii_uppercase();
    // Each word with the text between it and the word before.
    let mut words: Vec<(String, String)> = Vec::new();
    let mut gap = String::new();
    let mut word = String::new();
    for c in up.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphanumeric() {
            word.push(c);
        } else {
            if !word.is_empty() {
                words.push((std::mem::take(&mut gap), std::mem::take(&mut word)));
            }
            gap.push(c);
        }
        if words.len() >= MAX_TITLE_WORDS {
            break;
        }
    }
    let number = |w: &str| (2..=5).contains(&w.len()) && w.chars().next().is_some_and(|c| c.is_ascii_digit()) && !ordinal_word(w);
    let listed = |g: &str| g.chars().all(|c| matches!(c, ' ' | ',' | '&' | '/'));
    let mut out: Vec<String> = Vec::new();
    let mut listing = false;
    let mut prev = "";
    for (g, w) in &words {
        if number(w) && (g.contains('#') || lead.contains(&prev) || (listing && listed(g))) {
            if !out.contains(w) {
                out.push(w.clone());
            }
            listing = true;
        } else if !(listing && listed(g) && joiners.contains(&w.as_str())) {
            listing = false;
        }
        prev = w;
    }
    out
}

/// A view title's words looked at, at most.
pub(super) const MAX_TITLE_WORDS: usize = 64;

/// Whether a view's title names its own room or rooms, not a type of room: it gives their numbers
/// ([`titled_room_numbers`]), or a room on a floor (`2ND FLOOR - STORAGE ROOM`), and doesn't say
/// it is a typical one. Such a view goes into the rooms it names only, never into the other rooms
/// of a type its name shares (the same room on the floors above is fed and tagged by its own
/// floor's plans).
pub(super) fn names_its_rooms(title: &str) -> bool {
    if typical_title(title) {
        return false;
    }
    let up = title.to_ascii_uppercase();
    let words: Vec<&str> = up.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    !titled_room_numbers(&up).is_empty() || (words.contains(&"ROOM") && words.iter().any(|w| ordinal_word(w)))
}

/// The room type a view's title names (its words, [`type_words`]), when the view is that type's
/// (a typical room's plan, elevation, ceiling plan): not one naming its own rooms
/// ([`names_its_rooms`]), nor a plan naming its side of the site and not saying it is typical
/// (`S.RESTROOM ELECT PLAN`: the south restroom building's own plan, every room of it, never a
/// plan standing for every restroom, Q6952). An elevation's side is its wall's (`TWIN SUITE -
/// EAST WALL`), no side of the site.
pub(super) fn view_room_type(title: &str, types: &BTreeSet<BTreeSet<String>>, vocabulary: &BTreeSet<String>) -> Option<BTreeSet<String>> {
    let words = type_words(title, Some(vocabulary));
    let up = title.to_ascii_uppercase();
    let elevation =
        up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| cadaddy_mepfix::wordrules::words("units.wall_view_title_words").contains(&w));
    let own_side = !typical_title(title) && !elevation && cadaddy_mepfix::buildings::side_named_in(title).is_some();
    (!words.is_empty() && types.contains(&words) && !names_its_rooms(title) && !own_side).then_some(words)
}

/// The rooms a view's title (upper case) names: the rooms its numbers are
/// ([`titled_room_numbers`], each one room's), else [`room_of_view`]'s one.
pub(super) fn rooms_of_view(title: &str, rooms: &[JobRoom]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for n in titled_room_numbers(title) {
        if let [i] = rooms.iter().enumerate().filter(|(_, r)| r.3.trim().eq_ignore_ascii_case(&n)).map(|(i, _)| i).collect::<Vec<_>>()[..] {
            out.push(i);
        }
    }
    if out.is_empty() {
        out.extend(room_of_view(title, rooms));
    }
    out
}

/// The one room a view's title (upper case) names: its number ("ROOM #237", "ROOM 237") when one
/// room has it, else its name ("1ST FLOOR - MEP ROOM": the room called MEP), on the floor the
/// title names when several are.
pub(super) fn room_of_view(title: &str, rooms: &[JobRoom]) -> Option<usize> {
    if !title.contains("ROOM") && !title.contains('#') {
        return None;
    }
    let tokens: Vec<&str> = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let numbered: Vec<usize> = tokens
        .iter()
        .filter(|t| (2..=5).contains(&t.len()) && t.chars().any(|c| c.is_ascii_digit()) && t.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .flat_map(|t| rooms.iter().enumerate().filter(move |(_, r)| r.3.eq_ignore_ascii_case(t)).map(|(i, _)| i))
        .collect();
    if let [i] = numbered[..] {
        return Some(i);
    }
    // The name: the title's words but the view's own (ENLARGED, PLAN, the trade, the floor).
    let ordinal = ordinal_word;
    // An equipment room by any of its names (the trades' plans call it MEP, the architect MECH).
    let same = |w: &str| -> String {
        if cadaddy_mepfix::wordrules::words("rooms.equipment_room_names").contains(&w) { "MEP".to_string() } else { w.to_string() }
    };
    let name: Vec<String> = tokens
        .iter()
        .copied()
        .filter(|w| !cadaddy_mepfix::wordrules::words("sheets.view_title_words").contains(w) && !ordinal(w) && !w.chars().all(|c| c.is_ascii_digit()))
        .map(same)
        .collect();
    if name.is_empty() {
        return None;
    }
    let floor: Option<String> = tokens.iter().find(|w| ordinal(w)).map(|w| w.chars().take_while(char::is_ascii_digit).collect());
    let named: Vec<usize> = rooms
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            let words: Vec<String> =
                r.0.to_ascii_uppercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty() && *w != "ROOM").map(same).collect();
            !words.is_empty() && words.len() == name.len() && name.iter().all(|n| words.iter().any(|w| w == n))
        })
        .map(|(i, _)| i)
        .collect();
    match named[..] {
        [i] => Some(i),
        _ => {
            let on_floor: Vec<usize> =
                named.into_iter().filter(|i| floor.as_deref().is_some_and(|f| rooms.get(*i).is_some_and(|r| r.1.trim() == f))).collect();
            if let [i] = on_floor[..] { Some(i) } else { None }
        }
    }
}

/// A legend mark as a plan prints it: the lettering without the marks a symbol's edge reads as at
/// either end (`<P3>`, `P3.`), upper case (Q6812).
pub(super) fn wall_mark_text(v: &str) -> String {
    v.trim().trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_uppercase()
}

/// A wall tag's lettering on a plan: its middle, and where its leader lands (Q6812).
pub(super) fn wall_tag_points(
    t: &cadaddy_mepfix::sheet_facts::TextItem,
    leaders: &super::walltypes::Leaders,
) -> (cadaddy_geom::Vec2, Option<cadaddy_geom::Vec2>) {
    let (centre, half_w) = super::walltypes::tag_centre(t.at, t.height, t.value.trim().chars().count(), t.rotation);
    (centre, leaders.tip(centre, half_w, t.height))
}

/// The lookup cell for the leaders of tags printed `h` high: a few text heights.
pub(super) fn leader_cell(texts: &[&cadaddy_mepfix::sheet_facts::TextItem]) -> f64 {
    3.0 * texts.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).fold(0.0, f64::max)
}

/// The wall tags of the typical-room plans (unit plans): each legend mark a typical-room view
/// prints, put at the same place in every room of the type the view's title names (as the
/// devices are stamped), and where its leader lands put there too (Q6812). By level (its
/// digits): (mark, where on the level's plan, the sheet and view it was read on, the leader's
/// tip). `not_wall`: the layers a leader may be drawn on (not wall faces).
pub(super) fn typical_wall_tags(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    marks: &BTreeSet<String>,
    not_wall: &dyn Fn(&str) -> bool,
) -> BTreeMap<String, Vec<(String, cadaddy_geom::Vec2, String, Option<cadaddy_geom::Vec2>)>> {
    let mut out: BTreeMap<String, Vec<(String, cadaddy_geom::Vec2, String, Option<cadaddy_geom::Vec2>)>> = BTreeMap::new();
    let rooms: Vec<(String, String, Vec<cadaddy_geom::Vec2>)> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true))
        .filter_map(|r| {
            let name = r.get("name").and_then(Value::as_str)?.trim().to_string();
            let level = r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string();
            let outline: Vec<cadaddy_geom::Vec2> = r
                .get("outline")?
                .as_array()?
                .iter()
                .filter_map(|q| Some(cadaddy_geom::Vec2::new(q.get(0)?.as_f64()?, q.get(1)?.as_f64()?)))
                .collect();
            (outline.len() >= 3 && !name.is_empty()).then_some((name, level, outline))
        })
        .collect();
    let (types, vocabulary) = room_types_of(rooms.iter().map(|r| r.0.as_str()));
    if types.is_empty() || marks.is_empty() {
        return out;
    }
    let bbox = |o: &[cadaddy_geom::Vec2]| {
        o.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |b, q| {
            [b[0].min(q.x), b[1].min(q.y), b[2].max(q.x), b[3].max(q.y)]
        })
    };
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let refs = job_sheet_refs(job);
    for sh in refs.iter().filter(|r| r.view.is_none() && r.discipline.eq_ignore_ascii_case("A") && r.kind == "enlarged_plan").take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts(&sub);
        let views: Vec<([f64; 4], BTreeSet<String>, String)> = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .filter_map(|v| {
                let upper = v.title.to_ascii_uppercase();
                let plan = !["ELEVATION", "SECTION", "DETAIL", "RCP", "CEILING"].iter().any(|w| upper.contains(w));
                let words = view_room_type(&v.title, &types, &vocabulary)?;
                if !plan {
                    return None;
                }
                Some((v.region?, words, format!("{} {}", sh.number, v.title.trim())))
            })
            .collect();
        if views.is_empty() {
            continue;
        }
        let mine: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().filter(|t| marks.contains(&wall_mark_text(&t.value))).collect();
        if mine.is_empty() {
            continue;
        }
        let leaders = super::walltypes::Leaders::of(&sub, None, not_wall, leader_cell(&mine));
        for t in mine {
            let mark = wall_mark_text(&t.value);
            let (centre, tip) = wall_tag_points(t, &leaders);
            let p = [centre.x, centre.y];
            let inside = |r: &[f64; 4]| p[0] >= r[0] && p[0] <= r[2] && p[1] >= r[1] && p[1] <= r[3];
            let area = |r: &[f64; 4]| (r[2] - r[0]) * (r[3] - r[1]);
            let Some((view, words, title)) = views.iter().filter(|(r, _, _)| inside(r)).min_by(|a, b| area(&a.0).total_cmp(&area(&b.0))) else {
                continue;
            };
            for (_, level, outline) in rooms.iter().filter(|(n, _, _)| type_words(n, None) == *words) {
                if let Some(q) = into_room(p, *view, bbox(outline)) {
                    let tip = tip.and_then(|w| into_room([w.x, w.y], *view, bbox(outline))).map(|w| cadaddy_geom::Vec2::new(w[0], w[1]));
                    out.entry(key(level)).or_default().push((mark.clone(), cadaddy_geom::Vec2::new(q[0], q[1]), title.clone(), tip));
                }
            }
        }
    }
    out
}

/// At most this many sheets are looked over for typical-room plans, and this many devices stamped.
pub(super) const MAX_STAMP_SHEETS: usize = 40;
pub(super) const MAX_STAMPED: usize = 20_000;

/// A room smaller than this (square feet) is no room of its own when a bigger room of its level
/// carries its number (or, unnumbered, its name): a sliver of that room traced from its label (a
/// tub, a closet's corner).
pub(super) const SCRAP_SF: f64 = 15.0;

/// Numbers each unnumbered room from the same room on another floor (typical floors: room 305
/// over 205 and under 405); how many.
pub(super) fn number_stacked_rooms(s: &mut Session) -> Result<usize> {
    let upf = match super::bspec::current(s, "bim_build") {
        Ok((sp, true)) if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 => sp.units_per_foot,
        _ => 12.0,
    };
    let numbers = stacked_numbers(&super::bspec::room_elements(s.doc()?), upf);
    for (h, n) in &numbers {
        s.doc_mut()?.modify_entity(*h, |e| {
            let mut x = e.common.xdata.to_vec();
            x.push(cadaddy_doc::RawTag { code: 1000, value: format!("number:{n}") });
            e.common.xdata = x.into();
        })?;
    }
    Ok(numbers.len())
}

/// The room finish schedule's finishes onto the room elements the build made or renamed after
/// the model was built (from the rooms stage's trace, by another trade's tag, numbered from the
/// room over them) that don't have them (Q6773): each room's spec room, else the schedule's row
/// of its number or name. How many rooms took some.
pub(super) fn stamp_room_finishes(s: &mut Session) -> Result<usize> {
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(0) };
    if !sp.rooms.iter().chain(&sp.room_finishes).any(|r| r.finishes_source.is_some()) {
        return Ok(0);
    }
    let mut edits: Vec<(cadaddy_doc::Handle, Vec<String>)> = Vec::new();
    for e in s.doc()?.model.iter().filter(|e| super::wallgen::made_as(e).as_deref() == Some("room")).take(MAX_ROOM_ELEMENTS) {
        let level = super::bspec::made_level(e).unwrap_or_default();
        let name = super::bspec::room_value(e, "name").unwrap_or_default();
        let number = super::bspec::room_value(e, "number").unwrap_or_default();
        let Some(r) = super::finishsched::spec_room(&sp, &level, &name, &number) else { continue };
        let props = cadaddy_doc::props::read(&e.common.xdata);
        let has = |k: &str| {
            e.common.xdata.iter().any(|t| t.value.starts_with(k)) || (k == "finish:" && props.get("floor_finish").is_some_and(|p| p.has_value()))
        };
        let tags = super::finishsched::element_tags(r, &has);
        if !tags.is_empty() {
            edits.push((e.handle, tags));
        }
    }
    for (h, tags) in &edits {
        s.doc_mut()?.modify_entity(*h, |e| {
            // At the end of the build's tags (another application's, its properties', follow them).
            let mut x = e.common.xdata.to_vec();
            let app = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP)).unwrap_or(0);
            let end = x.iter().skip(app + 1).position(|t| t.code == 1001).map_or(x.len(), |i| app + 1 + i);
            for (i, v) in tags.iter().enumerate() {
                x.insert(end + i, cadaddy_doc::RawTag { code: 1000, value: v.clone() });
            }
            e.common.xdata = x.into();
        })?;
    }
    Ok(edits.len())
}

/// Room elements looked at by [`stamp_room_finishes`], at most.
pub(super) const MAX_ROOM_ELEMENTS: usize = 200_000;

/// The numbers [`number_stacked_rooms`] gives: an unnumbered room of a level takes the number of a
/// room stacked on it on another level (the same name, or that room known by its number alone; its
/// middle within 2 feet; its area within a third: the floors' outlines of one room differ), that
/// level's floor (the digits of its name, the number's first characters) swapped for its own.
/// Only when every such room agrees and the number is new on its level.
pub(super) fn stacked_numbers(rooms: &[super::bspec::RoomElement], upf: f64) -> Vec<(cadaddy_doc::Handle, String)> {
    let floor = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let norm = |n: &str| n.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_uppercase();
    // Known by its number alone ("Room 305"): no name to tell it from another.
    let bare = |o: &super::bspec::RoomElement| {
        let n = norm(&o.name);
        n == "ROOM" || o.number.as_deref().is_some_and(|num| n == format!("ROOM {}", num.trim().to_ascii_uppercase()))
    };
    let mid = |r: &super::bspec::RoomElement| {
        let b = cadaddy_geom::Bounds2::from_points(r.outline.iter().copied());
        (!b.is_empty()).then(|| b.center())
    };
    let mut out: Vec<(cadaddy_doc::Handle, String, String)> = Vec::new();
    for r in rooms.iter().filter(|r| r.number.is_none()) {
        let (name, here) = (norm(&r.name), floor(&r.level));
        let Some(m) = mid(r) else { continue };
        if name.is_empty() || name == "ROOM" || here.is_empty() || r.area_sf.is_nan() || r.area_sf <= 0.0 {
            continue;
        }
        let proposed: BTreeSet<String> = rooms
            .iter()
            .filter(|o| o.level != r.level && (norm(&o.name) == name || bare(o)) && (o.area_sf - r.area_sf).abs() <= 0.35 * r.area_sf.max(o.area_sf))
            // Over it: the middles within 2', or each in the other (one floor's trace takes in its
            // bathroom, another's doesn't).
            .filter(|o| {
                mid(o).is_some_and(|c| {
                    c.dist(m) <= 2.0 * upf || (cadaddy_geom::point_in_polygon(&r.outline, c) && cadaddy_geom::point_in_polygon(&o.outline, m))
                })
            })
            .filter_map(|o| {
                let (n, there) = (o.number.as_deref()?.trim(), floor(&o.level));
                let rest = n.strip_prefix(there.as_str()).filter(|_| !there.is_empty() && n.len() >= 3)?;
                (!rest.is_empty()).then(|| format!("{here}{rest}"))
            })
            .collect();
        if proposed.len() == 1
            && let Some(n) = proposed.into_iter().next()
        {
            out.push((r.handle, r.level.clone(), n));
        }
    }
    // New on its level: neither a room of the level has it nor two rooms are given it.
    let taken =
        |level: &str, n: &str| rooms.iter().any(|o| o.level == level && o.number.as_deref().is_some_and(|m| m.trim().eq_ignore_ascii_case(n)));
    let twice = |level: &str, n: &str| out.iter().filter(|(_, l, m)| l == level && m == n).count() > 1;
    out.iter().filter(|(_, l, n)| !taken(l, n) && !twice(l, n)).map(|(h, _, n)| (*h, n.clone())).collect()
}

/// Removes the scraps ([`SCRAP_SF`]); how many.
pub(super) fn drop_numbered_scraps(s: &mut Session) -> Result<usize> {
    let gone = numbered_scraps(&super::bspec::room_elements(s.doc()?));
    for h in &gone {
        s.doc_mut()?.remove_entity(*h);
    }
    Ok(gone.len())
}

/// The scraps ([`SCRAP_SF`]) among `rooms`.
pub(super) fn numbered_scraps(rooms: &[super::bspec::RoomElement]) -> Vec<cadaddy_doc::Handle> {
    let norm = |n: &str| n.trim().to_ascii_uppercase();
    rooms
        .iter()
        .filter(|r| r.area_sf < SCRAP_SF)
        .filter(|r| {
            let bigger = |o: &&super::bspec::RoomElement| o.handle != r.handle && o.level == r.level && o.area_sf >= SCRAP_SF;
            match r.number.as_deref() {
                Some(n) => rooms.iter().filter(bigger).any(|o| o.number.as_deref().is_some_and(|m| norm(m) == norm(n))),
                // Unnumbered: by its name, a real one (not the bare "Room").
                None => !norm(&r.name).is_empty() && norm(&r.name) != "ROOM" && rooms.iter().filter(bigger).any(|o| norm(&o.name) == norm(&r.name)),
            }
        })
        .map(|r| r.handle)
        .collect()
}

/// How far `p` is from the nearest edge of the closed `outline`.
pub(crate) fn edge_distance(outline: &[cadaddy_geom::Vec2], p: cadaddy_geom::Vec2) -> f64 {
    let n = outline.len();
    (0..n)
        .map(|i| {
            let (a, b) = (outline[i], outline[(i + 1) % n]);
            let ab = b - a;
            let len2 = ab.x * ab.x + ab.y * ab.y;
            let t = if len2 > 0.0 { (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let c = cadaddy_geom::Vec2::new(a.x + ab.x * t, a.y + ab.y * t);
            (p.x - c.x).hypot(p.y - c.y)
        })
        .fold(f64::INFINITY, f64::min)
}

/// The placer with the registrations answers gave over it (Q6836): a point of an answered sheet
/// goes where its answer's point pairs put it; each is in the placer's log.
pub(super) fn answered_placer<F>(
    job: &GuidedJob,
    place: F,
    log: &PlacerLog,
) -> impl Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> + 'static + use<F>
where
    F: Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> + 'static,
{
    let regs = super::sheetanswers::registrations(job);
    for r in &regs {
        progress_line(&format!(
            "  placer: {} on {} by the answer's point pairs: scale {:.3}, turned {:.2} deg",
            r.sheet,
            r.onto,
            r.sim.scale(),
            r.sim.rotation_deg()
        ));
        log_sheet(
            log,
            json!({"sheet": r.sheet, "onto": r.onto, "method": "answer", "used": true,
                "transform": {"a": r.sim.a, "b": r.sim.b, "tx": r.sim.tx, "ty": r.sim.ty}, "scale": r.sim.scale(), "turn_deg": r.sim.rotation_deg()}),
        );
    }
    super::sheetanswers::with_registrations(regs, place)
}

/// Each storey's shell ([`super::wallgen::shells`]) the rooms stage's rooms confirm: one holding
/// fewer than [`SHELL_ROOMS`] of its level's rooms is walls the plan didn't close round the
/// building (a part of it). Then the shell closed across the side the plan leaves open (Q6853: a
/// storefront's glazing or doors shut across it, else the outline the walls give round it,
/// [`super::wallgen::open_side_shells`]) is the storey's when it holds them; else it has no
/// shell. Exterior rooms (a patio, a terrace: [`exterior_room_name`]) and labels outside the
/// walls' extents are outside the building, so they count for no shell. And the corridors, stairs
/// and hoistways traced inside the shells. With a progress line per level.
pub(super) fn building_shells(
    s: &Session,
    sp: &cadaddy_walk3d::BuildingSpec,
    job: &GuidedJob,
) -> (Vec<(String, Vec<[cadaddy_geom::Vec2; 2]>)>, Vec<cadaddy_walk3d::Circulation>, Vec<(String, cadaddy_geom::Vec2)>) {
    let Ok(d) = s.doc() else { return (Vec::new(), Vec::new(), Vec::new()) };
    let started = web_time::Instant::now();
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let rooms: Vec<(String, [f64; 2], bool)> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true))
        .filter_map(|r| {
            let exterior = r.get("name").and_then(Value::as_str).is_some_and(exterior_room_name);
            Some((key(r.get(key::LEVEL)?.as_str()?), [r.get("at")?.get(0)?.as_f64()?, r.get("at")?.get(1)?.as_f64()?], exterior))
        })
        .collect();
    let storeys = super::wallgen::shells(d, sp);
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut untrusted = Vec::new();
    let mut across = Vec::new();
    let mut outdoors = 0usize;
    let mut circulation = Vec::new();
    let mut missed = Vec::new();
    let mut shells = Vec::new();
    let mut corners = Vec::new();
    for mut storey in storeys {
        let l = storey.level.clone();
        let l = &l;
        // The level's rooms on its own plan (the rooms stage also reads its other sheets: a
        // schedule's cells, an elevation's notes).
        let region = sp.levels.iter().find(|x| x.name.eq_ignore_ascii_case(l)).and_then(|x| x.region);
        let on_plan = |at: &[f64; 2]| {
            region.is_some_and(|r| at[0] >= r[0].min(r[2]) && at[0] <= r[0].max(r[2]) && at[1] >= r[1].min(r[3]) && at[1] <= r[1].max(r[3]))
        };
        let [lo, hi] = storey.extents;
        let pad = EXTENTS_PAD_FT * upf;
        let in_walls = |at: &[f64; 2]| at[0] >= lo.x - pad && at[0] <= hi.x + pad && at[1] >= lo.y - pad && at[1] <= hi.y + pad;
        let level_rooms: Vec<&(String, [f64; 2], bool)> = rooms.iter().filter(|(k, at, _)| !k.is_empty() && *k == key(l) && on_plan(at)).collect();
        let indoor: Vec<[f64; 2]> = level_rooms.iter().filter(|(_, _, ext)| !ext).map(|(_, at, _)| *at).collect();
        let within: Vec<[f64; 2]> = indoor.iter().copied().filter(|at| in_walls(at)).collect();
        // Most of the labels past the walls: the walls are a part of the building (a stair's, a
        // core's), not the building with labels outside it; they all count.
        let mine = if within.len() * 2 >= indoor.len() { within } else { indoor };
        outdoors += level_rooms.len() - mine.len();
        let (mut ok, held) = shell_holds_rooms(&storey.shell, &mine);
        if !ok {
            // The walls close round a part of the building: the shell across its open side.
            let sf = |r: &[[cadaddy_geom::Vec2; 2]]| r.iter().map(|[a, b]| (b.x - a.x) * (b.y - a.y)).sum::<f64>() / (upf * upf);
            for rects in super::wallgen::open_side_shells(d, sp, l) {
                let (k, h) = shell_holds_rooms(&rects, &mine);
                if k {
                    across.push(format!(
                        "{l} {:.0} sf (holds {h} of {} rooms; its walls alone {:.0} sf, {held})",
                        sf(&rects),
                        mine.len(),
                        sf(&storey.shell)
                    ));
                    storey.shell = rects;
                    ok = true;
                    break;
                }
            }
        }
        if !ok {
            untrusted.push(format!("{l} (holds {held} of {} rooms)", mine.len()));
            continue;
        }
        circulation.extend(storey.circulation);
        if !storey.missed.is_empty() {
            missed.push(format!("{} {}", storey.level, storey.missed.join(", ")));
        }
        if let Some(c) = storey.corner {
            corners.push((storey.level.clone(), c));
        }
        shells.push((storey.level, storey.shell));
    }
    if !across.is_empty() {
        progress_line(&format!(
            "  building shell closed across the side the plan leaves open (its doors and glazing shut, else the walls' outline round it): {}",
            across.join(", ")
        ));
    }
    if outdoors > 0 {
        progress_line(&format!("  rooms outside the walls (a patio, a label past them) not counted for the shell: {outdoors}"));
    }
    if !untrusted.is_empty() {
        progress_line(&format!("  building shell not used (the walls don't close round the building): {}", untrusted.join(", ")));
    }
    let each: Vec<String> =
        shells.iter().map(|(l, r)| format!("{l} {:.0} sf", r.iter().map(|[a, b]| (b.x - a.x) * (b.y - a.y)).sum::<f64>() / (upf * upf))).collect();
    progress_line(&format!("  building shell (exterior walls) in {:.1} s: {}", started.elapsed().as_secs_f64(), each.join(", ")));
    let each: Vec<String> = circulation
        .iter()
        .map(|c| {
            let b = c.rects.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |m, [a, z]| {
                [m[0].min(a[0]), m[1].min(a[1]), m[2].max(z[0]), m[3].max(z[1])]
            });
            format!("{} {:?} '{}' {:.0} sf {:?}", c.level, c.kind, c.name, c.area() / (upf * upf), b.map(|v| v.round()))
        })
        .collect();
    progress_line(&format!("  circulation (corridors, stairs, hoistways) traced: {}: {}", circulation.len(), each.join("; ")));
    if !missed.is_empty() {
        progress_line(&format!("  circulation labels not traced: {}", missed.join("; ")));
    }
    (shells, circulation, corners)
}

/// Per level of the rooms stage: (room tags read, rooms of the model holding their number), for
/// the report of tags read against rooms built (Q6899). Levels as the stage names them.
pub(super) fn tags_read_vs_built(s: &Session, job: &GuidedJob) -> BTreeMap<String, (usize, usize)> {
    let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let Ok(d) = s.doc() else { return out };
    let sp = d.building_spec.as_deref().and_then(|t| cadaddy_walk3d::BuildingSpec::from_json(t).ok());
    let model = super::bspec::room_elements(d);
    let read = job.stage(StageName::Rooms).and_then(|st| st.result.as_ref()).and_then(|r| r.get("rooms")).and_then(Value::as_array);
    // Each room element answers one tag (two tags of one number are two rooms, Q6941): the one
    // of its name first, then any of its number.
    let read: Vec<&Value> = read.into_iter().flatten().filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true)).collect();
    let mut used = vec![false; model.len()];
    let mut answered = vec![false; read.len()];
    for by_name in [true, false] {
        for (r, done) in read.iter().zip(answered.iter_mut()) {
            let Some(number) = r.get("number").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) else { continue };
            if *done {
                continue;
            }
            let name = r.get("name").and_then(Value::as_str).unwrap_or("").trim();
            let level = r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("?").to_string();
            let spec_level = sp.as_ref().and_then(|sp| sp.level(&level)).map_or_else(|| level.clone(), |l| l.name.clone());
            let found = model.iter().zip(used.iter()).position(|(m, u)| {
                !*u && m.level.eq_ignore_ascii_case(&spec_level)
                    && m.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(number))
                    && (!by_name || (!name.is_empty() && m.name.trim().eq_ignore_ascii_case(name)))
            });
            if let Some(u) = found.and_then(|i| used.get_mut(i)) {
                *u = true;
                *done = true;
            }
        }
    }
    for (r, done) in read.iter().zip(answered.iter()) {
        if r.get("number").and_then(Value::as_str).is_none_or(|n| n.trim().is_empty()) {
            continue;
        }
        let e = out.entry(r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("?").to_string()).or_default();
        e.0 += 1;
        e.1 += usize::from(*done);
    }
    out
}

/// The most rooms the rooms stage kept that are checked against the model (and reported).
pub(super) const MAX_KEPT_ROOMS: usize = 5_000;
/// The share of the smaller box two rooms' boxes must overlap to be one room.
pub(super) const SAME_ROOM_OVERLAP: f64 = 0.5;
/// A room element laid again on its own trace only when that trace is at least this share of
/// what is left of it once the room it ran over is out (a smaller trace is a scrap of it, Q6941).
pub(super) const RELAY_KEEPS: f64 = 0.5;
/// The least share of a room's outline inside the room it is cut out of (else it is beside it,
/// not in it).
pub(super) const CARVE_INSIDE: f64 = 0.9;

/// Each room the rooms stage kept with an outline (not another trade's, not one taken from the
/// model) that no room element of its level is. A numbered room is in the model when a room
/// element of its level has its number (or, unnumbered, holds its label's point or the middle of
/// its outline, or overlaps it by [`SAME_ROOM_OVERLAP`]); an unnumbered one when any room element
/// does. One a room element of another number runs over (that room's trace leaked through an
/// opening the floor plan's trace closes, Q6535) is no reason to leave it out: that room is laid
/// again on its own floor-plan trace when the stage read one that leaves this room's label out,
/// and this room is built; else this room is reported. Each is built from the stage's trace on
/// its level (stacked as the level is), its basis in its tags; one that can't be is listed with
/// why: its plan has no level, its level is not the model's, it lies outside its level's exterior
/// walls, it lies inside another room's outline, or its outline makes no floor. How many were
/// built, and the ones not built (`name`, `number`, `level`, `sheet`, `why`).
pub(super) fn build_kept_rooms(
    s: &mut Session,
    job: &GuidedJob,
    shells: Option<&[(String, Vec<[cadaddy_geom::Vec2; 2]>)]>,
) -> Result<(usize, Vec<Value>)> {
    let read: Vec<Value> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok((0, Vec::new())) };
    let pt = |v: &Value| Some(cadaddy_geom::Vec2::new(v.get(0)?.as_f64()?, v.get(1)?.as_f64()?)).filter(|p| p.is_finite());
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let bounds = |o: &[cadaddy_geom::Vec2]| cadaddy_geom::Bounds2::from_points(o.iter().copied());
    let overlap = |a: &cadaddy_geom::Bounds2, b: &cadaddy_geom::Bounds2| {
        let w = (a.max.x.min(b.max.x) - a.min.x.max(b.min.x)).max(0.0);
        let h = (a.max.y.min(b.max.y) - a.min.y.max(b.min.y)).max(0.0);
        let least = (a.width() * a.height()).min(b.width() * b.height());
        least > 0.0 && w * h >= SAME_ROOM_OVERLAP * least
    };
    // The model's rooms of each level, back on their level's plan (the levels stacked).
    let offsets = super::bimlook::stack_offsets(s.doc()?);
    let offset = |level: &str| offsets.iter().find(|(l, _)| l.eq_ignore_ascii_case(level)).map_or(cadaddy_geom::Vec2::new(0.0, 0.0), |o| o.1);
    let mut model: Vec<ModelRoom> = super::bspec::room_elements(s.doc()?)
        .into_iter()
        .map(|m| {
            let off = offset(&m.level);
            ModelRoom { handle: m.handle, name: m.name, level: m.level, number: m.number, outline: m.outline.iter().map(|p| *p - off).collect() }
        })
        .collect();
    let kept: Vec<&Value> = read
        .iter()
        .filter(|r| r.get("other_trade").and_then(Value::as_bool) != Some(true) && r.get("from_model").and_then(Value::as_bool) != Some(true))
        .take(MAX_KEPT_ROOMS)
        .collect();
    // The stage's own trace of each numbered room (level, number): what a room laid again takes.
    let traced: Vec<(String, String, Vec<cadaddy_geom::Vec2>, String)> = kept
        .iter()
        .filter_map(|r| {
            let level = sp.level(&text(r, key::LEVEL))?.name.clone();
            let number = Some(text(r, "number")).filter(|n| !n.is_empty())?;
            let outline: Vec<cadaddy_geom::Vec2> = r.get("outline").and_then(Value::as_array).into_iter().flatten().filter_map(pt).collect();
            (outline.len() >= 3).then(|| (level, number, outline, text(r, "sheet")))
        })
        .collect();
    let (mut built, mut not_built) = (0, Vec::new());
    for r in kept {
        let outline: Vec<cadaddy_geom::Vec2> = r.get("outline").and_then(Value::as_array).into_iter().flatten().filter_map(pt).collect();
        if outline.len() < 3 {
            // A room tag no outline traced round on the plan (Q6899): the build traced it on its
            // storey's floor from where the tag is; one no room element of its level has is
            // reported (nothing to build it from).
            let (number, level) = (text(r, "number"), text(r, key::LEVEL));
            let in_model = || {
                let spec_level = sp.level(&level).map(|l| l.name.clone()).unwrap_or_default();
                model
                    .iter()
                    .any(|m| m.level.eq_ignore_ascii_case(&spec_level) && m.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(&number)))
            };
            if untraced_tag(r) && !number.is_empty() && !in_model() {
                not_built.push(json!({
                    "name": text(r, "name"), "number": number, key::LEVEL: level, "sheet": text(r, "sheet"),
                    "why": "its tag closes no room: no closed outline round it on the plan, and no floor on its storey's walls (a space narrower than a door's width, on a wall, or outside the shell)",
                }));
            }
            continue;
        }
        let (name, number, level, sheet) = (text(r, "name"), text(r, "number"), text(r, key::LEVEL), text(r, "sheet"));
        let at = r.get("at").and_then(pt).unwrap_or_else(|| bounds(&outline).center());
        let mut report = |why: String| not_built.push(json!({"name": name, "number": number, key::LEVEL: level, "sheet": sheet, "why": why}));
        if level.is_empty() {
            report("its plan has no level".into());
            continue;
        }
        let Some(spec_level) = sp.level(&level).map(|l| l.name.clone()) else {
            report(format!("level {level} is not a level of the model"));
            continue;
        };
        let off = offset(&spec_level);
        let b = bounds(&outline);
        // Its box's middle stands for it only inside it: an outline round a corner (a patio
        // traced round the building, an L-shaped room) has its middle on another room's floor
        // (Q6856).
        let middle = Some(b.center()).filter(|c| cadaddy_geom::point_in_polygon(&outline, *c));
        let inside = |o: &[cadaddy_geom::Vec2]| cadaddy_geom::point_in_polygon(o, at) || middle.is_some_and(|c| cadaddy_geom::point_in_polygon(o, c));
        // Over it: holding its label's point or its middle, or (an unnumbered element: the same
        // room traced again) overlapping its box; another number's room only by holding it (a
        // small room inside its box is beside it, not over it).
        let holds = |m: &ModelRoom| inside(&m.outline);
        // Its number's room. Where the stage traced two rooms of its number on its level (two
        // names, two loops: Q6941), the one of its name or holding its label, never the other.
        let shared = traced.iter().filter(|(l, n, _, _)| l.eq_ignore_ascii_case(&spec_level) && n.eq_ignore_ascii_case(&number)).count() > 1;
        let same_number = |m: &ModelRoom| {
            !number.is_empty()
                && m.number.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(&number))
                && (!shared || (!name.is_empty() && m.name.trim().eq_ignore_ascii_case(&name)) || holds(m))
        };
        let over = |m: &ModelRoom| holds(m) || overlap(&bounds(&m.outline), &b);
        let on_level: Vec<usize> = (0..model.len()).filter(|i| model.get(*i).is_some_and(|m| m.level.eq_ignore_ascii_case(&spec_level))).collect();
        let have = on_level
            .iter()
            .filter_map(|i| model.get(*i))
            .any(|m| same_number(m) || (over(m) && (number.is_empty() || m.number.as_deref().is_none_or(|n| n.trim().is_empty()))));
        if have {
            continue;
        }
        // Room elements of another number over it: each laid again on its own trace when that
        // trace leaves this room's label out and is the room's size (what is left of it once this
        // room is out: a trace through the plan's clutter is a scrap of it, Q6941); else, this
        // room's outline cut out of it (its floor ran on into this room's loop); any left over
        // it, this room is not built.
        let mut blocked: Option<String> = None;
        let area = |o: &[cadaddy_geom::Vec2]| cadaddy_geom::shoelace(o).abs();
        let overs: Vec<usize> = on_level.iter().copied().filter(|i| model.get(*i).is_some_and(holds)).collect();
        for i in overs {
            let Some(m) = model.get(i) else { continue };
            let (m_name, other) = (m.name.clone(), m.number.clone().unwrap_or_default());
            let rest = (area(&m.outline) - area(&outline)).max(0.0);
            let own = traced.iter().find(|(l, n, o, _)| {
                l.eq_ignore_ascii_case(&spec_level) && n.eq_ignore_ascii_case(other.trim()) && !inside(o) && area(o) >= RELAY_KEEPS * rest
            });
            let laid_on = match own {
                Some((_, _, o, own_sheet)) => {
                    let why = format!(
                        "basis:drawn: the closed outline round the room's label on {own_sheet}; the build's own trace ran over room {number} beside it"
                    );
                    relay_room(s, &sp, m, o, off, &why)?.then(|| o.clone())
                }
                None => None,
            };
            let laid_on = match laid_on {
                Some(o) => Some(o),
                None => match carve_room(&m.outline, &outline) {
                    Some(o) => {
                        let why =
                            format!("basis:derived: its floor less room {number}'s closed outline on {sheet} (the build's trace ran on into it)");
                        relay_room(s, &sp, m, &o, off, &why)?.then_some(o)
                    }
                    None => None,
                },
            };
            match laid_on {
                Some(o) => {
                    if let Some(m) = model.get_mut(i) {
                        m.outline = o;
                    }
                }
                None => blocked = Some(format!("inside room {m_name} {} (its outline runs over this room's)", other.trim())),
            }
        }
        if let Some(why) = blocked {
            report(why);
            continue;
        }
        let outside = shells.and_then(|sh| sh.iter().find(|(l, _)| l.eq_ignore_ascii_case(&spec_level))).is_some_and(|(_, rects)| {
            let c = b.center();
            !rects.iter().any(|[a, z]| c.x >= a.x && c.x <= z.x && c.y >= a.y && c.y <= z.y)
        });
        if outside {
            report(format!("outside the exterior walls of {spec_level}"));
            continue;
        }
        let shown = if name.is_empty() { format!("Room {number}") } else { name.clone() };
        let mut extra = vec![
            format!("name_source:the rooms stage's trace round its label on {sheet}"),
            format!("basis:drawn: the closed outline round the room's label on {sheet}; the build's own trace did not find it"),
        ];
        if !number.is_empty() {
            extra.insert(0, format!("number:{number}"));
        }
        match super::bspec::add_room_element(s.doc_mut()?, &sp, &spec_level, &outline, &shown, off, &extra) {
            Some(h) => {
                built += 1;
                model.push(ModelRoom { handle: h, name: shown, level: spec_level, number: (!number.is_empty()).then(|| number.clone()), outline });
            }
            None => report("its outline makes no floor of the level".into()),
        }
    }
    Ok((built, not_built))
}

/// `host` less `room` (both on one plan): the room's loop cut out of the floor it lies in (Q6941:
/// an alcove the build's trace took into the dining room beside it). None unless the room lies
/// in it ([`CARVE_INSIDE`] of its area) and what is left is one piece bigger than the room. The
/// host's holes (the rooms its floor goes round) are joined to its outline again as the build's
/// outlines carry them, and bits left inside the room's loop smaller than it (a column's box
/// its trace went round) are no floor of the host's.
pub(super) fn carve_room(host: &[cadaddy_geom::Vec2], room: &[cadaddy_geom::Vec2]) -> Option<Vec<cadaddy_geom::Vec2>> {
    use cadaddy_geom::boolean::BoolOp;
    let area = |o: &[cadaddy_geom::Vec2]| cadaddy_geom::shoelace(o).abs();
    let (host_a, room_a) = (area(host), area(room));
    if host.len() < 3 || room.len() < 3 || !(room_a > 0.0 && host_a > room_a) {
        return None;
    }
    let scale = cadaddy_geom::Bounds2::from_points(host.iter().copied()).width().max(1.0);
    let tol = scale * 1e-6;
    let common = crate::cmd::ceilings::boolean_loops(&[host.to_vec()], &[room.to_vec()], BoolOp::Intersection, tol)?;
    if common.iter().map(|l| cadaddy_geom::shoelace(l)).sum::<f64>().abs() < CARVE_INSIDE * room_a {
        return None;
    }
    let left = crate::cmd::ceilings::boolean_loops(&[host.to_vec()], &[room.to_vec()], BoolOp::Difference, tol)?;
    let (outer, holes): (Vec<Vec<cadaddy_geom::Vec2>>, Vec<Vec<cadaddy_geom::Vec2>>) =
        left.into_iter().partition(|l| cadaddy_geom::shoelace(l) > 0.0);
    let mut big = outer.into_iter().filter(|l| area(l) >= room_a);
    let (Some(main), None) = (big.next(), big.next()) else { return None };
    let holes: Vec<Vec<cadaddy_geom::Vec2>> =
        holes.into_iter().filter(|h| h.first().is_some_and(|p| cadaddy_geom::point_in_polygon(&main, *p))).collect();
    let kept = area(&main) - holes.iter().map(|h| area(h)).sum::<f64>();
    (kept > room_a).then(|| keyhole(main, &holes))
}

/// One loop of `outer` and the `holes` inside it, each hole joined to the outline at its
/// nearest corners (out along the join, round the hole, back the same way): the area and the
/// inside (even-odd) of the outline with its holes.
pub(super) fn keyhole(outer: Vec<cadaddy_geom::Vec2>, holes: &[Vec<cadaddy_geom::Vec2>]) -> Vec<cadaddy_geom::Vec2> {
    let mut out = outer;
    for h in holes.iter().filter(|h| h.len() >= 3) {
        let best =
            out.iter().enumerate().flat_map(|(i, p)| h.iter().enumerate().map(move |(j, q)| (i, j, p.dist(*q)))).min_by(|a, b| a.2.total_cmp(&b.2));
        let Some((i, j, _)) = best else { continue };
        let Some(at) = out.get(i).copied() else { continue };
        let ring: Vec<cadaddy_geom::Vec2> = h.iter().skip(j).chain(h.iter().take(j + 1)).copied().collect();
        let tail = out.split_off(i + 1);
        out.extend(ring);
        out.push(at);
        out.extend(tail);
    }
    out
}

/// A room element as [`build_kept_rooms`] compares it: back on its level's plan.
pub(super) struct ModelRoom {
    pub(super) handle: cadaddy_doc::Handle,
    pub(super) name: String,
    pub(super) level: String,
    pub(super) number: Option<String>,
    pub(super) outline: Vec<cadaddy_geom::Vec2>,
}

/// Lay room element `m` again on `outline` (its own trace on the floor plan, on its level's plan;
/// `off` stacks it): the element is replaced by one of the same name, number and tags on that
/// outline, `basis` (its `basis:` tag) saying why. False when the new outline makes no floor (the
/// old one kept).
pub(super) fn relay_room(
    s: &mut Session,
    sp: &cadaddy_walk3d::BuildingSpec,
    m: &ModelRoom,
    outline: &[cadaddy_geom::Vec2],
    off: cadaddy_geom::Vec2,
    basis: &str,
) -> Result<bool> {
    // Its own tags but the ones the new outline gives (name, area, the fixed ones).
    let old: Vec<String> = s
        .doc()?
        .entity(m.handle)
        .map(|e| {
            let x = &e.common.xdata;
            let at = x.iter().position(|t| t.code == 1001 && t.value.trim().eq_ignore_ascii_case(super::wallgen::APP));
            let end = at.map_or(0, |a| x.iter().skip(a + 1).position(|t| t.code == 1001).map_or(x.len(), |i| a + 1 + i));
            at.and_then(|a| x.get(a + 4..end))
                .unwrap_or_default()
                .iter()
                .filter(|t| t.code == 1000 && !["type:", "name:", "area_sf:", "basis:"].iter().any(|k| t.value.starts_with(k)))
                .map(|t| t.value.clone())
                .collect()
        })
        .unwrap_or_default();
    let Some(h) = super::bspec::add_room_element(s.doc_mut()?, sp, &m.level, outline, &m.name, off, &[basis.to_string()]) else { return Ok(false) };
    // Its number, ceiling, finish and the rest as they were (the new element's defaults replaced).
    let _ = s.doc_mut()?.modify_entity(h, |e| {
        let mut x = e.common.xdata.to_vec();
        for t in &old {
            if let Some((key, value)) = t.split_once(':') {
                super::bspec::set_made_tag(&mut x, &format!("{key}:"), value);
            }
        }
        e.common.xdata = x.into();
    });
    s.doc_mut()?.remove_entity(m.handle);
    Ok(true)
}

/// Removes the room elements whose middle is outside their level's shell (the levels stacked:
/// back to the level's own plan first), but a room outside the building by design (a patio
/// traced to its slab edge, [`super::bspec::outdoor_room`]); how many.
pub(super) fn drop_rooms_outside_shell(s: &mut Session, shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)]) -> Result<usize> {
    if shells.is_empty() {
        return Ok(0);
    }
    let d = s.doc()?;
    let offsets = super::bimlook::stack_offsets(d);
    // A room outside the building by design (a patio traced to its slab edge) stays.
    let outdoor: std::collections::HashSet<cadaddy_doc::Handle> =
        d.model.iter().filter(|e| super::bspec::outdoor_room(e)).map(|e| e.handle).collect();
    let gone: Vec<cadaddy_doc::Handle> = super::bspec::room_elements(d)
        .iter()
        .filter(|r| !outdoor.contains(&r.handle))
        .filter(|r| {
            let Some((_, rects)) = shells.iter().find(|(l, _)| l.eq_ignore_ascii_case(&r.level)) else { return false };
            let b = cadaddy_geom::Bounds2::from_points(r.outline.iter().copied());
            if b.is_empty() {
                return false;
            }
            let off = offsets.iter().find(|(l, _)| l.eq_ignore_ascii_case(&r.level)).map_or(cadaddy_geom::Vec2::new(0.0, 0.0), |o| o.1);
            let c = b.center() - off;
            !rects.iter().any(|[a, z]| c.x >= a.x && c.x <= z.x && c.y >= a.y && c.y <= z.y)
        })
        .map(|r| r.handle)
        .collect();
    for h in &gone {
        s.doc_mut()?.remove_entity(*h);
    }
    Ok(gone.len())
}

/// A ceiling height tag of a reflected ceiling plan, feet: `8' - 0"`, `7'-6" A.F.F.`, `8'-6" AFF`,
/// `CLG HT 8'-6"`, `8'-6" CLG` ([`super::ceilheight::height_note`]), between 6'-6" and 20' and
/// nothing else in the text. Not a stair's `7'-6" ABOVE LANDING` (its height is from the landing)
/// or a dimension's note.
pub(super) fn ceiling_height_tag(t: &str) -> Option<f64> {
    super::ceilheight::height_note(t).map(|(ft, _)| ft)
}

/// A shell strip narrower than this is a sliver (a wall's thickness), feet.
pub(super) const SHELL_SLIVER_FT: f64 = 2.0;

/// Rooms two storeys must share, agreeing on one shift, for one to be stacked on the other by
/// them (Q6735: at least three).
pub(super) const MIN_REGISTER_ROOMS: usize = 3;
/// How far two stacked storeys' rooms may lie off each other and the stack stand, feet. More
/// and the storey is restacked by its rooms (Q6735); a stack no check confirms is asked about.
pub(super) const MAX_REGISTER_FT: f64 = 3.0;

/// What [`register_storeys_by_rooms`] did: the storeys moved (and by how much), the levels it
/// placed, why the others weren't, and (measuring only) each storey's rooms' shift off the one
/// under it, feet.
#[derive(Default)]
pub(super) struct RoomStack {
    pub(super) moved: Vec<String>,
    pub(super) placed: Vec<String>,
    pub(super) not: Vec<String>,
    pub(super) off: Vec<(String, String, f64)>,
}

/// B4-016: each storey with a base, from the second up, stacked on the storey under it by the
/// room numbers both print (`312` over `212`: the same room the floor below has, same number
/// after the level's digit): the middle of the paired rooms' shifts, where at least
/// [`MIN_REGISTER_ROOMS`] pair up and most of them agree within a foot (the best rigid fit of
/// the rooms). Q6735: however far it is from where its shell's corner put it (a stray wall piece
/// outside the face pulled that corner 4-7 ft and the storey with it; the rooms are where the
/// plans put them). With `apply` false nothing moves: each paired storey's shift is measured
/// (`off`), the check that a stack stands.
pub(super) fn register_storeys_by_rooms(d: &cadaddy_doc::Drawing, sp: &mut cadaddy_walk3d::BuildingSpec, apply: bool) -> RoomStack {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let numbers = super::identity::number_texts(d);
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    // A level's rooms by their number after its digit (`12` for `312` on Level 3).
    let rooms = |region: &[f64; 4], code: &str| -> Vec<(String, [f64; 2])> {
        numbers
            .iter()
            .filter(|(k, at)| k.len() >= 3 && k.starts_with(code) && inside(region, *at))
            .map(|(k, at)| (k[code.len()..].to_string(), *at))
            .collect()
    };
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let mut floors: Vec<usize> = (0..sp.levels.len())
        .filter(|i| {
            let l = &sp.levels[*i];
            l.sheet.is_none()
                && l.region.is_some()
                && l.base.is_some()
                && digits(&l.name).len() == 1
                && !super::wallgen::roof_level(&sp.levels, &l.name)
        })
        .collect();
    floors.sort_by(|a, b| sp.levels[*a].elevation_ft.total_cmp(&sp.levels[*b].elevation_ft));
    let mut out = RoomStack::default();
    for w in floors.windows(2) {
        let (lo, hi) = (&sp.levels[w[0]], &sp.levels[w[1]]);
        let (Some(rlo), Some(rhi), Some(blo), Some(bhi)) = (lo.region, hi.region, lo.base, hi.base) else { continue };
        let (mine, theirs) = (rooms(&rhi, &digits(&hi.name)), rooms(&rlo, &digits(&lo.name)));
        let (name, below) = (hi.name.clone(), lo.name.clone());
        // The rooms both print, paired by the fit (its scale near 1; a pair is the places nearest
        // each other after it).
        let Some(fit) = cadaddy_mepfix::tagid::fit_by_tags(&mine, &theirs, 2.0 * upf, (0.98, 1.02)) else {
            out.not.push(format!("{name} onto {below}: no fit ({} and {} room numbers)", mine.len(), theirs.len()));
            continue;
        };
        let mut pairs: Vec<[f64; 2]> = Vec::new();
        for k in &fit.matched {
            let best =
                mine.iter().filter(|(m, _)| m == k).flat_map(|(_, a)| theirs.iter().filter(|(t, _)| t == k).map(move |(_, b)| (*a, *b))).min_by(
                    |x, y| {
                        let dist = |(a, b): &([f64; 2], [f64; 2])| {
                            let q = fit.sim.apply(*a);
                            (q[0] - b[0]).hypot(q[1] - b[1])
                        };
                        dist(x).total_cmp(&dist(y))
                    },
                );
            if let Some((a, b)) = best {
                pairs.push([b[0] - a[0], b[1] - a[1]]);
            }
        }
        // A plain shift: the middle of the pairs' shifts, most of them within a foot of it.
        let t = [median(pairs.iter().map(|p| p[0]).collect()), median(pairs.iter().map(|p| p[1]).collect())];
        let agree = pairs.iter().filter(|p| (p[0] - t[0]).hypot(p[1] - t[1]) <= upf).count();
        if agree < MIN_REGISTER_ROOMS || (agree as f64) < 0.7 * pairs.len() as f64 {
            out.not.push(format!("{name} onto {below}: {} rooms paired, {agree} agree on a shift", pairs.len()));
            continue;
        }
        // Same room, same place in the building: p_hi - base_hi = p_lo - base_lo.
        let base = [blo[0] - t[0], blo[1] - t[1]];
        let moved = (base[0] - bhi[0]).hypot(base[1] - bhi[1]) / upf;
        if !apply {
            out.off.push((name, below, moved));
            continue;
        }
        out.placed.push(name.clone());
        if moved <= 0.05 {
            continue;
        }
        let (dx, dy) = ((base[0] - bhi[0]) / upf, (base[1] - bhi[1]) / upf);
        sp.levels[w[1]].base = Some(base);
        let how = if moved > MAX_REGISTER_FT {
            format!(", restacked: the stack had its rooms {moved:.1}' off, more than {MAX_REGISTER_FT}'")
        } else {
            String::new()
        };
        out.moved.push(format!("{name} by ({dx:.2}', {dy:.2}') onto {below} ({agree} of {} rooms{how})", pairs.len()));
    }
    out
}

/// Each storey of the job's build stacked (B4-016, Q6404, Q6735; see the caller): its base at
/// the corner of its closed loop of exterior walls (`corners`; else its shell's `sh`), then onto
/// the storey under it by their rooms, then by their grids; the stack checked by the rooms and
/// the grids again, a storey no check confirms asked about, and each storey's place reported.
/// The shells go to the spec. A level given a base keeps it. Each storey's place (the report).
pub(super) fn stack_storeys(
    s: &mut Session,
    job: &mut GuidedJob,
    sh: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)],
    corners: &[(String, cadaddy_geom::Vec2)],
) -> Result<Vec<String>> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(Vec::new()) };
    let mut set = Vec::new();
    let mut by_corner: Vec<(String, [f64; 2])> = Vec::new();
    for (name, rects) in sh {
        let Some(l) = sp.levels.iter_mut().find(|l| l.name.eq_ignore_ascii_case(name) && l.base.is_none()) else { continue };
        let corner = corners
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, c)| [c.x, c.y])
            .unwrap_or_else(|| rects.iter().fold([f64::INFINITY; 2], |c, [a, b]| [c[0].min(a.x).min(b.x), c[1].min(a.y).min(b.y)]));
        if corner.iter().all(|v| v.is_finite()) {
            l.base = Some(corner);
            set.push(l.name.clone());
            by_corner.push((l.name.clone(), corner));
        }
    }
    if !set.is_empty() {
        progress_line(&format!("  storeys stacked by their shells' corners: {}", set.join(", ")));
    }
    // Then each storey onto the one under it by the rooms they share (a typical floor's
    // 3NN over 2NN): a shell drawn a foot off on one sheet no longer moves that storey, and a
    // stack whose rooms lie more than 3' off is restacked by them (Q6735).
    let rooms = register_storeys_by_rooms(s.doc()?, &mut sp, true);
    if !rooms.moved.is_empty() {
        progress_line(&format!("  storeys lined up on the rooms of the one under them: {}", rooms.moved.join("; ")));
    }
    if !rooms.not.is_empty() {
        progress_line(&format!("  storeys not lined up by their rooms: {}", rooms.not.join("; ")));
    }
    // Then by the grids of their architectural plans, where those agree: a shell's corner
    // differs by the wall build-up from floor to floor, the grid lines don't (Q6404).
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let before_grids: Vec<(String, Option<[f64; 2]>)> = sp.levels.iter().map(|l| (l.name.clone(), l.base)).collect();
    let (moved, not, grid_off) = super::grids::align_storeys(s.doc()?, &mut sp, MAX_REGISTER_FT * upf);
    if !moved.is_empty() {
        progress_line(&format!("  storeys lined up on their grids: {}", moved.join("; ")));
    }
    if !not.is_empty() {
        progress_line(&format!("  storeys not lined up by their grids: {}", not.join("; ")));
    }
    // Q6735: the stack stands only where the rooms (and the grids) confirm it: each storey's
    // rooms measured again on the one under it, and the grids' measure. A storey still off
    // by more than 3' is asked about; each storey's offset from its corner, and what placed
    // it, reported.
    let check = register_storeys_by_rooms(s.doc()?, &mut sp.clone(), false);
    let by_grids: Vec<String> =
        sp.levels.iter().filter(|l| before_grids.iter().any(|(n, b)| *n == l.name && *b != l.base)).map(|l| l.name.clone()).collect();
    let report = storey_stack_report(&sp, &by_corner, &rooms.placed, &by_grids);
    if !report.is_empty() {
        progress_line(&format!("  storeys stacked: {}", report.join("; ")));
    }
    let mut doubts: Vec<String> = check
        .off
        .iter()
        .filter(|(_, _, ft)| *ft > MAX_REGISTER_FT)
        .map(|(l, below, ft)| format!("{l}: its rooms lie {ft:.1}' off {below}'s"))
        .collect();
    // A storey the grids put further off than a sheet is drawn off (onto the lowest storey's
    // grids), whether the rooms placed it or nothing did: the two checks disagree.
    doubts.extend(grid_off.iter().map(|(l, inches)| format!("{l}: its grids put it {inches:.1}\" off")));
    if !doubts.is_empty() {
        progress_line(&format!("  storeys no check confirms the stack of: {}", doubts.join("; ")));
        let qid = job.next_qid(StageName::BimBuild);
        let q = Question {
            id: qid,
            stage: StageName::BimBuild,
            question: format!(
                "These storeys may not stack on the ones under them: {}. Keep the stack as built, or line them up (grids.align, or each level's base)?",
                doubts.join("; ")
            ),
            why: format!(
                "the storeys were stacked by their exterior walls' corners and restacked by their rooms where at least {MIN_REGISTER_ROOMS} agree; the rooms or the grids still measure these more than {MAX_REGISTER_FT}' off, and no check could restack them"
            ),
            choices: vec!["Keep the stack as built".into(), "Line them up by hand".into()],
            evidence: Some(QuestionEvidence {
                crop_png_path: None,
                sheet: None,
                at: None,
                values: Some(json!({"storeys": doubts, "stacked": report})),
                handles: Vec::new(),
                tiled_crops: None,
                leftovers: Vec::new(),
            }),
            default: Some("Keep the stack as built".into()),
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
    // The shells go to the build: a wall line well past its storey's is none of its walls.
    // Without their slivers (a strip a wall thick: a stray wall line traced into the shell,
    // L4's ran 7' past the building), so the stray line is measured from the floor.
    let sliver = SHELL_SLIVER_FT * if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    sp.shells = sh
        .iter()
        .map(|(n, rects)| (n.clone(), rects.iter().filter(|[a, b]| (b.x - a.x).abs() >= sliver).map(|[a, b]| [a.x, a.y, b.x, b.y]).collect()))
        .collect();
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    Ok(report)
}

/// Each storey's final place in the stack (Q6735): its offset from the corner of its exterior
/// walls' loop (feet; its base given, else 0), and what placed it: the grids, the rooms of the
/// storey under it, or that corner.
pub(super) fn storey_stack_report(
    sp: &cadaddy_walk3d::BuildingSpec,
    by_corner: &[(String, [f64; 2])],
    by_rooms: &[String],
    by_grids: &[String],
) -> Vec<String> {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let mut levels: Vec<&cadaddy_walk3d::Level> = sp.levels.iter().filter(|l| by_corner.iter().any(|(n, _)| *n == l.name)).collect();
    levels.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
    levels
        .iter()
        .filter_map(|l| {
            let (_, c) = by_corner.iter().find(|(n, _)| *n == l.name)?;
            let b = l.base?;
            let how = if by_grids.contains(&l.name) {
                "its grids"
            } else if by_rooms.contains(&l.name) {
                "the rooms under it"
            } else {
                "its exterior walls' corner"
            };
            Some(format!("{} by {how}, ({:.2}', {:.2}') off that corner", l.name, (b[0] - c[0]) / upf, (b[1] - c[1]) / upf))
        })
        .collect()
}

/// How far under the next floor a ceiling is at most (the slab and a plenum's least), feet.
pub(super) const CEILING_UNDER_FLOOR_FT: f64 = 0.5;

/// The ceiling areas the reflected ceiling plans' views give (a view titled REFLECTED CEILING or
/// RCP, its levels from its title: `SECOND-FOURTH FLOOR` is levels 2 to 4): each view registered
/// onto its level's floor plan by the room numbers both print (a typical floor's view by its
/// numbers with that floor's digit), each height tag's area the floor around it on the level's
/// floor grid (or the corridor, stair or hoistway it is on), at that height. And what was read.
///
/// `sheets`: the job's ceiling plan sheets. One whose view no title reads (Q6898: its title
/// lettered no larger than the scale line under it) is read whole ([`rcp_sheet_views`]).
/// `traced`: the rooms the rooms stage traced (spec level, outline, number or name), a tag's
/// area where the level has no floor grid and no circulation space holds it.
pub(super) fn rcp_ceiling_areas(
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    sheets: &[&SheetRegion],
    traced: &[(String, Vec<[f64; 2]>, String)],
) -> (Vec<cadaddy_walk3d::CeilingArea>, Vec<String>) {
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let texts = cadaddy_mepfix::sheet_facts::texts(d);
    let views = cadaddy_mepfix::sheet_facts::view_titles(d, &texts);
    let numbers = super::identity::number_texts(d);
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let mut out: Vec<cadaddy_walk3d::CeilingArea> = Vec::new();
    let mut report = Vec::new();
    let mut floors: BTreeMap<String, Option<super::wallgen::Floors>> = BTreeMap::new();
    // The spec levels a title's level codes name.
    let levels_of = |codes: &[String]| -> Vec<String> {
        codes.iter().filter_map(|code| sp.levels.iter().find(|l| digits(&l.name) == *code && l.sheet.is_none()).map(|l| l.name.clone())).collect()
    };
    let mut rcp_views: Vec<RcpView> = views
        .iter()
        .take(200)
        .filter(|v| is_rcp_title(&v.title))
        .filter_map(|v| {
            let mut levels = levels_of(&cadaddy_mepfix::sheet_reader::detect_levels(&v.title));
            let strict = levels.is_empty();
            if levels.is_empty() {
                // A title naming no floor (`REFLECTED CEILING PLAN`, Q6898): its sheet's level,
                // else the building's one storey.
                levels = sheets.iter().filter(|sh| inside(&sh.rect, v.at)).flat_map(|sh| levels_of(&sh.all_levels())).collect();
                if levels.is_empty() {
                    levels.extend(super::ceilheight::one_storey(sp));
                }
            }
            Some(RcpView { title: v.title.clone(), at: v.at, region: v.region?, levels, strict })
        })
        .collect();
    rcp_views.extend(rcp_sheet_views(sp, sheets, &rcp_views, &texts, &levels_of));
    // A point's view: of the views whose block holds it, the one whose title is nearest under it
    // (a sheet of two stacked RCPs gives both the whole sheet as their block).
    let owner = |p: [f64; 2]| -> Option<usize> {
        rcp_views
            .iter()
            .enumerate()
            .filter(|(_, v)| inside(&v.region, p) && v.at[1] < p[1])
            .min_by(|a, b| (p[1] - a.1.at[1]).total_cmp(&(p[1] - b.1.at[1])))
            .map(|(i, _)| i)
    };
    let least = super::ceilheight::Rule::load().least_tag_ft;
    for (vi, v) in rcp_views.iter().enumerate() {
        let region = v.region;
        // On the ceiling plan's own sheet (a view's block can take in the sheets laid beside it).
        let on_sheet = |p: [f64; 2]| sheets.is_empty() || sheets.iter().any(|r| inside(&r.rect, p));
        let mine_only = |p: [f64; 2]| inside(&region, p) && on_sheet(p) && owner(p).is_none_or(|o| o == vi);
        let tags: Vec<(String, [f64; 2])> = numbers.iter().filter(|(_, at)| mine_only(*at)).cloned().collect();
        // A view read whole, or one whose title names no level, holds its details' dimension
        // strings and the mounting heights of its notes too: a bare height there is a ceiling
        // tag only as one is printed ([`ceiling_tag_form`]), never under the least ceiling.
        let local: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().filter(|x| mine_only([x.at.x, x.at.y])).collect();
        let heights: Vec<([f64; 2], f64)> = local
            .iter()
            .filter_map(|x| Some((x, ceiling_height_tag(&x.value)?)))
            .filter(|(x, ft)| !v.strict || (*ft >= least - 1e-6 && ceiling_tag_form(x, &local)))
            .map(|(x, ft)| ([x.at.x, x.at.y], ft))
            .collect();
        if v.levels.is_empty() {
            report.push(format!("{}: no level (its title names none the building has)", v.title));
        }
        for level_name in &v.levels {
            let Some(level) = sp.levels.iter().find(|l| l.name == *level_name) else { continue };
            let code = digits(&level.name);
            let Some(plan) = level.region else { continue };
            // The view's room numbers as this floor prints them.
            let mine: Vec<(String, [f64; 2])> = tags
                .iter()
                .map(|(k, at)| {
                    let swapped = if k.len() >= 3 && k.chars().next().is_some_and(|c| c.is_ascii_digit()) && code.len() == 1 {
                        format!("{code}{}", &k[1..])
                    } else {
                        k.clone()
                    };
                    (swapped, *at)
                })
                .collect();
            let theirs: Vec<(String, [f64; 2])> = numbers.iter().filter(|(_, at)| inside(&plan, *at)).cloned().collect();
            let by_tags = cadaddy_mepfix::tagid::fit_by_tags(&mine, &theirs, 2.0 * upf, (0.9, 1.1)).filter(|f| f.matched.len() >= 4);
            // Sheets are imported at their printed scales: a ceiling plan lies on its floor plan
            // about one to one, unturned. A room number fit that scales or turns it is chance
            // (Q6898: an RCP printing its room tags feet from the plan's, the plan's door tags
            // sharing the numbers): the view is laid on the plan by its linework instead.
            let plausible = |f: &cadaddy_mepfix::tagid::TagFit| {
                let (sc, turn) = (f.sim.a.hypot(f.sim.b), f.sim.b.atan2(f.sim.a).to_degrees());
                (sc - 1.0).abs() <= RCP_ONE_TO_ONE && turn.abs() <= RCP_MOST_TURN_DEG
            };
            let (fit, how) = match by_tags {
                Some(f) if plausible(&f) => (Some(f), String::new()),
                other => {
                    let said = other.as_ref().map_or_else(
                        || "room numbers don't match the floor plan".to_string(),
                        |f| {
                            format!(
                                "the room numbers' fit scales it {:.3} and turns it {:.1} deg",
                                f.sim.a.hypot(f.sim.b),
                                f.sim.b.atan2(f.sim.a).to_degrees()
                            )
                        },
                    );
                    match rcp_linework_fit(d, &region, &sheets.iter().map(|r| r.rect).collect::<Vec<_>>(), &plan, upf) {
                        Some(sim) => (
                            Some(cadaddy_mepfix::tagid::TagFit { sim, matched: Vec::new(), residual: 0.0 }),
                            format!(", laid on the plan by its linework ({said})"),
                        ),
                        None => {
                            report
                                .push(format!("{} on {}: not registered ({said}; its linework doesn't lie on the floor plan)", v.title, level.name));
                            continue;
                        }
                    }
                }
            };
            let Some(fit) = fit else { continue };
            let grid = floors.entry(level.name.clone()).or_insert_with(|| super::wallgen::room_floors(d, sp, &level.name));
            let mut found = 0usize;
            let mut set: Vec<String> = Vec::new();
            // Where the other tags went: off the plan, in no room or corridor, in an area set.
            let (mut off, mut neither, mut again, mut above) = (0usize, 0usize, 0usize, 0usize);
            let mut landed = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            for (at, ft) in &heights {
                let q = fit.sim.apply(*at);
                landed = [landed[0].min(q[0]), landed[1].min(q[1]), landed[2].max(q[0]), landed[3].max(q[1])];
                if !inside(&plan, q) {
                    off += 1;
                    continue;
                }
                // A ceiling at or over the next floor (less its slab) is none this storey can
                // have: a misread tag, or another level's.
                if level.height_ft.is_finite() && level.height_ft > 0.0 && *ft > level.height_ft - CEILING_UNDER_FLOOR_FT {
                    above += 1;
                    continue;
                }
                let p = cadaddy_geom::Vec2::new(q[0], q[1]);
                // The floor area round the tag, and its room: the circulation space's name, else the
                // room number printed inside it.
                // Else the room the rooms stage traced round it (Q6898: a storey with no floor grid).
                let of_rects = |rects: Vec<[[f64; 2]; 2]>| cadaddy_walk3d::Circulation { rects, ..Default::default() }.outline();
                let (outline, mut room): (Option<Vec<[f64; 2]>>, Option<String>) = match grid.as_mut().map(|g| g.room_at(p)) {
                    Some(Ok((_, rects))) => (Some(of_rects(rects.iter().map(|[a, b]| [[a.x, a.y], [b.x, b.y]]).collect())), None),
                    _ => match sp.circulation.iter().find(|c| c.level.eq_ignore_ascii_case(&level.name) && c.holds(q)) {
                        Some(c) => (Some(of_rects(c.rects.clone())), Some(c.name.clone())),
                        None => traced
                            .iter()
                            .find(|(l, o, _)| {
                                l.eq_ignore_ascii_case(&level.name)
                                    && o.len() >= 3
                                    && cadaddy_geom::point_in_polygon(&o.iter().map(|v| cadaddy_geom::Vec2::new(v[0], v[1])).collect::<Vec<_>>(), p)
                            })
                            .map_or((None, None), |(_, o, label)| (Some(o.clone()), Some(label.clone()))),
                    },
                };
                let Some(outline) = outline else {
                    neither += 1;
                    continue;
                };
                if outline.len() < 3 {
                    neither += 1;
                    continue;
                }
                // A second tag in an area already set: the first stands.
                if out.iter().any(|c| {
                    c.level == level.name
                        && cadaddy_geom::point_in_polygon(&c.outline.iter().map(|p| cadaddy_geom::Vec2::new(p[0], p[1])).collect::<Vec<_>>(), p)
                }) {
                    again += 1;
                    continue;
                }
                if room.is_none() {
                    // The room number printed in the area: one of the building's rooms first (a
                    // detail callout's `A401` prints in rooms too, Q6898).
                    let poly: Vec<cadaddy_geom::Vec2> = outline.iter().map(|p| cadaddy_geom::Vec2::new(p[0], p[1])).collect();
                    let held: Vec<&String> = numbers
                        .iter()
                        .filter(|(_, at)| inside(&plan, *at) && cadaddy_geom::point_in_polygon(&poly, cadaddy_geom::Vec2::new(at[0], at[1])))
                        .map(|(n, _)| n)
                        .take(64)
                        .collect();
                    let a_room = |n: &str| sp.rooms.iter().any(|r| r.number.as_deref().is_some_and(|m| m.trim().eq_ignore_ascii_case(n)));
                    room = held.iter().find(|n| a_room(n)).or(held.first()).map(|n| (*n).clone());
                }
                out.push(cadaddy_walk3d::CeilingArea {
                    level: level.name.clone(),
                    room,
                    outline,
                    height_ft: *ft,
                    grid: None,
                    ceiling_type: None,
                    guess: None,
                    source: Some(format!("{} ceiling tag on {}", ft_in_label(*ft), v.title)),
                });
                found += 1;
                if set.len() < 24 {
                    set.push(format!("{} {}", out.last().and_then(|a| a.room.clone()).unwrap_or_else(|| "?".into()), ft_in_label(*ft)));
                }
            }
            // Tags off the plan: where the fit put them, against the plan, to see why.
            let why = if off > 0 || neither > 0 {
                let r = |v: f64| v.round();
                let traced_here = traced.iter().filter(|(l, _, _)| l.eq_ignore_ascii_case(&level.name)).count();
                format!(
                    " [fit scale {:.3}, shift ({}, {}); plan [{}, {}, {}, {}]; tags landed [{}, {}, {}, {}]; floor grid {}, {traced_here} traced rooms]",
                    fit.sim.a.hypot(fit.sim.b),
                    r(fit.sim.tx),
                    r(fit.sim.ty),
                    r(plan[0]),
                    r(plan[1]),
                    r(plan[2]),
                    r(plan[3]),
                    r(landed[0]),
                    r(landed[1]),
                    r(landed[2]),
                    r(landed[3]),
                    if grid.is_some() { "read" } else { "none" }
                )
            } else {
                String::new()
            };
            report.push(format!(
                "{} on {}: {found} ceiling areas from {} height tags ({} room numbers matched{how}; {again} more in an area already set, {neither} in no room or corridor, {off} off the plan, {above} at or over the next floor){why}: {}",
                v.title,
                level.name,
                heights.len(),
                fit.matched.len(),
                set.join(", ")
            ));
        }
    }
    (out, report)
}

/// How far (in letter heights) a ceiling word stands beside the height it marks.
const RCP_WORD_REACH: f64 = 12.0;
/// How far (in letter heights) the lines of one ceiling tag stand apart.
const RCP_STACK_REACH: f64 = 2.2;
/// How far from one to one a ceiling plan's fit onto its floor plan may scale it.
const RCP_ONE_TO_ONE: f64 = 0.03;
/// How far a ceiling plan's fit onto its floor plan may turn it, degrees.
const RCP_MOST_TURN_DEG: f64 = 1.0;
/// A line across this share of a ceiling plan's view is its sheet's border or frame.
const RCP_FRAME_SHARE: f64 = 0.9;

/// A ceiling plan's view (`region`, on one of `sheets`) laid on its level's floor plan (`plan`)
/// by its linework, one to one (Q6898; as a level's view is laid on its plan): the largest
/// block of its lines on the plan's lines. None where it doesn't lie on them.
fn rcp_linework_fit(
    d: &cadaddy_doc::Drawing,
    region: &[f64; 4],
    sheets: &[[f64; 4]],
    plan: &[f64; 4],
    upf: f64,
) -> Option<cadaddy_mepfix::tagid::Sim> {
    let inside =
        |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]);
    let k_in = upf / 12.0;
    let (mut view, mut floor) = (Vec::new(), Vec::new());
    let (w, h) = ((region[2] - region[0]).abs(), (region[3] - region[1]).abs());
    for e in super::bspec::plan_objects(d) {
        let b = cadaddy_doc::entity_bounds(d, e, 0);
        if b.is_empty() {
            continue;
        }
        let c = b.center();
        if inside(plan, c) {
            floor.push(e);
        } else if inside(region, c)
            && (sheets.is_empty() || sheets.iter().any(|r| inside(r, c)))
            // Not the sheet's border or the view's frame round it.
            && b.max.x - b.min.x < RCP_FRAME_SHARE * w
            && b.max.y - b.min.y < RCP_FRAME_SHARE * h
        {
            view.push(e);
        }
    }
    let pts = super::grids::largest_block(&super::grids::line_samples(&view, 12.0 * k_in), 48.0 * k_in);
    let tgt = super::grids::line_samples(&floor, 12.0 * k_in);
    let (s, t, score, margin) = super::grids::linework_fit_within(&pts, &tgt, k_in, 1.0 - RCP_ONE_TO_ONE, 1.0 + RCP_ONE_TO_ONE)?;
    if !(score >= LEVEL_VIEW_F1 && margin >= 0.03) {
        return None;
    }
    // A fit a few percent off one to one is its sampling's error: one to one about the view's
    // middle.
    let mid = pts.iter().fold(cadaddy_geom::Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / pts.len().max(1) as f64);
    let t = t + mid * (s - 1.0);
    Some(cadaddy_mepfix::tagid::Sim::scale_offset(1.0, [t.x, t.y]))
}

/// A reflected ceiling plan's view: its title, where the title is, its block, the spec levels it
/// is the ceiling plan of, and whether its heights are read strictly (a whole sheet no view title
/// reads, or a view whose title names no level: [`ceiling_tag_form`]).
struct RcpView {
    title: String,
    at: [f64; 2],
    region: [f64; 4],
    levels: Vec<String>,
    strict: bool,
}

/// Whether a text reads horizontally.
fn flat(t: &cadaddy_mepfix::sheet_facts::TextItem) -> bool {
    t.rotation.is_finite() && t.rotation.sin().abs() < 0.1 && t.rotation.cos() > 0.0
}

/// Whether a height on a ceiling plan is printed as a ceiling tag (Q6898), not a dimension: worded
/// (`9'-0" AFF`, `CLG HT 9'-0"`), or a bare height with its ceiling word printed beside or under
/// it (`10' - 0"` `A.F.F.`), or with its ceiling type's mark stacked over it (`ACT-2` over
/// `9' - 10"`, `2' x 4' ACT System` over `10' - 0"`: the tag the legend's CEILING TAG draws).
fn ceiling_tag_form(x: &cadaddy_mepfix::sheet_facts::TextItem, texts: &[&cadaddy_mepfix::sheet_facts::TextItem]) -> bool {
    if super::ceilheight::height_note(&x.value).is_some_and(|(_, worded)| worded) {
        return true;
    }
    let h = x.height;
    if !(h.is_finite() && h > 0.0 && flat(x)) {
        return false;
    }
    let near = |o: &cadaddy_mepfix::sheet_facts::TextItem| {
        flat(o) && o.height.is_finite() && o.height >= 0.7 * h && o.height <= 1.4 * h && (o.at.x != x.at.x || o.at.y != x.at.y)
    };
    texts.iter().any(|o| {
        if !near(o) {
            return false;
        }
        let (dx, dy) = (o.at.x - x.at.x, o.at.y - x.at.y);
        if is_ceiling_word(&o.value) {
            // Beside it on its line, or on the line under it.
            return (dy.abs() <= 0.6 * h && dx.abs() <= RCP_WORD_REACH * h) || (dy < 0.0 && -dy <= RCP_STACK_REACH * h && dx.abs() <= 3.0 * h);
        }
        // Its type's mark on the line over it: a short label with a letter, no height itself.
        let v = o.value.trim();
        dy > 0.0
            && dy <= RCP_STACK_REACH * h
            && dx.abs() <= 3.0 * h
            && v.chars().count() <= 32
            && v.chars().any(|c| c.is_ascii_alphabetic())
            && super::ceilheight::height_note(v).is_none()
            && !v.eq_ignore_ascii_case("EQ")
    })
}

/// A title naming a reflected ceiling plan (`REFLECTED CEILING PLAN`, `UNIT RCP`).
pub(crate) fn is_rcp_title(title: &str) -> bool {
    let t = title.to_ascii_uppercase();
    t.contains("REFLECTED CEILING") || t.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "RCP")
}

/// A ceiling word printed on its own beside a height (`A.F.F.`, `AFF`, `CLG`).
fn is_ceiling_word(t: &str) -> bool {
    let w = t.trim().to_ascii_uppercase();
    cadaddy_mepfix::wordrules::words("rooms.ceiling_height_words").contains(&w.as_str())
}

/// The ceiling plan sheets no titled RCP view is on, each read whole as its own view (Q6898: an
/// office letters its view titles no larger than the scale line under them, so no view title is
/// read and the RCP was skipped without a word): its drawing area, on the levels the RCP title
/// printed on it names, else the sheet's own, else the building's one storey.
fn rcp_sheet_views(
    sp: &cadaddy_walk3d::BuildingSpec,
    sheets: &[&SheetRegion],
    titled: &[RcpView],
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    levels_of: &dyn Fn(&[String]) -> Vec<String>,
) -> Vec<RcpView> {
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
    let mut out = Vec::new();
    for sh in sheets.iter().filter(|s| s.kind == "rcp").take(200) {
        if titled.iter().any(|v| inside(&sh.rect, v.at)) {
            continue;
        }
        let area = sh.area.unwrap_or(sh.rect);
        // The RCP title printed on the sheet, the one naming a level first.
        let named: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
            texts.iter().filter(|t| inside(&sh.rect, [t.at.x, t.at.y]) && t.value.len() <= 120 && is_rcp_title(&t.value)).take(50).collect();
        let with_levels = named.iter().map(|t| (t, levels_of(&cadaddy_mepfix::sheet_reader::detect_levels(&t.value)))).find(|(_, l)| !l.is_empty());
        let (title, levels) = match with_levels {
            Some((t, l)) => (t.value.trim().to_string(), l),
            None => {
                let mut l = levels_of(&sh.all_levels());
                if l.is_empty() {
                    l.extend(super::ceilheight::one_storey(sp));
                }
                (named.first().map_or_else(|| "REFLECTED CEILING PLAN".to_string(), |t| t.value.trim().to_string()), l)
            }
        };
        out.push(RcpView {
            title: format!("{} {title} (the sheet read whole: no view title read on it)", sh.number),
            at: [area[0].min(area[2]), area[1].min(area[3])],
            region: area,
            levels,
            strict: true,
        });
    }
    out
}

/// How far outside its storey's shell (feet) a run, terminal, piece of equipment or device may
/// land and still be in the building.
pub(super) const OUTSIDE_SHELL_FT: f64 = 5.0;

/// Whether `p` lands more than [`OUTSIDE_SHELL_FT`] outside its level's shell (by the level's
/// digits). A level with no shell: never.
pub(super) fn outside_shell(shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)], level: &str, p: [f64; 2], upf: f64) -> bool {
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let k = key(level);
    let m = OUTSIDE_SHELL_FT * upf;
    let mut mine = shells.iter().filter(|(l, r)| !k.is_empty() && key(l) == k && !r.is_empty()).peekable();
    mine.peek().is_some()
        && !mine.any(|(_, rects)| {
            rects.iter().any(|[a, b]| p[0] >= a.x.min(b.x) - m && p[0] <= a.x.max(b.x) + m && p[1] >= a.y.min(b.y) - m && p[1] <= a.y.max(b.y) + m)
        })
}

/// A sheet title naming a wall type (partition) legend: `WALL AND FLOOR TYPES`, `PARTITION TYPES`.
pub(super) fn wall_legend_title(title: &str) -> bool {
    let t = title.to_ascii_uppercase();
    t.contains("PARTITION") || (t.contains("WALL") && t.contains("TYPE"))
}

/// The partition legend sheets' wall types into the spec, and the type of every wall of each level
/// (Q6812), in order: the type tag on it or leadered to it, on its level's plan or on an enlarged
/// plan of its part of the floor (`place`: the job's sheet placer, registering that plan onto
/// the level's); a typical unit plan's tag, in every room of its type; else the type the tagged
/// walls of its thickness and use carry, the legend type its drawn thickness matches, the nearest
/// of its use ([`super::walltypes::fill_marks`]). Never a type made up from a measured thickness;
/// the walls no legend type fits are counted. How every wall is built, so a box on it gets its mud
/// ring. What was read.
pub(super) fn apply_wall_legend(
    s: &Session,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    job: &GuidedJob,
    place: Option<&dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>>,
) -> Result<Vec<String>> {
    let d = s.doc()?;
    let mut report = Vec::new();
    let mut types: Vec<cadaddy_walk3d::WallType> = Vec::new();
    // The structural sheets' framing notes name the stud material a detail leaves out.
    let structural: Vec<([f64; 4], String)> =
        job.sheet_regions.iter().filter(|r| r.discipline.trim().eq_ignore_ascii_case("S")).map(|r| (r.rect, r.number.clone())).collect();
    let framing = super::walltypes::framing_note(d, &structural);
    if let Some(f) = &framing {
        report.push(format!("stud material where a wall type detail names none: {} studs ({})", if f.wood { "wood" } else { "metal" }, f.source));
    }
    for r in job.sheet_regions.iter().filter(|r| r.kind == "legend") {
        let lg = super::walltypes::read_legend(d, Some(r.rect), &r.number, framing.as_ref());
        report.push(format!(
            "{}: {} wall types{}",
            r.number,
            lg.types.len(),
            if lg.report.is_empty() { String::new() } else { format!(" ({})", lg.report.join("; ")) }
        ));
        for t in lg.types {
            if !types.iter().any(|x| x.name.eq_ignore_ascii_case(&t.name)) {
                types.push(t);
            }
        }
    }
    // A type the spec refuses (a layer it can't hold) is left out and said: one legend entry
    // never stops the build.
    let refused: Vec<String> = types
        .iter()
        .filter(|t| {
            let alone = cadaddy_walk3d::BuildingSpec { wall_types: vec![(*t).clone()], ..Default::default() };
            alone.check().iter().any(|i| i.error)
        })
        .map(|t| t.name.clone())
        .collect();
    if !refused.is_empty() {
        report.push(format!("not used (the spec can't hold them): {}", refused.join(", ")));
        types.retain(|t| !refused.contains(&t.name));
    }
    if types.is_empty() {
        return Ok(report);
    }
    sp.wall_types.retain(|w| !types.iter().any(|t| t.name.eq_ignore_ascii_case(&w.name)));
    sp.wall_types.extend(types.iter().cloned());
    let marks: BTreeSet<String> = types.iter().map(|t| t.name.to_ascii_uppercase()).collect();
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(d);
    let inside =
        |r: &[f64; 4], p: cadaddy_geom::Vec2| p.x >= r[0].min(r[2]) && p.x <= r[0].max(r[2]) && p.y >= r[1].min(r[3]) && p.y <= r[1].max(r[3]);
    let levels: Vec<(String, [f64; 4])> = sp
        .levels
        .iter()
        .filter(|l| l.sheet.is_none() && !super::wallgen::roof_level(&sp.levels, &l.name))
        .filter_map(|l| Some((l.name.clone(), l.region?)))
        .collect();
    // A leader is drawn on any layer but the walls' (a face line is no leader).
    let wall_layers: BTreeSet<String> = sp
        .layers
        .iter()
        .filter(|r| matches!(r.role, cadaddy_walk3d::Role::Wall | cadaddy_walk3d::Role::CurtainWall))
        .map(|r| r.layer.to_ascii_uppercase())
        .collect();
    let not_wall = |l: &str| !wall_layers.contains(&l.to_ascii_uppercase());
    // The unit plans' tags, put into every room of their type.
    let stamped = typical_wall_tags(d, job, &marks, &not_wall);
    // The enlarged plans' tags, put onto their levels' plans by their registration.
    let level_names: Vec<(String, [f64; 4])> = levels.clone();
    let enlarged = match place {
        Some(place) => enlarged_wall_tags(d, job, &marks, &not_wall, &level_names, place),
        None => BTreeMap::new(),
    };
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let rules = super::wallcheck::rules();
    let mut typed = Vec::new();
    let mut untyped_total = 0usize;
    for (level, region) in levels {
        let sheet = job
            .sheet_regions
            .iter()
            .find(|r| r.kind == "plan" && r.rect.iter().zip(region).all(|(a, b)| (a - b).abs() < 1e-6 * upf.max(1.0)))
            .map_or_else(|| format!("{level} plan"), |r| r.number.clone());
        let own: Vec<&cadaddy_mepfix::sheet_facts::TextItem> =
            texts.iter().filter(|t| inside(&region, t.at) && marks.contains(&wall_mark_text(&t.value))).collect();
        let leaders = if own.is_empty() { None } else { Some(super::walltypes::Leaders::of(d, Some(region), &not_wall, leader_cell(&own))) };
        let mut tags: Vec<super::walltypes::WallTag> = own
            .iter()
            .map(|t| {
                let (at, tip) = leaders.as_ref().map_or((t.at, None), |l| wall_tag_points(t, l));
                super::walltypes::WallTag { mark: wall_mark_text(&t.value), at, tip, source: sheet.clone() }
            })
            .collect();
        let (n_own, n_leadered) = (tags.len(), tags.iter().filter(|t| t.tip.is_some()).count());
        tags.extend(enlarged.get(&level).into_iter().flatten().cloned());
        let n_enlarged = tags.len() - n_own;
        tags.extend(stamped.get(&digits(&level)).into_iter().flatten().map(|(m, p, view, tip)| super::walltypes::WallTag {
            mark: m.clone(),
            at: *p,
            tip: *tip,
            source: format!("{view} (a typical unit plan's tag)"),
        }));
        let n_unit = tags.len() - n_own - n_enlarged;
        let walls = super::wallgen::planned_walls(d, sp, &level);
        if walls.is_empty() {
            continue;
        }
        let (new, lost) = super::walltypes::plan_marks(&tags, &walls, &level, upf);
        // The walls no tag reached: the tagged walls' type of their thickness and use, else the
        // legend's by thickness (guesses that say why).
        let outside = super::walltypes::outline_walls(&walls);
        let filled = super::walltypes::fill_marks(&walls, &outside, &new, &types, &level, upf, &sheet, (rules.type_fit_in, rules.type_nearest_in));
        untyped_total += filled.untyped.len();
        typed.push(format!(
            "{level} {} of {} walls from tags ({n_own} plan tags, {n_leadered} on leaders; {n_enlarged} enlarged-plan tags; {n_unit} unit-plan tags{}), {} like the tagged walls of their thickness and use, {} by the legend thickness their lines match, {} by the nearest legend thickness, {} untyped",
            new.len(),
            walls.len(),
            if lost > 0 { format!("; {lost} near no wall") } else { String::new() },
            filled.by_tagged,
            filled.by_legend,
            filled.by_nearest,
            filled.untyped.len()
        ));
        sp.walls.retain(|m| !m.level.eq_ignore_ascii_case(&level));
        sp.walls.extend(new);
        sp.walls.extend(filled.marks);
    }
    report.push(format!("walls typed: {}", if typed.is_empty() { "none".to_string() } else { typed.join(", ") }));
    if untyped_total > 0 {
        report.push(format!(
            "{untyped_total} walls left untyped: no tag reaches them and no legend type of their use (outline or inside) is within {} of their drawn thickness; built at their drawn thickness, check them on the plans",
            super::walltypes::frac(rules.type_nearest_in)
        ));
    }
    Ok(report)
}

/// The build-up of each wall type no legend lists (Q6712), before the build lays the trades'
/// pieces: concrete masonry where the documents name block walls of the width the type is drawn
/// at, else the scheduled wall finishes' substrate and panel on studs where they name one and no
/// gypsum board ([`super::wallbuildup`]). Notes on a site or civil sheet are not the building's.
/// Each line says what was given to which type.
pub(super) fn wall_buildup_step(s: &mut Session, job: &GuidedJob) -> Result<Vec<String>> {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(Vec::new()) };
    if !sp.wall_types.iter().any(|t| t.assembly.as_ref().is_none_or(|a| a.layers.is_empty())) {
        return Ok(Vec::new());
    }
    let d = s.doc()?;
    let rules = super::tradeatoms::Rules::default();
    let texts = cadaddy_mepfix::sheet_facts::texts(d);
    let sheets: Vec<([f64; 4], String)> = job.sheet_regions.iter().map(|r| (r.rect, r.number.clone())).collect();
    let site: BTreeSet<String> =
        job.sheet_regions.iter().filter(|r| r.not_built.to_ascii_lowercase().contains("site")).map(|r| r.number.clone()).collect();
    let notes: Vec<super::wallbuildup::MasonryNote> =
        super::wallbuildup::masonry_notes(&texts, &sheets, &rules).into_iter().filter(|n| !site.contains(&n.sheet)).collect();
    let structural: Vec<([f64; 4], String)> =
        job.sheet_regions.iter().filter(|r| r.discipline.trim().eq_ignore_ascii_case("S")).map(|r| (r.rect, r.number.clone())).collect();
    let framing = super::walltypes::framing_note(d, &structural);
    let (stud, why) = super::walltypes::default_studs(framing.as_ref());
    let derived = super::wallbuildup::derive(&mut sp, &notes, (&stud, &why), &rules);
    if !derived.masonry.is_empty() || !derived.finished.is_empty() {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(derived.lines())
}

/// The wall type tags of the architectural enlarged plans of a part of a floor (Q6812): each legend
/// mark one prints (and where its leader lands) put onto its level's plan by the sheet's
/// registration (`place`). A sheet naming its level goes onto that level; one naming none onto
/// every level it registers onto. Typical unit plans are left out (their tags go into every room of
/// their type: [`typical_wall_tags`]). By level name.
pub(super) fn enlarged_wall_tags(
    d: &cadaddy_doc::Drawing,
    job: &GuidedJob,
    marks: &BTreeSet<String>,
    not_wall: &dyn Fn(&str) -> bool,
    levels: &[(String, [f64; 4])],
    place: &dyn Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
) -> BTreeMap<String, Vec<super::walltypes::WallTag>> {
    let mut out: BTreeMap<String, Vec<super::walltypes::WallTag>> = BTreeMap::new();
    let rooms = job_rooms(job);
    let (types, vocabulary) = room_types(&rooms);
    let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let inside = |r: &[f64; 4], p: [f64; 2]| p[0] >= r[0].min(r[2]) && p[0] <= r[0].max(r[2]) && p[1] >= r[1].min(r[3]) && p[1] <= r[1].max(r[3]);
    let refs = job_sheet_refs(job);
    let mut n = 0usize;
    for sh in refs.iter().filter(|r| r.discipline.eq_ignore_ascii_case("A") && r.kind == "enlarged_plan").take(MAX_STAMP_SHEETS) {
        let sub = super::printmep::sheet_drawing(d, sh);
        let texts = cadaddy_mepfix::sheet_facts::texts_with_tags(&sub);
        let mine: Vec<&cadaddy_mepfix::sheet_facts::TextItem> = texts.iter().filter(|t| marks.contains(&wall_mark_text(&t.value))).collect();
        if mine.is_empty() {
            continue;
        }
        let rooms_views: Vec<[f64; 4]> = cadaddy_mepfix::sheet_facts::view_titles(&sub, &texts)
            .into_iter()
            .filter(|v| room_view(&v.title, &types, &vocabulary))
            .filter_map(|v| v.region)
            .collect();
        let leaders = super::walltypes::Leaders::of(&sub, None, not_wall, leader_cell(&mine));
        // Its level, when it names one of the building's.
        let named: Vec<&(String, [f64; 4])> = levels
            .iter()
            .filter(|(l, _)| !digits(&sh.level).is_empty() && digits(l) == digits(&sh.level) && super::printmep::building_level(&sh.level))
            .collect();
        let onto: Vec<&(String, [f64; 4])> = if named.is_empty() { levels.iter().collect() } else { named };
        for t in mine {
            let (centre, tip) = wall_tag_points(t, &leaders);
            if rooms_views.iter().any(|r| inside(r, [centre.x, centre.y])) {
                continue;
            }
            for (level, region) in &onto {
                let Some(m) = place([centre.x, centre.y], level) else { continue };
                let at = m.apply([centre.x, centre.y]);
                if !at.iter().all(|v| v.is_finite()) || !inside(region, at) || n >= MAX_STAMPED {
                    continue;
                }
                let tip = tip.map(|w| m.apply([w.x, w.y])).filter(|w| w.iter().all(|v| v.is_finite())).map(|w| cadaddy_geom::Vec2::new(w[0], w[1]));
                n += 1;
                out.entry(level.clone()).or_default().push(super::walltypes::WallTag {
                    mark: wall_mark_text(&t.value),
                    at: cadaddy_geom::Vec2::new(at[0], at[1]),
                    tip,
                    source: format!("{} (enlarged plan, registered onto the {level} plan)", sh.number),
                });
            }
        }
    }
    out
}

/// How far inside a hoistway's walls (feet) a run must pass to go through it: one along the
/// face of its wall runs beside it.
pub(super) const HOISTWAY_CLEAR_FT: f64 = 0.25;

/// The MEP runs (indices) that pass through an elevator hoistway on their level.
pub(super) fn runs_through_hoistways(runs: &[cadaddy_walk3d::MepRun], circulation: &[cadaddy_walk3d::Circulation], upf: f64) -> Vec<usize> {
    runs.iter().enumerate().filter(|(_, r)| hoistway_crossed(r, circulation, upf).is_some()).map(|(i, _)| i).collect()
}

/// The elevator hoistway of its level (by the level's digits) a run passes through, if any.
pub(crate) fn hoistway_crossed<'a>(
    run: &cadaddy_walk3d::MepRun,
    circulation: &'a [cadaddy_walk3d::Circulation],
    upf: f64,
) -> Option<&'a cadaddy_walk3d::Circulation> {
    let key = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
    let inset = HOISTWAY_CLEAR_FT * upf;
    let level = key(&run.level);
    circulation.iter().filter(|c| c.kind == cadaddy_walk3d::CirculationKind::Hoistway && !level.is_empty() && key(&c.level) == level).find(|c| {
        c.rects
            .iter()
            .map(|[a, b]| [a[0] + inset, a[1] + inset, b[0] - inset, b[1] - inset])
            .filter(|r| r[2] > r[0] && r[3] > r[1])
            .any(|rect| run.points.windows(2).any(|w| crosses_rect(w[0], w[1], &rect)))
    })
}

/// Whether the segment a–b runs through the rectangle `[x0, y0, x1, y1]` (Liang–Barsky): some
/// length of it inside.
pub(super) fn crosses_rect(a: [f64; 2], b: [f64; 2], r: &[f64; 4]) -> bool {
    let d = [b[0] - a[0], b[1] - a[1]];
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-d[0], a[0] - r[0]), (d[0], r[2] - a[0]), (-d[1], a[1] - r[1]), (d[1], r[3] - a[1])] {
        if p == 0.0 {
            if q < 0.0 {
                return false;
            }
        } else if p < 0.0 {
            t0 = t0.max(q / p);
        } else {
            t1 = t1.min(q / p);
        }
    }
    t0 < t1
}

/// The share of its level's rooms a shell must hold to be the building's.
pub(super) const SHELL_ROOMS: f64 = 0.8;
/// A room label this far past its level's walls' extents, feet, is outside the building.
const EXTENTS_PAD_FT: f64 = 1.0;

/// Whether a room's name makes it an exterior space (a patio, a terrace, a porch: wordrules
/// `rooms.exterior_words`, a word of its name): outside the building's walls, never a share of
/// what its shell must hold.
pub(super) fn exterior_room_name(name: &str) -> bool {
    let up = name.to_ascii_uppercase();
    let words = cadaddy_mepfix::wordrules::words("rooms.exterior_words");
    up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| !w.is_empty() && words.contains(&w))
}

/// Whether a shell (rectangles) holds [`SHELL_ROOMS`] of its level's rooms (their label points),
/// and how many it holds. A level with no rooms read takes its shell as it is.
pub(super) fn shell_holds_rooms(rects: &[[cadaddy_geom::Vec2; 2]], rooms: &[[f64; 2]]) -> (bool, usize) {
    let held = rooms.iter().filter(|at| rects.iter().any(|[a, b]| at[0] >= a.x && at[0] <= b.x && at[1] >= a.y && at[1] <= b.y)).count();
    (rooms.is_empty() || held as f64 >= SHELL_ROOMS * rooms.len() as f64, held)
}

pub(super) fn building_levels(job: &GuidedJob) -> Vec<Value> {
    // Site, civil and landscape plans, and plans that name no level, are no storey (MUST 3).
    let rank = |l: &str| (cadaddy_walk3d::levels::code_rank(l).unwrap_or(i32::MAX - 1), l.to_string());
    let plans: Vec<&SheetRegion> = match level_plan_discipline(job) {
        Some(d) => job.sheet_regions.iter().filter(|r| is_floor_plan(r) && r.discipline == d).collect(),
        None => Vec::new(),
    };
    let mut plans = floor_plans_first(job, plans);
    plans.sort_by_key(|r| rank(&r.level));
    // One plan per level, by canonical level name so aliases (R/RF/ROOF/T.O.) merge into one
    // level: the one its region will be (Q6676), so the draft reads the plan the level is built
    // from.
    let mut chosen: Vec<&SheetRegion> = Vec::new();
    for group in plans.chunk_by(|a, b| level_name(&a.level).eq_ignore_ascii_case(&level_name(&b.level))) {
        let ranks: Vec<_> = group.iter().map(|r| plan_rank(job, r)).collect();
        if let Some(r) = level_plan_index(&ranks).and_then(|i| group.get(i)) {
            chosen.push(*r);
        }
    }
    let plans = chosen;
    let index_levels: Vec<Value> = job.index.as_ref().and_then(|i| i.get("levels")).and_then(Value::as_array).cloned().unwrap_or_default();
    let read = |level: &str, key: &str| {
        index_levels
            .iter()
            .find(|l| l.get("name").and_then(Value::as_str).is_some_and(|n| n.eq_ignore_ascii_case(level)))
            .and_then(|l| l.get(key))
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
    };
    // Elevations rise with the level: the readings that break that (a site spot elevation
    // taken for a floor) are no readings; the most that agree win.
    let reads: Vec<Option<f64>> = plans.iter().map(|r| read(&r.level, "elevation_ft")).collect();
    let items: Vec<(Option<i32>, f64, u32)> = plans.iter().zip(&reads).map(|(r, e)| (Some(rank(&r.level).0), e.unwrap_or(f64::NAN), 1)).collect();
    let in_order = cadaddy_walk3d::levels::in_order(&items);
    // An elevation the user gave is the level's, in order or not.
    let given: Vec<Option<f64>> = plans.iter().map(|r| answered_level(job, &r.level).and_then(|a| a.elevation_ft)).collect();
    let read_good = |i: usize| reads.get(i).copied().flatten().filter(|_| in_order.get(i).copied().unwrap_or(false));
    let good = |i: usize| given.get(i).copied().flatten().or_else(|| read_good(i));
    // A mezzanine is a partial floor inside the storey under it (Q6322): it doesn't end that
    // storey, and storeys stack past it.
    let mezzanine: Vec<bool> = plans.iter().map(|r| cadaddy_walk3d::levels::is_mezzanine(&r.level)).collect();
    let is_mezz = |i: usize| mezzanine.get(i).copied().unwrap_or(false);
    // Storeys (mezzanines not counted) from the lowest level to level `j`.
    let storeys_to = |j: usize| (1..=j).filter(|k| !is_mezz(*k)).count();
    let mut out = Vec::new();
    let mut next_elevation = 0.0f64;
    // The storey a mezzanine is inside: its floor's elevation and floor to floor.
    let mut storey: Option<(f64, f64)> = None;
    // The clear height under (and over) a mezzanine, and its floor's structure (rule data).
    let mezz_rule = super::provenance::rule("A-MEZZANINE");
    let clear = Some(mezz_rule.clear_ft).filter(|v| v.is_finite() && *v > 0.0 && *v < 50.0).unwrap_or(7.0);
    let structure = Some(mezz_rule.default_size_in / 12.0).filter(|v| v.is_finite() && *v >= 0.0 && *v < 10.0).unwrap_or(1.0);
    let mezz_under = clear + structure;
    let mezz_storey = 2.0 * clear + structure;
    for (i, r) in plans.iter().enumerate() {
        let name = level_name(&r.level);
        let read_el = reads.get(i).copied().flatten();
        let out_of_order = read_el.is_some() && good(i).is_none();
        if i == 0 {
            // The lowest with no good reading: a storey under the first level read, if any (an
            // elevation the user gave a level above doesn't move it off 0).
            next_elevation = (1..plans.len())
                .filter(|j| !is_mezz(*j))
                .find_map(|j| read_good(j).map(|e| e - DEFAULT_STOREY_FT * storeys_to(j) as f64))
                .unwrap_or(0.0);
        }
        if is_mezz(i)
            && let Some((floor_el, floor_h)) = storey
        {
            let top = floor_el + floor_h;
            // Its own marks, else halfway up the storey, its clear height under it kept (trade
            // practice A-MEZZANINE); it reaches the storey's top.
            let (elevation, read) = match good(i).filter(|e| *e > floor_el && *e < top) {
                Some(e) => (e, true),
                None => {
                    // A storey too low to keep the clear height under it: halfway all the same.
                    let half = floor_el + floor_h / 2.0;
                    let kept = (floor_el + mezz_under).max(half);
                    (if kept < top - 1.0 { kept } else { half }, false)
                }
            };
            let height = top - elevation;
            let ceiling = (height - 1.0).clamp(7.0, 9.0).min(height);
            let mut level = json!({"name": name, "elevation_ft": elevation, "height_ft": height, "ceiling_ft": ceiling, "region": r.plan_rect()});
            if !read {
                level["guess"] = json!(format!(
                    "{} plan {}: a mezzanine; its elevation is not read from the sections{}, so it is set halfway up the storey under it, at {} ({})",
                    name,
                    r.number,
                    if read_el.is_some() { " (the one read is not inside the storey under it)" } else { "" },
                    cadaddy_walk3d::feet(elevation),
                    mezz_rule.basis_for("")
                ));
            }
            out.push(level);
            continue;
        }
        let (elevation, read_elevation) = match good(i) {
            Some(e) => (e, true),
            None => (next_elevation, false),
        };
        // A floor to floor given as an answer is the building's.
        // The user put the level above at an elevation: this one reaches it.
        let in_range = |h: &f64| *h > 0.0 && *h <= 100.0;
        // The next storey up (a mezzanine over this floor is inside its storey).
        let up = (i + 1..plans.len()).find(|j| !is_mezz(*j));
        let to_given = up.and_then(|j| given.get(j).copied().flatten()).map(|up| up - elevation).filter(in_range);
        let (height, read_height) = match to_given.or_else(|| job.storey_ft.or_else(|| read(&r.level, "height_ft")).filter(in_range)) {
            Some(h) => (h, true),
            // A storey with a mezzanine in it keeps the clear height under and over it.
            None if is_mezz(i + 1) => (DEFAULT_STOREY_FT.max(mezz_storey), false),
            None => (DEFAULT_STOREY_FT, false),
        };
        next_elevation = elevation + height;
        storey = Some((elevation, height));
        let mut level = json!({"name": name, "elevation_ft": elevation, "height_ft": height, "ceiling_ft": (height - 2.0).clamp(7.0, 9.0), "region": r.plan_rect()});
        if let (true, Some(e)) = (out_of_order, read_el) {
            level["guess"] = json!(format!(
                "{} plan {}: the elevation read for it, {}, breaks the levels' order, so it is not used; stacked at {}",
                name,
                r.number,
                cadaddy_walk3d::feet(e),
                cadaddy_walk3d::feet(elevation)
            ));
        } else if !(read_height && (read_elevation || job.storey_ft.is_some())) {
            // Stacked at a floor to floor the user gave is no guess either.
            level["guess"] = json!(format!("{} plan {}: floor to floor not read from the sections; {}' assumed", name, r.number, height));
        }
        out.push(level);
    }
    out
}

/// The job's rooms after the build (MUST 2: a room is a label inside a closed boundary of real
/// walls): the rooms stage's reading (each label traced inside its closed outline on its sheet,
/// the title block, border and other sheets' notes left out), and the rooms the model traced
/// inside a level's walls that the reading has not: neither its number (on any level: the
/// model's tag can be read off another floor's sheet) nor its name on its level. The rooms
/// stage's result takes them, its reading's count kept as `read_count`. The model's rooms per
/// level.
pub(super) fn rooms_from_model(s: &mut Session, job: &mut GuidedJob) -> Option<Value> {
    let model = super::rooms3d::model_rooms(s).ok().flatten().filter(|l| !l.is_empty())?;
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").trim().to_ascii_uppercase();
    let mut by_level: BTreeMap<String, usize> = BTreeMap::new();
    for r in &model {
        *by_level.entry(r.get(key::LEVEL).and_then(Value::as_str).unwrap_or("").to_string()).or_default() += 1;
    }
    let mut read: Vec<Value> = job
        .stage(StageName::Rooms)
        .and_then(|st| st.result.as_ref())
        .and_then(|r| r.get("rooms"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // A re-run of the build: the reading is the one before the last build added to it.
    read.retain(|r| r.get("from_model").and_then(Value::as_bool) != Some(true));
    let read_count = read.len();
    let numbers: BTreeSet<String> = read.iter().map(|r| text(r, "number")).filter(|n| !n.is_empty()).collect();
    let mut names: BTreeSet<(String, String)> =
        read.iter().map(|r| (level_name(&text(r, key::LEVEL)).to_ascii_uppercase(), text(r, "name"))).collect();
    let added: Vec<Value> = model
        .into_iter()
        .filter_map(|mut m| {
            let (number, name) = (text(&m, "number"), m.get("name").and_then(Value::as_str).unwrap_or("").to_string());
            // A room known only by a one- or two-character number ("Room 01", no name of its own) is
            // a finish or keynote tag traced in a room.
            let bare_short = name.trim().eq_ignore_ascii_case(&format!("Room {number}")) && number.trim().chars().count() <= 2;
            let room = legible_room_name(&name)
                && super::autospec::room_label(&name)
                && !name.trim().eq_ignore_ascii_case("ROOM")
                && !finish_tag(&m)
                && !bare_short;
            let new = (number.is_empty() || !numbers.contains(&number)) && names.insert((text(&m, key::LEVEL), name.trim().to_ascii_uppercase()));
            if let Some(o) = m.as_object_mut() {
                o.insert("from_model".into(), json!(true));
            }
            (room && new).then_some(m)
        })
        .collect();
    let from_model = added.len();
    let mut rooms = json!({"rooms": read.into_iter().chain(added).collect::<Vec<_>>()});
    let (removed, renamed) = apply_room_answers(job, &mut rooms);
    let list = rooms.get_mut("rooms").map(Value::take).unwrap_or_else(|| json!([]));
    let count = list.as_array().map_or(0, Vec::len);
    if let Some(o) = job.stage_mut(StageName::Rooms).and_then(|st| st.result.as_mut()).and_then(Value::as_object_mut) {
        o.insert("read_count".into(), json!(read_count));
        o.insert("from_model".into(), json!(from_model));
        o.insert("rooms".into(), list);
        o.insert("count".into(), json!(count));
        if removed > 0 {
            o.insert("removed_by_answers".into(), json!(removed));
        }
        if renamed > 0 {
            o.insert("renamed_by_answers".into(), json!(renamed));
        }
    }
    job.audit(
        "rooms_from_model",
        "pipeline",
        None,
        Some(StageName::Rooms),
        Some(json!({"read": read_count, "from_model": from_model, "rooms": count})),
    );
    Some(json!(by_level))
}
