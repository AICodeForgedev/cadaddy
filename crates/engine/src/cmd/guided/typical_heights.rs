//! BIM build: the typical rooms' height notes and interior elevations onto their devices (typical_heights and its passes).

use super::*;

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
pub(super) fn typical_heights_sheet(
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
    let (views, _) = room_views(&sub, &texts, types, vocabulary, rooms);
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
        typical_height_note(&views, inside, t, out, &texts, &segs, ft, &rounds, &mut noted_rounds, &notes, sh, &mut noted, h);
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

/// One height note of a sheet: the devices it marks (by leader, by distance, in its view), given the note's height (a step of [`typical_heights_sheet`]).
fn typical_height_note(
    views: &[(String, [f64; 4], BTreeSet<String>)],
    inside: &dyn Fn(&[f64; 4], cadaddy_geom::Vec2) -> bool,
    t: &&cadaddy_mepfix::sheet_facts::TextItem,
    out: &mut TypicalNotes,
    texts: &[cadaddy_mepfix::sheet_facts::TextItem],
    segs: &[[[f64; 2]; 2]],
    ft: f64,
    rounds: &[([f64; 2], f64)],
    noted_rounds: &mut BTreeSet<usize>,
    notes: &[(&cadaddy_mepfix::sheet_facts::TextItem, f64)],
    sh: &crate::cmd::printmep::SheetRef,
    noted: &mut Vec<NotedView>,
    h: &f64,
) {
    let Some((vi, (title, view, words))) = views
        .iter()
        .enumerate()
        .filter(|(_, (_, r, _))| inside(r, t.at))
        .min_by(|a, b| ((a.1.1[2] - a.1.1[0]) * (a.1.1[3] - a.1.1[1])).total_cmp(&((b.1.1[2] - b.1.1[0]) * (b.1.1[3] - b.1.1[1]))))
    else {
        return;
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
    let label_box = label.map(|o| (o.at, o.at + cadaddy_geom::Vec2::from_angle(o.rotation) * (NOTE_CHAR_W * th * o.value.chars().count() as f64)));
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

/// One pass of the typical rooms' height notes over the devices: the architecture's plans first (the sheets that defer to them), then the rest (a step of [`typical_heights`]).
pub(super) fn typical_heights_pass(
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
        typical_heights_pass_sheet(
            first,
            sheet,
            ft,
            rooms,
            bbox,
            fits,
            si,
            floor_lines,
            k_in,
            used,
            devices,
            drawn,
            schedules,
            out,
            defers,
            &deferral,
        );
    }
    // Then the architecture's interior elevations, for the devices whose sheets send their
    // heights there and still have none.
    if first {
        out.from_elevations +=
            elevation_heights(devices, rooms, elevations, sheets, fits, floor_lines, k_in, |dv| deferral(dv).is_some_and(|w| w.heights));
        out.from_elevations += elevation_luminaires(devices, rooms, elevations, |dv| deferral(dv).is_some_and(|w| w.heights));
    }
}

/// One sheet of a pass of the typical rooms' height notes: each noted view's devices given their heights by the note's text, the room fits and the elevations (a step of [`typical_heights_pass`]).
fn typical_heights_pass_sheet<'d>(
    first: bool,
    sheet: &NotedSheet,
    ft: f64,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>, String)],
    bbox: &dyn Fn(&[cadaddy_geom::Vec2]) -> [f64; 4],
    fits: &mut BTreeMap<(usize, usize, usize), Option<RoomFit>>,
    si: usize,
    floor_lines: &crate::cmd::guided::registration::FloorLines,
    k_in: f64,
    used: &mut BTreeSet<(usize, usize, usize, usize)>,
    devices: &mut [crate::cmd::readers::ReadDevice],
    drawn: &[cadaddy_geom::Vec2],
    schedules: &[cadaddy_walk3d::PanelSchedule],
    out: &mut TypicalNotes,
    defers: &BTreeMap<String, crate::cmd::archauthority::Deferral>,
    deferral: &dyn Fn(&crate::cmd::readers::ReadDevice) -> Option<&'d crate::cmd::archauthority::Deferral>,
) {
    if first && !sheet.architecture {
        return;
    }
    let reach = if first { AFF_DEFERRED_FT * ft } else { AFF_DEVICE_FT * ft };
    for (vi, (v, lines)) in sheet.views.iter().zip(&sheet.lines).enumerate() {
        for (ri, (name, level, outline, number)) in rooms.iter().enumerate().filter(|(_, (n, _, _, _))| type_words(n, None) == v.words) {
            let b = bbox(outline);
            // Only where the view lies on the room by its lines: a share of its box is no
            // place to tell one device from the next.
            let fit = *fits
                .entry((si, vi, ri))
                .or_insert_with(|| rigid_room_fit(lines, v.view, b, floor_lines, ROOM_FIT_MARGIN_FT * ft, 6.0 * k_in).map(|f| f.0));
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
                    let now = devices.get(j).map_or(cadaddy_geom::Vec2::new(f64::NAN, f64::NAN), |dv| cadaddy_geom::Vec2::new(dv.at[0], dv.at[1]));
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
                                    dv.aff_note
                                        .push_str(&format!("; one {fam} of the gang of {} its plan letters under the note, in one box", slots.len()));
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
pub(super) fn gang_mark_words(fam: &str) -> &'static [&'static str] {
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
