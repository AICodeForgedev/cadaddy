//! Keynotes: keynote lists read and applied to the model.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;

/// One box a keynote asks for, where it is.
pub(super) struct KeynoteBox {
    pub(super) sheet: String,
    pub(super) number: String,
    pub(super) text: String,
    pub(super) work: super::keynotes::Work,
    pub(super) level: String,
    /// On its level's plan (drawing units).
    pub(super) plan: cadaddy_geom::Vec2,
    /// The device (its index in the spec's tags) it is, when its tag points at one.
    pub(super) device: Option<usize>,
}

/// A keynote conduit run and what the job says of it (its note, how it runs, its pull tape).
pub(super) struct KeynoteRun {
    pub(super) run: cadaddy_walk3d::MepRun,
    pub(super) sheet: String,
    pub(super) number: String,
    pub(super) text: String,
    pub(super) route: String,
    pub(super) pull_tape: bool,
    pub(super) rating: Option<super::keynotes::Rating>,
}

/// The ceiling at a point of a level: its height (feet over the floor), where that came from,
/// and whether it is a hard lid (gypsum board; none: its type is not known).
pub(super) fn ceiling_at(sp: &cadaddy_walk3d::BuildingSpec, level: &str, p: cadaddy_geom::Vec2) -> (f64, String, Option<bool>) {
    use cadaddy_geom::Vec2;
    let area = sp
        .rcp
        .ceilings
        .iter()
        .filter(|c| c.level.eq_ignore_ascii_case(level) && c.outline.len() >= 3 && c.height_ft.is_finite() && c.height_ft > 0.0)
        .find(|c| cadaddy_geom::point_in_polygon(&c.outline.iter().take(10_000).map(|q| Vec2::new(q[0], q[1])).collect::<Vec<_>>(), p));
    if let Some(c) = area {
        let hard = c
            .ceiling_type
            .as_ref()
            .and_then(|t| sp.ceiling_types.iter().find(|ct| ct.name.eq_ignore_ascii_case(t)))
            .map(|ct| ct.kind == cadaddy_walk3d::CeilingKind::Gypsum);
        let from = c.source.as_deref().map(|s| format!(" ({s})")).unwrap_or_default();
        return (c.height_ft, format!("RCP: the ceiling there{from}"), hard);
    }
    match sp.level(level).filter(|l| l.ceiling_ft.is_finite() && l.ceiling_ft > 0.0) {
        Some(l) => (l.ceiling_ft, "the level's ceiling".into(), None),
        None => {
            let rl = super::conduitroute::rules();
            let c = if rl.route.default_ceiling_ft > 0.0 { rl.route.default_ceiling_ft } else { 9.0 };
            (c, "rule: the default ceiling (the level gives none)".into(), None)
        }
    }
}

/// The fire rating of the floor/ceiling assembly under a level's floor at a point: the rated
/// ceiling type of the level below there.
pub(super) fn floor_rating(sp: &cadaddy_walk3d::BuildingSpec, below: &str, p: cadaddy_geom::Vec2) -> Option<(String, String)> {
    use cadaddy_geom::Vec2;
    sp.rcp
        .ceilings
        .iter()
        .filter(|c| c.level.eq_ignore_ascii_case(below) && c.outline.len() >= 3)
        .find(|c| cadaddy_geom::point_in_polygon(&c.outline.iter().take(10_000).map(|q| Vec2::new(q[0], q[1])).collect::<Vec<_>>(), p))
        .and_then(|c| c.ceiling_type.as_ref())
        .and_then(|t| sp.ceiling_types.iter().find(|ct| ct.name.eq_ignore_ascii_case(t)))
        .and_then(|ct| ct.fire_rating.clone().filter(|r| !r.trim().is_empty()).map(|r| (r, format!("ceiling type {} under the floor", ct.name))))
}

/// A run's length, feet: along its plan path, and up a riser.
pub(super) fn run_length_ft(r: &cadaddy_walk3d::MepRun, upf: f64) -> f64 {
    let plan: f64 = r.points.windows(2).map(|w| if let [a, b] = w { (b[0] - a[0]).hypot(b[1] - a[1]) } else { 0.0 }).sum::<f64>() / upf;
    let up = r.top_ft.map_or(0.0, |t| (t - r.bottoms_ft.first().copied().unwrap_or(t)).abs());
    plan + up
}

/// The penetrations of a keynote's conduit: each rated wall (its type's rating, from the
/// documents) a piece crosses, and each floor a riser passes (the floor/ceiling assembly's rating,
/// else the rating the note keeps), with the firestopping each needs.
pub(super) fn keynote_penetrations(
    sp: &cadaddy_walk3d::BuildingSpec,
    rated: &[super::conduitroute::Rated],
    k: &KeynoteRun,
    upf: f64,
    out: &mut Vec<Value>,
) {
    use cadaddy_geom::Vec2;
    let r = &k.run;
    let fs = &super::conduitroute::rules().firestop;
    let size = super::mepatoms::trade_size(r.size_in[0]);
    let cite = format!("{} keynote {}", k.sheet, k.number);
    let Some(lv) = sp.level(&r.level) else { return };
    let base = lv.elevation_ft;
    let r2 = |v: f64| (v * 100.0).round() / 100.0;
    match r.top_ft {
        Some(top) => {
            let Some(p) = r.points.first().map(|p| Vec2::new(p[0], p[1])) else { return };
            let bottom = r.bottoms_ft.first().copied().unwrap_or(0.0);
            let mut levels: Vec<&cadaddy_walk3d::Level> = sp.levels.iter().collect();
            levels.sort_by(|a, b| a.elevation_ft.total_cmp(&b.elevation_ft));
            for (i, l) in levels.iter().enumerate() {
                let z = l.elevation_ft - base;
                if !(z > bottom && z <= top) || out.len() >= MAX_KEYNOTE_PENETRATIONS {
                    continue;
                }
                // The lowest level's floor has no floor/ceiling assembly under it (a slab on
                // grade): a stub up through it is no rated penetration.
                let Some(below) = i.checked_sub(1).and_then(|j| levels.get(j)).map(|b| b.name.clone()) else { continue };
                let (rating, from) = match floor_rating(sp, &below, p) {
                    Some(v) => v,
                    None => match k.rating.as_ref().filter(|n| n.floors) {
                        Some(n) => (n.words(), format!("{cite}: the rating the note keeps")),
                        None => ("not given".into(), fs.floor_unrated.clone()),
                    },
                };
                out.push(json!({
                    key::KIND: "floor", "floor": l.name, key::LEVEL: r.level, key::SYSTEM: r.system, key::KEYNOTE: cite, "raceway_in": r.size_in[0],
                    "at": [r2(p.x), r2(p.y), r2(z)], "rating": rating, "rating_from": from,
                    "firestop": format!("{} for {size} raceway through the {} floor ({rating})", fs.item, l.name),
                    "source": fs.source,
                }));
            }
        }
        None => {
            for (i, w) in r.points.windows(2).enumerate() {
                let [a, b] = w else { continue };
                let (a, b) = (Vec2::new(a[0], a[1]), Vec2::new(b[0], b[1]));
                let z = (base + r.bottoms_ft.get(i).or(r.bottoms_ft.last()).copied().unwrap_or(0.0)) * upf;
                for wall in rated.iter().filter(|x| x.level.trim().eq_ignore_ascii_case(r.level.trim()) && x.top >= z) {
                    if out.len() >= MAX_KEYNOTE_PENETRATIONS {
                        return;
                    }
                    if !super::conduitroute::crosses(a, b, &wall.hull) {
                        continue;
                    }
                    let at = wall.hull.iter().fold(Vec2::ZERO, |s, p| s + *p) * (1.0 / wall.hull.len().max(1) as f64);
                    let note = k.rating.as_ref().filter(|n| n.walls).map(|n| n.words());
                    out.push(json!({
                        key::KIND: "wall", "wall": wall.handle.hex(), "wall_type": wall.wall_type, key::LEVEL: r.level, key::SYSTEM: r.system,
                        key::KEYNOTE: cite, "raceway_in": r.size_in[0], "at": [r2(at.x), r2(at.y), r2(z / upf - base)],
                        "rating": wall.rating, "rating_from": format!("wall type {}", wall.wall_type), "note_rating": note,
                        "firestop": format!("{} for {size} raceway in a {} wall", fs.item, wall.rating),
                        "source": fs.source,
                    }));
                }
            }
        }
    }
}

/// What a sheet's keynote markers are told by ([`super::keynotes::tags`]): its straight pieces,
/// the keynote boxes the import made blocks, and its circles and other symbols (radius -1: a
/// number right over one's middle is its own, a callout bubble the import made a block).
pub(crate) type MarkerShapes = (Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)>, Vec<[f64; 4]>, Vec<(cadaddy_geom::Vec2, f64)>);

/// A sheet's [`MarkerShapes`].
pub(crate) fn keynote_marker_shapes(sub: &cadaddy_doc::Drawing, texts: &[cadaddy_mepfix::sheet_facts::TextItem]) -> MarkerShapes {
    let rect = texts.iter().fold([f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY], |r, t| {
        [r[0].min(t.at.x), r[1].min(t.at.y), r[2].max(t.at.x), r[3].max(t.at.y)]
    });
    let segs = super::keynotes::sheet_segments(sub, rect);
    let mut shapes: BTreeMap<String, bool> = BTreeMap::new();
    let symbol_boxes: Vec<[f64; 4]> = sub
        .model
        .iter()
        .filter(|e| match &e.kind {
            cadaddy_doc::EntityKind::Insert(ins) => {
                *shapes.entry(ins.block.clone()).or_insert_with(|| symbol_shape(sub, &ins.block).is_some_and(|sh| plain_box(&sh)))
            }
            _ => false,
        })
        .map(|e| cadaddy_doc::entity_bounds(sub, e, 0))
        .filter(|b| !b.is_empty())
        .map(|b| [b.min.x, b.min.y, b.max.x, b.max.y])
        .collect();
    let rounds: Vec<(cadaddy_geom::Vec2, f64)> = sub
        .model
        .iter()
        .filter_map(|e| match &e.kind {
            cadaddy_doc::EntityKind::Circle(c) => Some((c.center.xy(), c.radius)),
            cadaddy_doc::EntityKind::Insert(ins) if !shapes.get(&ins.block).copied().unwrap_or(false) => Some((ins.insert.xy(), -1.0)),
            _ => None,
        })
        .collect();
    (segs, symbol_boxes, rounds)
}

/// A device the keynote step reads: where its symbol is on its sheet, and where it is on its
/// level.
struct KeynoteDev {
    i: usize,
    sheet: String,
    level: String,
    doc: cadaddy_geom::Vec2,
    plan: cadaddy_geom::Vec2,
    junction: bool,
}

/// The electrical keynotes' work ([`super::keynotes`]).
///
/// - Each sheet's keynote lists (number → text) and its markers on the plans, every note.
/// - Each actionable note's boxes where its tags point (a junction box the plan shows takes the
///   note's size, system and kind; else a box of its size at the tag), built as the note says
///   (`<system>_antenna_box`, `<system>_riser_box`) at the ceiling there (the RCP's height).
/// - Its conduit: a riser between each of its boxes floor to floor, stubs into the nearest room so
///   named, runs from each box to its system's riser box on the level (along the space the note
///   names, `ABOVE HARD LID PORTION OF CORRIDOR`: the corridor's lanes, above its ceiling), each
///   with its pull tape; every rated wall it crosses and floor it passes a penetration with its
///   rating and firestop.
/// - Each system's parts the documents must place (rules data [`super::keynotes::systems`]: a
///   head-end and its power, a donor antenna): the panel schedule's circuit that feeds it
///   (`fed_from`), and what no document places `undecided`, with why.
/// - Counts per level: boxes by kind, conduit by size, penetrations.
pub(super) fn keynote_step(s: &mut Session, job: &mut GuidedJob, pages: &[(String, cadaddy_doc::Drawing)], result: &mut Value) -> crate::Result<()> {
    use super::keynotes::{self};

    use cadaddy_geom::Vec2;
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // A sheet by its number (`E-4/3`: E-4's view of level 3).
    let norm = |v: &str| cadaddy_mepfix::printlinks::norm_sheet(v.split('/').next().unwrap_or(v));
    // The devices: where each one's symbol is on its sheet, and where it is on its level.
    type Dev = KeynoteDev;
    let devs: Vec<Dev> = {
        let d = s.doc()?;
        sp.tags
            .iter()
            .enumerate()
            .filter(|(_, t)| t.id.starts_with("device:"))
            .filter_map(|(i, t)| {
                let h = cadaddy_doc::Handle::parse_hex(&t.fields.get("symbol")?.value)?;
                let b = cadaddy_doc::entity_bounds(d, d.model.get(h)?, 0);
                (!b.is_empty()).then(|| Dev {
                    i,
                    sheet: norm(&t.fields.get("sheet").map(|f| f.value.clone()).unwrap_or_default()),
                    level: t.level.clone(),
                    doc: b.center(),
                    plan: Vec2::new(t.at_ft[0] * upf, t.at_ft[1] * upf),
                    junction: t.kind.contains("junction"),
                })
            })
            .collect()
    };
    let mut boxes: Vec<KeynoteBox> = Vec::new();
    // Every sheet's lists (number → text) and how many markers each note has on its plans.
    let mut lists_out: Vec<Value> = Vec::new();
    let mut all_notes: Vec<(String, String, String)> = Vec::new();
    let mut markers: BTreeMap<String, usize> = BTreeMap::new();
    keynote_lists_read(pages, &devs, &mut all_notes, &mut boxes, &mut lists_out, &mut markers, &norm)?;
    let marker_total: usize = markers.values().sum();
    if boxes.is_empty() {
        if !lists_out.is_empty() {
            result["keynotes"] = json!({"lists": lists_out, "markers": markers, "boxes": 0, "runs": 0});
        }
        return Ok(());
    }
    // One box per spot (a tag on two sheets of one level).
    boxes.dedup_by(|a, b| a.level == b.level && (a.plan - b.plan).len() < 1.0 * upf && a.work.system == b.work.system);
    let above_in = super::conduitroute::rules().route.above_ceiling_in.max(0.0);
    let fmt_in = |b: [f64; 3]| format!("{}\"x{}\"x{}\"", b[0], b[1], b[2]);
    let system_of = |w: &keynotes::Work| format!("E-{}", if w.system.is_empty() { "KEYNOTE" } else { w.system.as_str() });
    let mut new_equipment: BTreeSet<String> = BTreeSet::new();
    let (mut on_devices, mut at_tags) = (0usize, 0usize);
    // Each box's top (feet over its floor): where its conduit leaves it; the element it is (the
    // tag of the box added, the id of the device that is it) and what it says of itself.
    let mut box_top: Vec<f64> = Vec::with_capacity(boxes.len());
    let mut box_said: BTreeMap<String, Vec<(&str, String)>> = BTreeMap::new();
    // What a box's element says of itself (its props): its note, sheet and number, kind, size, system.
    // Only a note's box gives its element a kind and mounting (a buried note's tag points at what
    // it serves: a floor box stays what it is).
    let said = |b: &KeynoteBox, kind: &str, size: &str| -> Vec<(&'static str, String)> {
        let mut v = vec![
            (key::KEYNOTE, format!("{} keynote {}: {}", b.sheet, b.number, b.text)),
            ("keynote_sheet", b.sheet.clone()),
            ("keynote_number", b.number.clone()),
        ];
        if b.work.box_in.is_some() && kind != "junction_box" {
            v.push((key::KIND, kind.to_string()));
            v.push((key::MOUNTING, "ceiling".to_string()));
        }
        if !size.is_empty() {
            v.push(("box_size", size.to_string()));
        }
        if !b.work.system.is_empty() {
            v.push((key::SYSTEM, b.work.system.clone()));
        }
        v
    };
    keynote_boxes_into_spec(
        &mut sp,
        upf,
        &mut boxes,
        &said,
        &system_of,
        &mut at_tags,
        &mut box_said,
        &mut box_top,
        &fmt_in,
        &mut new_equipment,
        &mut on_devices,
    )?;
    // A box's level by its name (made after the boxes are built into the spec: it reads the
    // levels only).
    let level_of = |name: &str| sp.levels.iter().find(|l| l.name.eq_ignore_ascii_case(name)).cloned();
    // The conduit.
    let mut runs: Vec<KeynoteRun> = Vec::new();
    let rooms = {
        let d = s.doc()?;
        let offsets: BTreeMap<cadaddy_doc::Handle, Vec2> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .map(|e| (e.handle, super::bspec::stacked_by(e)))
            .collect();
        super::bspec::room_elements(d)
            .into_iter()
            .map(|r| {
                let off = offsets.get(&r.handle).copied().unwrap_or(Vec2::ZERO);
                (r.level, r.name.to_ascii_uppercase(), r.outline.iter().map(|p| *p - off).collect::<Vec<Vec2>>())
            })
            .collect::<Vec<_>>()
    };
    // A level's lanes for a space a note names (`CORRIDOR`): its corridors (all of them for a
    // corridor or hall; else those whose label names it).
    let lanes = |level: &str, via: &str| -> Vec<[[f64; 2]; 2]> {
        let any = cadaddy_mepfix::wordrules::words("rooms.corridor_words").iter().any(|w| via.contains(w));
        sp.circulation
            .iter()
            .filter(|c| c.level.eq_ignore_ascii_case(level) && matches!(c.kind, cadaddy_walk3d::CirculationKind::Corridor))
            .filter(|c| any || c.name.to_ascii_uppercase().contains(via))
            .flat_map(|c| c.rects.iter().copied())
            .take(2_000)
            .collect()
    };
    let mut risers = 0usize;
    let mut hard_lid = [0.0f64; 3];
    keynote_conduit_laid(&sp, upf, &mut boxes, &lanes, &level_of, &system_of, above_in, &mut box_top, &mut hard_lid, &mut risers, &rooms, &mut runs)?;
    // The penetrations: rated walls the conduit crosses, floors the risers pass.
    let rated = {
        let d = s.doc()?;
        super::conduitroute::rated_walls(d, &sp, MAX_RATED_WALLS)
    };
    let mut penetrations: Vec<Value> = Vec::new();
    let mut run_pens: Vec<usize> = Vec::with_capacity(runs.len());
    for k in &runs {
        let before = penetrations.len();
        keynote_penetrations(&sp, &rated, k, upf, &mut penetrations);
        run_pens.push(penetrations.len() - before);
    }
    // Counts per level: boxes by kind, conduit by size, penetrations.
    let mut by_level: BTreeMap<String, Value> = BTreeMap::new();
    let mut add = |l: &str, key: &str, n: f64, sub: Option<&str>| {
        let e = by_level
            .entry(l.to_string())
            .or_insert_with(|| json!({"antenna_boxes": 0, "riser_boxes": 0, "other_boxes": 0, "conduit_ft": {}, "rated_penetrations": 0}));
        match sub {
            Some(s) => {
                let v = e[key][s].as_f64().unwrap_or(0.0) + n;
                e[key][s] = json!((v * 10.0).round() / 10.0);
            }
            None => e[key] = json!(e[key].as_f64().unwrap_or(0.0) as u64 + n as u64),
        }
    };
    for b in &boxes {
        let key = if b.work.antenna {
            "antenna_boxes"
        } else if b.work.riser {
            "riser_boxes"
        } else if b.work.box_in.is_some() {
            "other_boxes"
        } else {
            continue;
        };
        add(&b.level, key, 1.0, None);
    }
    let mut ft_by_size: BTreeMap<String, f64> = BTreeMap::new();
    for k in &runs {
        let size = super::mepatoms::trade_size(k.run.size_in[0]);
        let ft = run_length_ft(&k.run, upf);
        add(&k.run.level, "conduit_ft", ft, Some(&size));
        *ft_by_size.entry(size).or_default() += ft;
    }
    for p in &penetrations {
        if p["rating"].as_str().is_some_and(|r| r != "not given") {
            add(p[key::LEVEL].as_str().unwrap_or_default(), "rated_penetrations", 1.0, None);
        }
    }
    let rated_count = penetrations.iter().filter(|p| p["rating"].as_str().is_some_and(|r| r != "not given")).count();
    // Each system's parts the documents must place: its head-end and power, its donor antenna.
    let systems: BTreeSet<String> = boxes.iter().map(|b| b.work.system.clone()).filter(|v| !v.is_empty()).collect();
    let mut systems_out = serde_json::Map::new();
    let mut undecided: Vec<Value> = Vec::new();
    keynote_systems(&mut sp, &mut all_notes, &mut systems_out, &systems, &mut undecided)?;
    // Build them, and say on each conduit piece what it is from.
    let mep_runs: Vec<cadaddy_walk3d::MepRun> = runs.iter().map(|k| k.run.clone()).collect();
    let run_count = runs.len();
    // Its levels, for a box raised to its level's ceiling after the spec goes to the build.
    let levels_of =
        cadaddy_walk3d::BuildingSpec { units_per_foot: sp.units_per_foot, levels: sp.levels.clone(), ..cadaddy_walk3d::BuildingSpec::default() };
    let made = build_new_mep(s, sp, mep_runs, &new_equipment)?;
    keynote_props_written(s, result, &mut box_said, &levels_of, made, &mut run_pens, &mut runs)?;
    s.touch();
    let line = format!(
        "  keynotes: {} lists, {marker_total} markers; {} boxes ({} on the junction boxes the plans show, {at_tags} added at their tags; systems {:?}); conduit runs {run_count} ({risers} risers; {}); penetrations {} ({rated_count} rated)",
        lists_out.len(),
        boxes.len(),
        on_devices,
        systems,
        ft_by_size.iter().map(|(k, v)| format!("{k} {v:.0} ft")).collect::<Vec<_>>().join(", "),
        penetrations.len(),
    );
    report_progress(s, json!({"step": "keynotes"}), &line);
    s.echo(line);
    for (l, v) in &by_level {
        let ft = v["conduit_ft"]
            .as_object()
            .map(|m| m.iter().map(|(k, x)| format!("{k} {:.0} ft", x.as_f64().unwrap_or(0.0))).collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        progress_line(&format!(
            "    level {l}: antenna boxes {}, riser boxes {}, other boxes {}; conduit {ft}; rated penetrations {}",
            v["antenna_boxes"], v["riser_boxes"], v["other_boxes"], v["rated_penetrations"]
        ));
    }
    if boxes.iter().any(|b| b.text.to_ascii_uppercase().contains("VENDOR")) {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} system boxes and conduit built from the keynotes; their notes leave locations and requirements to the system vendor", systems.iter().cloned().collect::<Vec<_>>().join(", ")),
            "keynotes as the sheets print them: boxes where their tags point, conduit as the notes say (risers floor to floor, stubs, runs to the riser), above the ceiling",
            3,
            vec!["Confirm the box locations and the conduit with the system vendor (and where the corridor's ceiling is hard lid)".into()],
            None,
            false,
        );
    }
    if !undecided.is_empty() {
        let what: Vec<String> = undecided
            .iter()
            .map(|u| {
                format!(
                    "{} {} {}: {}",
                    u[key::SYSTEM].as_str().unwrap_or_default(),
                    u["part"].as_str().unwrap_or_default().replace('_', " "),
                    u["what"].as_str().unwrap_or_default(),
                    u["why"].as_str().unwrap_or_default()
                )
            })
            .collect();
        job.add_finding(
            StageName::BimBuild,
            &format!("{} parts of the keynotes' systems undecided: the documents don't place them", undecided.len()),
            &what.join("; "),
            2,
            vec!["Ask the engineer or the system vendor where each goes (and its conduit); answer the job so the build places it".into()],
            None,
            false,
        );
    }
    result["keynotes"] = json!({
        "lists": lists_out, "markers": markers, "boxes": boxes.len(), "on_devices": on_devices, "added": at_tags, "runs": run_count, "risers": risers,
        "conduit_ft_by_size": ft_by_size.iter().map(|(k, v)| (k.clone(), json!((v * 10.0).round() / 10.0))).collect::<serde_json::Map<_, _>>(),
        "hard_lid_ft": {"hard_lid": (hard_lid[0] * 10.0).round() / 10.0, "grid": (hard_lid[1] * 10.0).round() / 10.0, "type_unknown": (hard_lid[2] * 10.0).round() / 10.0},
        "penetrations": penetrations, "rated_penetrations": rated_count, "by_level": by_level, "systems": systems_out, "undecided": undecided,
    });
    Ok(())
}

/// Each electrical sheet's keynote lists read, and the plans' keynote markers with the devices
/// they point at made boxes (a step of [`keynote_step`]).
fn keynote_lists_read(
    pages: &[(String, cadaddy_doc::Drawing)],
    devs: &[KeynoteDev],
    all_notes: &mut Vec<(String, String, String)>,
    boxes: &mut Vec<KeynoteBox>,
    lists_out: &mut Vec<Value>,
    markers: &mut BTreeMap<String, usize>,
    norm: &dyn Fn(&str) -> String,
) -> Result<()> {
    use super::keynotes::{self};

    use cadaddy_geom::Vec2;
    type Dev = KeynoteDev;
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        let lists = keynotes::lists(&texts);
        if lists.is_empty() {
            continue;
        }
        let (segs, symbol_boxes, rounds) = keynote_marker_shapes(sub, &texts);
        let sheet = norm(number);
        let on_sheet: Vec<&Dev> = devs.iter().filter(|d| d.sheet == sheet).collect();
        // The list the boxes and conduit come from: the sheet's electrical one, else its first.
        let main = lists.iter().position(|l| l.heading.to_ascii_uppercase().contains("ELECTRICAL")).unwrap_or(0);
        for (li, list) in lists.iter().enumerate() {
            let me = keynotes::subject(list);
            let others: Vec<String> = lists.iter().map(keynotes::subject).filter(|w| *w != me && !w.is_empty()).collect();
            let tags = keynotes::tags(&texts, &segs, &symbol_boxes, &rounds, &others, list);
            let mut count: BTreeMap<&str, usize> = BTreeMap::new();
            for (num, _) in &tags {
                *count.entry(num.as_str()).or_default() += 1;
            }
            *markers.entry(number.clone()).or_default() += tags.len();
            lists_out.push(json!({
                "sheet": number,
                "heading": list.heading,
                "notes": list.notes.iter().map(|n| json!({
                    "number": n.number,
                    "text": n.text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>(),
                    "markers": count.get(n.number.as_str()).copied().unwrap_or(0),
                    "builds": keynotes::work(&n.text).is_some() && li == main,
                })).collect::<Vec<_>>(),
            }));
            all_notes.extend(list.notes.iter().map(|n| (number.clone(), n.number.clone(), n.text.clone())));
            if li != main {
                continue;
            }
            let actionable: Vec<(&keynotes::Note, keynotes::Work)> =
                list.notes.iter().filter_map(|n| keynotes::work(&n.text).map(|w| (n, w))).collect();
            for (num, at) in tags {
                let Some((note, w)) = actionable.iter().find(|(n, _)| n.number == num) else { continue };
                if boxes.len() >= MAX_KEYNOTE_BOXES {
                    break;
                }
                let at = Vec2::new(at[0], at[1]);
                let reach = KEYNOTE_REACH * list.number_h;
                let nearest = |junction: bool| {
                    on_sheet.iter().filter(|d| !junction || d.junction).map(|d| ((d.doc - at).len(), *d)).min_by(|a, b| a.0.total_cmp(&b.0))
                };
                // A box note's tag points at its junction box; a buried note's at what it serves (a floor box).
                let anchor = if w.box_in.is_some() {
                    nearest(true)
                } else if w.buried {
                    nearest(false)
                } else {
                    None
                };
                let (level, plan, device) = match anchor.filter(|(dd, _)| *dd <= reach) {
                    Some((_, dv)) => (dv.level.clone(), dv.plan, Some(dv.i)),
                    None => {
                        // The tag's place on its level: the nearest devices' offset from sheet to plan.
                        let mut near: Vec<(f64, &&Dev)> = on_sheet.iter().map(|d| ((d.doc - at).len(), d)).collect();
                        near.sort_by(|a, b| a.0.total_cmp(&b.0));
                        let Some((_, first)) = near.first() else { continue };
                        let same: Vec<Vec2> = near.iter().filter(|(_, d)| d.level == first.level).take(3).map(|(_, d)| d.plan - d.doc).collect();
                        let off = same.iter().fold(Vec2::ZERO, |a, b| a + *b) * (1.0 / same.len().max(1) as f64);
                        (first.level.clone(), at + off, None)
                    }
                };
                boxes.push(KeynoteBox { sheet: number.clone(), number: num.clone(), text: note.text.clone(), work: w.clone(), level, plan, device });
            }
        }
    }
    Ok(())
}

/// Each box the keynotes make, into the spec: onto the device its tag names, or new equipment,
/// with what the note says of it (a step of [`keynote_step`]).
fn keynote_boxes_into_spec(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    upf: f64,
    boxes: &mut [KeynoteBox],
    said: &dyn Fn(&KeynoteBox, &str, &str) -> Vec<(&'static str, String)>,
    system_of: &dyn Fn(&keynotes::Work) -> String,
    at_tags: &mut usize,
    box_said: &mut BTreeMap<String, Vec<(&'static str, String)>>,
    box_top: &mut Vec<f64>,
    fmt_in: &dyn Fn([f64; 3]) -> String,
    new_equipment: &mut BTreeSet<String>,
    on_devices: &mut usize,
) -> Result<()> {
    for (k, b) in boxes.iter().enumerate() {
        let why = format!("{} keynote {}: {}", b.sheet, b.number, b.text);
        let size = b.work.box_in.map(fmt_in).unwrap_or_default();
        let kind = b.work.box_kind();
        let (ceiling, ceiling_from, _) = ceiling_at(sp, &b.level, b.plan);
        box_top.push(ceiling + b.work.box_in.map_or(0.0, |bx| bx[2] / 12.0));
        match b.device.and_then(|i| sp.tags.get_mut(i)) {
            Some(t) => {
                t.set(key::KEYNOTE, why.clone(), "note");
                t.set("keynote_sheet", b.sheet.clone(), "note");
                t.set("keynote_number", b.number.clone(), "note");
                if !b.work.system.is_empty() {
                    t.set(key::SYSTEM, b.work.system.clone(), "note");
                }
                if !size.is_empty() {
                    t.set("box_size", size.clone(), "note");
                }
                // The junction box the plan shows is the note's box: its kind is the note's (its
                // mounting and circuit were the note's when the devices were placed:
                // [`super::keynotes::apply_to_tag`]), and a ceiling box is in the ceiling (not at
                // the plan's wall J height).
                if kind != "junction_box" {
                    t.kind = kind.clone();
                    if b.work.box_in.is_some() {
                        t.set("mount", "ceiling", "note");
                    }
                }
                box_said.insert(format!("device:{}", t.id), said(b, &kind, &size));
                *on_devices += 1;
            }
            None => {
                let Some(bx) = b.work.box_in else { continue };
                // A ceiling box: its face (the note's first two sides) in the ceiling, its depth above.
                let (w, dpt, h) = (bx[0] / 12.0 * upf, bx[1] / 12.0 * upf, bx[2] / 12.0);
                let tag = format!("{}-JB-{}", if b.work.system.is_empty() { "KN" } else { b.work.system.as_str() }, k + 1);
                let mut props = BTreeMap::new();
                props.insert("size".to_string(), size.clone());
                props.insert(key::KEYNOTE.to_string(), why.clone());
                props.insert("keynote_sheet".to_string(), b.sheet.clone());
                props.insert("keynote_number".to_string(), b.number.clone());
                if !b.work.system.is_empty() {
                    props.insert(key::SYSTEM.to_string(), b.work.system.clone());
                }
                props.insert("MOUNTING".to_string(), "ceiling (face in the ceiling, the box above it)".to_string());
                let mut sources = BTreeMap::new();
                sources.insert("position".to_string(), format!("{} keynote {} tag (the symbol it points at not read)", b.sheet, b.number));
                sources.insert("size".to_string(), format!("{} keynote {}", b.sheet, b.number));
                sources.insert(key::KIND.to_string(), format!("{} keynote {}: its words", b.sheet, b.number));
                sources.insert("elevation".to_string(), ceiling_from);
                sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
                    tag: tag.clone(),
                    kind: kind.to_string(),
                    level: b.level.clone(),
                    min: [b.plan.x - w / 2.0, b.plan.y - dpt / 2.0],
                    max: [b.plan.x + w / 2.0, b.plan.y + dpt / 2.0],
                    bottom_ft: ceiling.max(0.0),
                    height_ft: h,
                    systems: vec![system_of(&b.work)],
                    title: why,
                    properties: props,
                    sources,
                    confidence: 0.6,
                    ..Default::default()
                });
                box_said.insert(format!("tag:{}", tag.to_ascii_uppercase()), said(b, &kind, &size));
                new_equipment.insert(tag.to_ascii_uppercase());
                *at_tags += 1;
            }
        }
    }
    Ok(())
}

/// Each box's conduits laid: their routes above the ceiling or below the slab, along the lanes,
/// up and down the risers, the hard lid's (a step of [`keynote_step`]).
fn keynote_conduit_laid(
    sp: &cadaddy_walk3d::BuildingSpec,
    upf: f64,
    boxes: &mut [KeynoteBox],
    lanes: &dyn Fn(&str, &str) -> Vec<[[f64; 2]; 2]>,
    level_of: &dyn Fn(&str) -> Option<cadaddy_walk3d::Level>,
    system_of: &dyn Fn(&keynotes::Work) -> String,
    above_in: f64,
    box_top: &mut [f64],
    hard_lid: &mut [f64; 3],
    risers: &mut usize,
    rooms: &[(String, String, Vec<cadaddy_geom::Vec2>)],
    runs: &mut Vec<KeynoteRun>,
) -> Result<()> {
    use super::keynotes::Route;

    use cadaddy_geom::Vec2;
    for (bi, b) in boxes.iter().enumerate() {
        let sys = system_of(&b.work);
        let top_here = box_top.get(bi).copied().unwrap_or(9.0);
        for (ci, (size, route)) in b.work.conduits.iter().enumerate() {
            let mut r = super::printcond::run(&sys, &b.level, &b.sheet, Vec::new(), *size, top_here);
            r.size_source = format!("note: {} keynote {}", b.sheet, b.number);
            r.height_source = "rule: above the ceiling, from its box".into();
            r.id = format!("keynote:{}:{}:{bi}:{ci}", b.sheet, b.number);
            let pull = b.work.pull_tape.contains(&(*size, route.clone()));
            let how: String;
            let mut extra: Vec<cadaddy_walk3d::MepRun> = Vec::new();
            match route {
                Route::Riser => {
                    // Up to the same note's box on the next level, when it is above this one.
                    let Some(lv) = level_of(&b.level) else { continue };
                    // Each level's plan has its own place in the drawing: compared from its corner.
                    let corner = |l: &cadaddy_walk3d::Level| l.region.map_or(Vec2::ZERO, |r| Vec2::new(r[0], r[1]));
                    let here = b.plan - corner(&lv);
                    let above = boxes
                        .iter()
                        .enumerate()
                        .filter(|(_, o)| o.text == b.text || (o.work.system == b.work.system && o.work.conduits.iter().any(|c| c.1 == Route::Riser)))
                        .filter_map(|(oi, o)| Some((oi, o, level_of(&o.level)?)))
                        .filter(|(_, o, ol)| ol.elevation_ft > lv.elevation_ft + 1.0 && (o.plan - corner(ol) - here).len() <= RISER_REACH_FT * upf)
                        .min_by(|a, b| a.2.elevation_ft.total_cmp(&b.2.elevation_ft));
                    let Some((oi, o, ol)) = above else { continue };
                    let (o_ceiling, _, _) = ceiling_at(sp, &o.level, o.plan);
                    r.points = vec![[b.plan.x, b.plan.y]];
                    r.top_ft = Some(ol.elevation_ft - lv.elevation_ft + o_ceiling);
                    r.height_source =
                        format!("from the {} riser box's top up to the {} riser box ({} keynote {})", b.level, o.level, o.sheet, o.number);
                    how = format!("riser to level {}", o.level);
                    // Its top on the level above, joined to that level's box when off its line.
                    let top_at = here + corner(&ol);
                    if (top_at - o.plan).len() > RISER_JOG_FT * upf {
                        let mut jog = super::printcond::run(
                            &sys,
                            &o.level,
                            &o.sheet,
                            vec![[top_at.x, top_at.y], [o.plan.x, top_at.y], [o.plan.x, o.plan.y]],
                            *size,
                            o_ceiling,
                        );
                        jog.points.dedup();
                        jog.bottoms_ft = vec![box_top.get(oi).copied().unwrap_or(o_ceiling); jog.points.len().saturating_sub(1).max(1)];
                        jog.size_source = r.size_source.clone();
                        jog.height_source = "rule: at the riser box's top".into();
                        jog.id = format!("{}:jog", r.id);
                        extra.push(jog);
                    }
                    *risers += 1;
                }
                Route::Stub(room) => {
                    // To the nearest such room's edge on its level, and a little into it, above its ceiling.
                    let near = rooms
                        .iter()
                        .filter(|(l, n, o)| l.eq_ignore_ascii_case(&b.level) && n.contains(room.as_str()) && o.len() >= 3)
                        .flat_map(|(_, _, o)| (0..o.len()).filter_map(move |i| Some((*o.get(i)?, *o.get((i + 1) % o.len())?))))
                        .map(|(a, c)| {
                            let ab = c - a;
                            let t = if ab.len() > 1e-9 { ((b.plan - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0) } else { 0.0 };
                            a + ab * t
                        })
                        .min_by(|p, q| (*p - b.plan).len().total_cmp(&(*q - b.plan).len()));
                    let Some(edge) = near else { continue };
                    let dir = edge - b.plan;
                    if dir.len() < 1e-6 {
                        continue;
                    }
                    let end = edge + dir * (STUB_INTO_FT * upf / dir.len());
                    let (c_end, _, _) = ceiling_at(sp, &b.level, end);
                    r.points = vec![[b.plan.x, b.plan.y], [end.x, end.y]];
                    r.bottoms_ft = vec![top_here.max(c_end + above_in / 12.0)];
                    how = format!("stubbed into the {}", room.to_ascii_lowercase());
                }
                Route::UnderSlab => {
                    // Under the slab from it to the nearest wall of its room (else of any room on
                    // its level), into it from below and stubbed up in the wall.
                    let on_level: Vec<&Vec<Vec2>> =
                        rooms.iter().filter(|(l, _, o)| l.eq_ignore_ascii_case(&b.level) && o.len() >= 3).map(|(_, _, o)| o).collect();
                    let own: Vec<&Vec<Vec2>> = on_level.iter().copied().filter(|o| cadaddy_geom::point_in_polygon(o, b.plan)).collect();
                    let near = (if own.is_empty() { &on_level } else { &own })
                        .iter()
                        .flat_map(|o| (0..o.len()).filter_map(move |i| Some((*o.get(i)?, *o.get((i + 1) % o.len())?))))
                        .map(|(a, c)| {
                            let ab = c - a;
                            let t = if ab.len() > 1e-9 { ((b.plan - a).dot(ab) / ab.dot(ab)).clamp(0.0, 1.0) } else { 0.0 };
                            a + ab * t
                        })
                        .min_by(|p, q| (*p - b.plan).len().total_cmp(&(*q - b.plan).len()));
                    let Some(wall) = near else { continue };
                    if (wall - b.plan).len() < 1e-6 {
                        continue;
                    }
                    let called = format!("note: {} keynote {} (under the slab)", b.sheet, b.number);
                    let size_from =
                        if b.work.size_assumed { "rule: smallest trade size (the note gives none)".to_string() } else { r.size_source.clone() };
                    r.points = vec![[b.plan.x, b.plan.y], [wall.x, wall.y]];
                    r.bottoms_ft = vec![-UNDER_SLAB_FT];
                    r.system = super::ugplan::E_UG.into();
                    r.height_source = called.clone();
                    r.size_source = size_from.clone();
                    for (ui, (at, top)) in [(b.plan, 0.0), (wall, STUB_UP_FT)].into_iter().enumerate() {
                        let mut up = super::printcond::run(super::ugplan::E_UG, &b.level, &b.sheet, vec![[at.x, at.y]], *size, -UNDER_SLAB_FT);
                        up.top_ft = Some(top);
                        up.height_source = called.clone();
                        up.size_source = size_from.clone();
                        up.id = format!("{}:up{ui}", r.id);
                        extra.push(up);
                    }
                    how = "under the slab".into();
                }
                Route::ToRiser => {
                    // To its system's riser box on its level: along the space its note names (the
                    // corridor's lanes) when the level has it, else square; above the highest
                    // ceiling on its way.
                    let riser = boxes
                        .iter()
                        .filter(|o| o.level == b.level && o.work.system == b.work.system && o.work.conduits.iter().any(|c| c.1 == Route::Riser))
                        .min_by(|p, q| (p.plan - b.plan).len().total_cmp(&(q.plan - b.plan).len()));
                    let Some(o) = riser else { continue };
                    let via = b.work.via.clone().unwrap_or_default();
                    let lane = if via.is_empty() { Vec::new() } else { lanes(&b.level, &via) };
                    let path = (!lane.is_empty()).then(|| super::conduitroute::corridor_path(&lane, b.plan, o.plan, upf)).flatten();
                    let (pts, along) = match path {
                        Some(p) => (p, true),
                        None => (vec![b.plan, Vec2::new(o.plan.x, b.plan.y), o.plan], false),
                    };
                    r.points = pts.iter().map(|p| [p.x, p.y]).collect();
                    r.points.dedup();
                    let (top, from) = pts
                        .iter()
                        .map(|p| ceiling_at(sp, &b.level, *p))
                        .fold((0.0f64, String::new()), |(m, f), (c, cf, _)| if c > m { (c, cf) } else { (m, f) });
                    let z = (top + above_in / 12.0).max(top_here);
                    r.bottoms_ft = vec![z; r.points.len().saturating_sub(1).max(1)];
                    r.height_source = format!("rule: {above_in}\" above the highest ceiling on its way ({from})");
                    // How much of it is over a hard lid, a grid, a ceiling of no known type.
                    for w in r.points.windows(2) {
                        let [p, q] = w else { continue };
                        let len = (q[0] - p[0]).hypot(q[1] - p[1]) / upf;
                        let mid = Vec2::new((p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0);
                        let slot = match ceiling_at(sp, &b.level, mid).2 {
                            Some(true) => 0,
                            Some(false) => 1,
                            None => 2,
                        };
                        if let Some(v) = hard_lid.get_mut(slot) {
                            *v += len;
                        }
                    }
                    how = match (along, via.is_empty()) {
                        (true, _) => format!(
                            "to the riser box along the {} above its ceiling{}",
                            via.to_ascii_lowercase(),
                            if b.work.hard_lid { " (the hard lid)" } else { "" }
                        ),
                        (false, false) => format!("to the riser box, square: no {} on the level to follow", via.to_ascii_lowercase()),
                        (false, true) => "to the riser box, square".into(),
                    };
                }
            }
            if r.points.is_empty() {
                continue;
            }
            let k = |run: cadaddy_walk3d::MepRun, how: String| KeynoteRun {
                run,
                sheet: b.sheet.clone(),
                number: b.number.clone(),
                text: b.text.clone(),
                route: how,
                pull_tape: pull,
                rating: b.work.rating.clone(),
            };
            runs.push(k(r, how.clone()));
            for e in extra {
                runs.push(k(e, how.clone()));
            }
        }
    }
    Ok(())
}

/// Each system the keynotes name: its rules' parts, the notes that decide none (a step of
/// [`keynote_step`]).
fn keynote_systems(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    all_notes: &mut [(String, String, String)],
    systems_out: &mut serde_json::Map<String, Value>,
    systems: &BTreeSet<String>,
    undecided: &mut Vec<Value>,
) -> Result<()> {
    use super::keynotes::{self};

    for name in systems {
        let rules = keynotes::system_rules(name);
        let mut parts = Vec::new();
        for part in &rules.parts {
            let notes: Vec<Value> = all_notes
                .iter()
                .filter(|(_, _, t)| rules.named_in(t) && part.named_in(t))
                .take(20)
                .map(|(sh, n, t)| json!({"sheet": sh, "number": n, "text": t.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>()}))
                .collect();
            // A plan element that is it: a device or piece of equipment named for the system and the part.
            let placed = sp
                .tags
                .iter()
                .filter(|t| t.id.starts_with("device:") && !t.kind.ends_with("_box"))
                .find(|t| {
                    let words = t.fields.values().map(|f| f.value.as_str()).chain([t.kind.as_str()]).collect::<Vec<_>>().join(" ");
                    rules.named_in(&words) && part.named_in(&words)
                })
                .map(|t| json!({"element": t.id, key::LEVEL: t.level, "at_ft": t.at_ft}))
                .or_else(|| {
                    sp.mep
                        .equipment
                        .iter()
                        .filter(|e| !e.kind.ends_with("_box"))
                        .find(|e| {
                            let words = format!("{} {} {}", e.tag, e.title, e.kind);
                            rules.named_in(&words) && part.named_in(&words)
                        })
                        .map(|e| json!({"element": e.tag, key::LEVEL: e.level}))
                });
            let mut entry = json!({"part": part.part, "what": part.what, "notes": notes});
            match &placed {
                Some(at) => {
                    entry["status"] = json!("placed");
                    entry["at"] = at.clone();
                }
                None => {
                    let said = notes
                        .iter()
                        .map(|n| format!("{} keynote {}", n["sheet"].as_str().unwrap_or_default(), n["number"].as_str().unwrap_or_default()))
                        .collect::<Vec<_>>();
                    let why = if said.is_empty() {
                        format!("no plan, schedule or note places {}", part.what)
                    } else {
                        format!(
                            "{} {} it, but no plan places {} (no symbol, no marker on a level's plan)",
                            said.join(", "),
                            if said.len() == 1 { "names" } else { "name" },
                            part.what
                        )
                    };
                    entry["status"] = json!("undecided");
                    entry["why"] = json!(why.clone());
                    undecided.push(json!({key::SYSTEM: name, "part": part.part, "what": "location", "why": why}));
                }
            }
            if part.powered {
                let fed: Vec<Value> = keynotes::system_circuits(&rules, &sp.mep.panel_schedules)
                    .into_iter()
                    .map(|(p, c)| {
                        json!({
                            key::FED_FROM: format!("panel {}, circuit {}", p.panel, c.number),
                            key::PANEL: p.panel, key::CIRCUIT: c.number, "description": c.description, "breaker": c.breaker, "poles": c.poles,
                            "source": format!("{} panel {} schedule, circuit {}: {}", if c.source.is_empty() { p.source.as_str() } else { c.source.as_str() }, p.panel, c.number, c.description),
                        })
                    })
                    .collect();
                if fed.is_empty() {
                    let why = format!("no panel schedule circuit names the {} system", name);
                    undecided.push(json!({key::SYSTEM: name, "part": part.part, "what": "power", "why": why}));
                    entry["power"] = json!({"status": "undecided", "why": why});
                } else {
                    entry[key::FED_FROM] = json!(fed.first().and_then(|f| f[key::FED_FROM].as_str()));
                    entry["power"] = json!({"status": "from the schedule", "circuits": fed});
                }
            }
            parts.push(entry);
        }
        systems_out.insert(name.clone(), json!({"title": rules.title, "source": rules.source, "parts": parts}));
    }
    Ok(())
}

/// The keynotes' runs and boxes written onto their elements with their sources, and the
/// penetrations they make (a step of [`keynote_step`]).
fn keynote_props_written(
    s: &mut Session,
    result: &mut Value,
    box_said: &mut BTreeMap<String, Vec<(&'static str, String)>>,
    levels_of: &cadaddy_walk3d::BuildingSpec,
    made: Vec<cadaddy_doc::Handle>,
    run_pens: &mut [usize],
    runs: &mut [KeynoteRun],
) -> Result<()> {
    use cadaddy_doc::props::{self, Prop, Source, SourceKind};

    {
        let bases: Vec<String> = runs.iter().map(|k| super::mep::run_base(&k.run)).collect();
        let d = s.doc_mut()?;
        for h in made {
            let Some(e) = d.model.get(h) else { continue };
            let Some(id) = super::bimlook::made_tag(e, key::MEPID) else { continue };
            // A piece of a run (its id under the run's), else a fitting where runs meet (`elbow@x,y`):
            // the run with a point there.
            let joint = || {
                let (_, at) = id.split_once('@')?;
                let mut xy = at.split(',').filter_map(|v| v.trim().parse::<f64>().ok());
                let (x, y) = (xy.next()?, xy.next()?);
                runs.iter().position(|k| k.run.points.iter().any(|p| (p[0] - x).abs() < 0.01 && (p[1] - y).abs() < 0.01))
            };
            let Some(i) = bases.iter().position(|b| id.starts_with(&format!("{b}/"))).or_else(joint) else { continue };
            let (Some(k), Some(n)) = (runs.get(i), run_pens.get(i)) else { continue };
            let mut store = props::read(&e.common.xdata);
            let from = || Source::from_doc(SourceKind::Note, &format!("{} keynote {}", k.sheet, k.number));
            store.set(key::KEYNOTE, Prop::new(format!("{} keynote {}: {}", k.sheet, k.number, k.text), from()));
            store.set("keynote_sheet", Prop::new(k.sheet.clone(), from()));
            store.set("keynote_number", Prop::new(k.number.clone(), from()));
            store.set(key::SYSTEM, Prop::new(k.run.system.clone(), from()));
            store.set("route", Prop::new(k.route.clone(), from()));
            store.set("pull_tape", Prop::new(if k.pull_tape { "yes" } else { "no" }, from()));
            if *n > 0 {
                store.set("rated_penetrations", Prop::new(*n as f64, Source::computed()));
            }
            let x = props::write(&e.common.xdata, &store);
            let _ = d.modify_entity(h, |e| e.common.xdata = x.into());
        }
        // The boxes: those added (by their tag), and the plan's junction boxes that are them (by
        // the device each was built from).
        let mut stamp: Vec<(cadaddy_doc::Handle, &Vec<(&str, String)>)> = Vec::new();
        for e in d.model.iter() {
            if stamp.len() >= box_said.len() {
                break;
            }
            let key = match super::wallgen::made_as(e).as_deref() {
                Some("device") => super::bimlook::made_tag(e, key::DEVID).map(|v| format!("device:{v}")),
                Some("mep") => super::bimlook::made_tag(e, "tag").map(|v| format!("tag:{}", v.to_ascii_uppercase())),
                _ => None,
            };
            if let Some(said) = key.and_then(|k| box_said.get(&k)) {
                stamp.push((e.handle, said));
            }
        }
        let mut hung = 0usize;
        for (h, said) in stamp {
            let Some(e) = d.model.get(h) else { continue };
            let device = super::wallgen::made_as(e).as_deref() == Some("device");
            let mut store = props::read(&e.common.xdata);
            let cite = said.iter().find(|(k, _)| *k == "keynote_sheet").map(|(_, v)| v.clone()).unwrap_or_default();
            let num = said.iter().find(|(k, _)| *k == "keynote_number").map(|(_, v)| v.clone()).unwrap_or_default();
            for (k, v) in said {
                store.set(k, Prop::new(v.clone(), Source::from_doc(SourceKind::Note, &format!("{cite} keynote {num}"))));
            }
            let x = props::write(&e.common.xdata, &store);
            let _ = d.modify_entity(h, |e| e.common.xdata = x.into());
            // The plan's junction box that is a note's ceiling box: up in the ceiling.
            if device
                && said.iter().any(|(k, v)| *k == key::MOUNTING && v == "ceiling")
                && super::propfill::hang_at_ceiling(d, levels_of, h, &format!("{cite} keynote {num}: a ceiling-mounted box"))
            {
                hung += 1;
            }
        }
        if hung > 0 {
            result["keynotes_ceiling_boxes_raised"] = json!(hung);
        }
    }
    Ok(())
}

/// Whether a room (its number, its name upper-case) is one a room-wide keynote's words name
/// ([`scoped_keynotes_step`]): no words, every room; else a word its name holds, or a word that
/// names guest rooms (holds one of `guest_words`) and the room is one a typical unit was fitted
/// into (`units`).
pub(super) fn room_in_scope(words: &[String], room: &str, name: &str, units: &BTreeSet<String>, guest_words: &[String]) -> bool {
    let guestish = |w: &str| guest_words.iter().any(|g| !g.is_empty() && w.contains(g.as_str()));
    words.is_empty()
        || (!room.is_empty() && words.iter().any(|w| (!name.is_empty() && name.contains(w.as_str())) || (guestish(w) && units.contains(room))))
}

/// Most room-wide keynotes the job lays on the model's devices, elements it looks through
/// (hostile sets).
pub(super) const MAX_SCOPED_NOTES: usize = 40;
pub(super) const MAX_SCOPED_ELEMENTS: usize = 500_000;

/// The keynotes that ask something of a kind of device in some rooms
/// ([`super::keynotes::DeviceReq::scope`]: `ALL SUITE AND LIBRARY RECEPTACLES SHALL BE
/// TAMPER-RESISTANT`), laid on every device of that kind in a room so named, building-wide:
/// its features (`keynote_features`) and the note (`keynotes`), the keynote their source. A
/// room matches a word its name holds; a word that names guest rooms (the code rules' guest-room
/// words, `E-RECEPT-TR`) also matches the rooms a typical unit was fitted into; a note naming no
/// rooms is every room. A piece of equipment's receptacle (`receptacle_for`) is its own keynote's.
/// How many devices took each note.
pub(super) fn scoped_keynotes_step(s: &mut Session, pages: &[(String, cadaddy_doc::Drawing)], result: &mut Value) -> crate::Result<()> {
    use super::keynotes;
    use cadaddy_doc::props::{self, Prop, Source, SourceKind};
    // The notes: (cite, kind, room words).
    let mut notes: Vec<(String, String, Vec<String>, keynotes::DeviceReq)> = Vec::new();
    for (number, sub) in pages {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        for list in keynotes::lists(&texts) {
            for n in &list.notes {
                let Some(q) = keynotes::device_requirements(&n.text) else { continue };
                let Some((kind, rooms)) = q.scope.clone() else { continue };
                if q.features_for(&kind).is_empty() || notes.len() >= MAX_SCOPED_NOTES {
                    continue;
                }
                let cite = format!("{number} keynote {}: {}", n.number, n.text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>());
                if !notes.iter().any(|x| x.0 == cite) {
                    notes.push((cite, kind, rooms, q));
                }
            }
        }
    }
    if notes.is_empty() {
        return Ok(());
    }
    let sp = super::bspec::current(s, "bim_build").ok().filter(|(_, stored)| *stored).map(|(sp, _)| sp);
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    let mut units: BTreeSet<String> = BTreeSet::new();
    if let Some(sp) = &sp {
        for r in &sp.rooms {
            if let Some(n) = &r.number {
                names.insert(n.trim().to_ascii_uppercase(), r.name.to_ascii_uppercase());
            }
        }
        for i in sp.unit_instances.as_array().into_iter().flatten() {
            if let Some(n) = i.get("number").and_then(Value::as_str) {
                units.insert(n.trim().to_ascii_uppercase());
            }
        }
    }
    let guest_words: Vec<String> =
        super::coderules::rules().into_iter().find(|r| r.sets == "tamper_resistant").map(|r| r.rooms.name_words).unwrap_or_default();
    let mut changes: Vec<(cadaddy_doc::Handle, props::Props)> = Vec::new();
    let mut took: BTreeMap<String, usize> = BTreeMap::new();
    {
        let d = s.doc()?;
        for (e, base) in super::elemprops::elements(d).take(MAX_SCOPED_ELEMENTS) {
            if base != Kind::Device {
                continue;
            }
            let kind = super::elemprops::reported_kind(e, base.clone());
            let mut store = props::read(&e.common.xdata);
            let text = |st: &props::Props, k: &str| st.get(k).filter(|p| p.has_value()).map(|p| p.text().trim().to_string()).unwrap_or_default();
            if !text(&store, "receptacle_for").is_empty() {
                continue;
            }
            let room = text(&store, key::ROOM).to_ascii_uppercase();
            let name = names.get(&room).cloned().unwrap_or_default();
            let before = store.clone();
            for (cite, k, rooms, q) in &notes {
                if !kind.as_str().replace('_', " ").contains(k.as_str()) {
                    continue;
                }
                if !room_in_scope(rooms, &room, &name, &units, &guest_words) {
                    continue;
                }
                let feats = q.features_for(kind.as_str());
                if feats.is_empty() {
                    continue;
                }
                let src = Source::from_doc(SourceKind::Note, cite);
                let mut f: Vec<String> = text(&store, "keynote_features").split(", ").filter(|x| !x.is_empty()).map(str::to_string).collect();
                for x in feats {
                    if !f.contains(&x) {
                        f.push(x);
                    }
                }
                store.set("keynote_features", Prop::new(f.join(", "), src.clone()));
                let mut all: Vec<String> = text(&store, "keynotes").split(" | ").filter(|x| !x.is_empty()).map(str::to_string).collect();
                if !all.contains(cite) {
                    all.push(cite.clone());
                }
                store.set("keynotes", Prop::new(all.join(" | "), src));
                *took.entry(cite.split(':').next().unwrap_or_default().to_string()).or_default() += 1;
            }
            if store != before {
                changes.push((e.handle, store));
            }
        }
    }
    let d = s.doc_mut()?;
    for (h, store) in changes {
        let x = props::write(&d.entity(h).map(|e| e.common.xdata.clone()).unwrap_or_default(), &store);
        let _ = d.modify_entity(h, |e| e.common.xdata = x.into());
    }
    s.touch();
    if !took.is_empty() {
        progress_line(&format!("  room-wide keynotes onto their devices: {took:?}"));
    }
    result["keynote_scopes"] = json!({
        "notes": notes.iter().map(|(c, k, r, _)| json!({key::KEYNOTE: c.chars().take(120).collect::<String>(), key::KIND: k, "rooms": r})).collect::<Vec<_>>(),
        "devices": took,
    });
    Ok(())
}
