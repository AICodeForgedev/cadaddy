//! BIM build: the sheet placer (arch_placer): a sheet point onto its level's architectural plan, by the sheets' registrations, frames, grids, views and linework fits.

use super::*;
use cadaddy_mepfix::key;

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
            json!({"sheet": t.sheet, key::LEVEL: t.level, "onto": t.reference, "method": t.method, "matched": t.matched,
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
    let (regions, plan_views, not_plan, view_rects, grid, grid_v) =
        placer_views_and_grid(inside, mid, lap, level_key, d, sp, &sheets, &plans, &others, sheet_views, upf);
    let (k_in0, lines, other_level, trade_views, view_rects_v, beside_views, targets) =
        placer_sheet_linework(inside, mid, lap, d, &others, &plans, sheet_views, &sheets, &view_rects);
    let outlines = std::sync::Arc::new(LevelOutlines::new(
        d,
        &sheets,
        &others,
        &lines,
        &plans,
        &shells.iter().map(|(l, r)| (level_key(l), r.clone())).collect::<Vec<_>>(),
        upf,
    ));
    lap("outlines drawn");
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
    let frame_holds = frame_holds_of(target_f, frame_checks, lines_f, log_f, parts_f, planless_f);
    // A sheet its view's grid lines place is registered by them: said once per sheet and level, so
    // the log names every way a sheet was placed (Q6679: a report of a mark left out tells a sheet
    // with no registration from one whose registration puts the mark off the plan).
    let (log_g, grid_said) = (log.clone(), std::sync::Mutex::new(BTreeSet::<(usize, String)>::new()));
    // The sheet's placement by its grid lines, its tags or its frame; `true` with a frame that
    // doesn't hold alone (Q6908).
    let place = place_by_registration(frame_holds, inside, is_ref, level_key, grid_said, grid, log_g, not_plan, plan_views, reg, sheets, view_rects);
    // A view with neither grids nor tags: its screened background laid over the floor plan.
    let (backgrounds, k_in, plan_lines, view_fits, bases, plan_lines_v, level_views) =
        placer_plan_linework(inside, lap, level_key, d, sp, &others, &plans);
    let backgrounds_w = backgrounds.clone();
    // A level's view (one of `level_views`) laid on its level's plan by its whole linework; once
    // per view.
    let level_view_fit = level_view_fit_of(&level_views, view_fits, plan_lines_v, k_in);
    let fits: std::sync::Mutex<std::collections::HashMap<(i64, i64, String), Option<(cadaddy_mepfix::tagid::Sim, bool)>>> = Default::default();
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
    // Each trade sheet's plan outline and each level's (Q6933): a roof or low-voltage plan
    // registers to its level's outline (the roof plan's edge and parapet, the floor's exterior
    // walls) when its own lines can't tell where it goes, or tell it wrong.
    let outline_fits: std::sync::Mutex<std::collections::HashMap<(usize, String), Option<super::super::outline::OutlineFit>>> = Default::default();
    let outline_said: std::sync::Mutex<BTreeSet<(usize, String)>> = Default::default();
    let (log_o, names_o, plan_upf_o, plan_sheet_o) = (log.clone(), sheet_names.clone(), plan_upf.clone(), plan_sheet.clone());
    // Sheet `i`'s placement onto `key`'s outline by its own outline, when that is decisive.
    let outline_fit = {
        let outlines = outlines.clone();
        move |i: usize, level: &str, key: &str| -> Option<super::super::outline::OutlineFit> {
            let id = (i, key.to_string());
            if let Some(f) = outline_fits.lock().ok()?.get(&id) {
                return *f;
            }
            let ratio = super::sheetreg::scale_ratio(
                plan_sheet_o(key).and_then(|j| plan_upf_o.get(j).copied().flatten()),
                plan_upf_o.get(i).copied().flatten(),
                upf,
            );
            let got = outlines.fit(i, key, ratio);
            if let Some(f) = &got {
                let number = names_o.get(i).cloned().unwrap_or_default();
                progress_line(&format!(
                    "  placer: {number} on {level} by its outline on the level's ({}): offset [{:.0}, {:.0}], {:.0}% of its outline on the level's, {:.0} points over the next best",
                    outlines.what(key),
                    f.sim.tx,
                    f.sim.ty,
                    f.score * 100.0,
                    f.margin * 100.0
                ));
            }
            if let Ok(mut c) = outline_fits.lock() {
                c.insert(id, got);
            }
            got
        }
    };
    // A point's placement whose sheet's outline lands well off its level's, while the sheet's own
    // outline lies decisively on it: the outline's (said once per sheet and level).
    let by_outline = {
        let outlines = outlines.clone();
        let names_o = sheet_names.clone();
        let (parts_o, plan_of_o) = (parts.clone(), plan_sheet.clone());
        move |i: usize, level: &str, lk: &str, used: &cadaddy_mepfix::tagid::Sim, p: [f64; 2]| -> Option<cadaddy_mepfix::tagid::Sim> {
            // A sheet of another part of the site is never laid on this one's outline (the units
            // of one type draw one outline).
            let other = plan_of_o(lk).is_some_and(
                |j| matches!((parts_o.get(i), parts_o.get(j)), (Some(a), Some(b)) if i != j && super::sheetreg::other_parts(a, b).is_some()),
            );
            if other {
                return None;
            }
            let f = outline_fit(i, level, lk)?;
            let u = outlines.share(i, lk, used);
            let (a, b) = (used.apply(p), f.sim.apply(p));
            if u + OUTLINE_GAIN > f.score || (a[0] - b[0]).hypot(a[1] - b[1]) < OUTLINE_MIN_MOVE_FT * upf {
                return None;
            }
            if outline_said.lock().is_ok_and(|mut s| s.len() < MAX_PLACER_MEMO && s.insert((i, lk.to_string()))) {
                let number = names_o.get(i).cloned().unwrap_or_default();
                progress_line(&format!(
                    "  placer: {number} on {level} by its outline: its placement puts {:.0}% of its outline on the level's, its own outline {:.0}%: used",
                    u * 100.0,
                    f.score * 100.0
                ));
                log_sheet(
                    &log_o,
                    json!({"sheet": number, key::LEVEL: level, "method": "outline", "transform": {"a": f.sim.a, "b": f.sim.b, "tx": f.sim.tx, "ty": f.sim.ty},
                        "score": f.score, "margin": f.margin, "other_on_outline": u, "used": true}),
                );
            }
            Some(f.sim)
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
    // A whole sheet's fit flat over scales gives way to its one view's fit on the level (Q6984).
    let one_view_fit = {
        let (level_views, level_view_fit) = (level_views.clone(), level_view_fit.clone());
        let boxes: Vec<[f64; 4]> = sheet_rects.iter().map(|(_, r)| *r).collect();
        move |i: usize, level: &str, key: &str| -> Option<cadaddy_mepfix::tagid::Sim> {
            let b = boxes.get(i)?;
            let mut views = (0..level_views.len()).filter(|v| level_views.get(*v).is_some_and(|(k, r, _)| k == key && inside(b, mid(r))));
            let (Some(v), None) = (views.next(), views.next()) else { return None };
            level_view_fit(v, level)
        }
    };
    let own_fit = own_fit_of(plan_sheet, target, parts, plan_upf, sheet_fits, &lines, &log_p, &sheet_names, upf, one_view_fit);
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
    let view_level_of = view_level_of_views(&cut_of, &target_v, &log, &sheet_names, trade_views, level_key);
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
    let fit_of = fit_of_sheets(
        inside,
        mid,
        lands_c,
        level_view_fit_c,
        own_fit,
        plan_of,
        view_level_c,
        chained,
        level_views_c,
        lines_c,
        log_c,
        names_c,
        parts_c,
        sheet_boxes,
        sheet_levels,
    );
    // Another plan view of the floor on its level's own plan sheet (Q6641: a reflected ceiling
    // plan under the floor plan): the sheet's frame puts the plan view on itself and leaves the
    // view beside it off the building, and the sheet can't be fitted onto itself. The view's
    // linework (its biggest block: its title and notes stand apart) laid on the plan view's at
    // the sheet's scale, one to one, as a separate sheet of the same floor would be.
    let beside_fit = beside_fit_of(inside, level_key, beside_views, k_in0, &log, &sheet_names);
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
    let view_fit = view_fit_of(
        cut_of,
        inside,
        mid,
        plan_sheet_v,
        target_v,
        &lines,
        &log,
        other_level,
        parts_v,
        plan_upf_v,
        &sheet_names,
        upf,
        view_rects_v,
        room_types,
        level_key,
    );
    let lines_pl = lines.clone();
    // A view's screened background laid on its level's floor plan; once per background and level.
    let background_fit = background_fit_of(level_key, ratio_bg, backgrounds, bases, fits, k_in, lines, log_bg, plan_lines);
    // The ways after the sheet's grid lines, tags and frame, in turn, each placement that lands
    // `p`: the first alone, or (`all`) every one, for a frame that doesn't hold alone to be weighed
    // against (Q6908); or (`Ways::Sheet`) every placement of the sheet holding `p` that no point
    // chooses: each of its views' background fits, its level views' and its linework's.
    let lines_lw = lines_pl.clone();
    let later_ways = later_ways_of(inside, mid, level_key, background_fit, level_view_fit, beside_fit, fit_of, backgrounds_w, level_views, lines_lw);
    // A frame placement that doesn't hold alone is a guess that the two sheets draw the building
    // in the same spot (Q6908: a plumbing plan laid by the architect's frame 30' off, its view's
    // background fit at 98%): weighed against the sheet's other placements by the share of its
    // drawing each lands on the building ([`frame_gives_way`]), never taken on order alone.
    let land_memo: std::sync::Mutex<std::collections::HashMap<(usize, String, [u64; 4]), Option<f64>>> = Default::default();
    let weighed_said: std::sync::Mutex<BTreeSet<(usize, String, [i64; 2])>> = Default::default();
    let verdicts: std::sync::Mutex<std::collections::HashMap<(usize, String), bool>> = Default::default();
    let (lines_w, lands_w, log_w, names_w) = (lines_pl.clone(), lands_at.clone(), log.clone(), sheet_names.clone());
    let place = place_by_fits(place, later_ways, level_key, land_memo, weighed_said, verdicts, lines_w, lands_w, log_w, names_w);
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
    let placed = placed_on_plans(
        inside,
        level_key,
        lands_at,
        on_plan_at,
        place,
        view_fit,
        by_outline,
        view_level_of,
        enlarged,
        grid_v,
        lines_pl,
        sheet_rects,
        shelled,
    );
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

/// The levels' plan regions, the sheets' plan and other views, the views' rects and the grid
/// intersections the placer reads (a step of [`arch_placer`]).
fn placer_views_and_grid<I, M, L, K>(
    inside: I,
    mid: M,
    lap: L,
    level_key: K,
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    sheets: &[super::identity::SheetBox],
    plans: &[(String, [f64; 4])],
    others: &[[f64; 4]],
    sheet_views: &SheetViews,
    upf: f64,
) -> (
    Vec<(String, [f64; 4])>,
    Vec<[f64; 4]>,
    Vec<[f64; 4]>,
    Vec<(String, [f64; 4])>,
    std::sync::Arc<super::grids::GridPlacer>,
    std::sync::Arc<super::grids::GridPlacer>,
)
where
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    M: Fn(&[f64; 4]) -> [f64; 2],
    L: Fn(&str),
    K: Fn(&str) -> String,
{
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
    let mut wanted = others.to_vec();
    wanted.extend(plans.iter().filter_map(|(_, r)| sheets.iter().find(|b| inside(&b.rect, mid(r))).map(|b| b.rect)));
    drop(sheet_views.of(d, &wanted));
    lap("sheets' views read");
    let mut grid_views = sheet_plan_views(sheet_views, d, others);
    grid_views.extend(view_rects.iter().map(|(_, r)| *r));
    let grid = std::sync::Arc::new(super::grids::GridPlacer::new(d, upf, plans, others, &grid_views));
    // A view's own grid lines place its points on a sheet placed view by view too (Q6887).
    let grid_v = grid.clone();
    lap("grid intersections read");
    progress_line(&format!("  grid intersections: {}", grid.summary()));
    (regions, plan_views, not_plan, view_rects, grid, grid_v)
}

/// The plans' own linework, each level's views sampled, the backgrounds and the bases (a step of
/// [`arch_placer`]).
fn placer_plan_linework<I, L, K>(
    inside: I,
    lap: L,
    level_key: K,
    d: &cadaddy_doc::Drawing,
    sp: &cadaddy_walk3d::BuildingSpec,
    others: &[[f64; 4]],
    plans: &[(String, [f64; 4])],
) -> (
    std::sync::Arc<super::grids::Backgrounds>,
    f64,
    Vec<(String, Vec<cadaddy_geom::Vec2>)>,
    std::sync::Mutex<std::collections::HashMap<usize, Option<cadaddy_mepfix::tagid::Sim>>>,
    Vec<(String, [f64; 2])>,
    Vec<(String, Vec<cadaddy_geom::Vec2>)>,
    std::sync::Arc<Vec<(String, [f64; 4], Vec<cadaddy_geom::Vec2>)>>,
)
where
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    L: Fn(&str),
    K: Fn(&str) -> String,
{
    let backgrounds = std::sync::Arc::new(super::grids::Backgrounds::new(d, others));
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
    (backgrounds, k_in, plan_lines, view_fits, bases, plan_lines_v, level_views)
}

/// Each sheet's linework and its views: the sheets' lines, the trade and beside views, each
/// level's plan's targets (a step of [`arch_placer`]).
fn placer_sheet_linework<I, M, L>(
    inside: I,
    mid: M,
    lap: L,
    d: &cadaddy_doc::Drawing,
    others: &[[f64; 4]],
    plans: &[(String, [f64; 4])],
    sheet_views: &SheetViews,
    sheets: &[super::identity::SheetBox],
    view_rects: &[(String, [f64; 4])],
) -> (
    f64,
    std::sync::Arc<super::sheetreg::SheetLines>,
    &'static [&'static str],
    Vec<TitledViews>,
    Vec<(String, [f64; 4])>,
    std::sync::Arc<Vec<BesideViews>>,
    std::sync::Arc<Vec<(String, usize, Vec<cadaddy_geom::Vec2>)>>,
)
where
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    M: Fn(&[f64; 4]) -> [f64; 2],
    L: Fn(&str),
{
    // Each sheet's linework, its border and title block left out, and each level's plan's: to
    // check a placement by the frame and to fit a sheet nothing else places (Q6284).
    // A sheet's plan views are its drawing, never the template its size group shares (Q6966):
    // each sheet's titled plan views, every sheet read (those the placer read before are kept).
    let k_in0 = super::perceive::units_per_inch(d);
    let rects: Vec<[f64; 4]> = sheets.iter().map(|b| b.rect).collect();
    let plan_views: Vec<Vec<[f64; 4]>> = sheet_views
        .of(d, &rects)
        .iter()
        .map(|v| v.iter().filter(|(title, _)| !cadaddy_mepfix::sheet_reader::names_no_plan(title)).map(|(_, r)| *r).collect())
        .collect();
    let lines = std::sync::Arc::new(super::sheetreg::SheetLines::with_views(d, &rects, k_in0, &plan_views));
    lap(&format!("sheet templates ({})", lines.templates()));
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
                // Never grown into most of the sheet's linework (Q6934, [`sheet_cut`]).
                let all = lines.count(i, None) as f64;
                let keeps = |r: &[f64; 4]| (lines.count(i, Some(r)) as f64) < VIEW_OF_ITS_SHEET * all;
                let stopped = grown_views(&mut t.0, &others, &blocks, reach, &keeps);
                t.1.extend(stopped);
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
    let view_rects_v = view_rects.to_vec();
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
    (k_in0, lines, other_level, trade_views, view_rects_v, beside_views, targets)
}

/// Whether a sheet's frame placement onto its level's plan holds, and whether it holds alone
/// (a maker of [`arch_placer`]'s, [`FrameCheck`]).
fn frame_holds_of<T>(
    target_f: T,
    frame_checks: std::sync::Mutex<std::collections::HashMap<(usize, String), FrameCheck>>,
    lines_f: std::sync::Arc<super::sheetreg::SheetLines>,
    log_f: PlacerLog,
    parts_f: std::sync::Arc<Vec<BTreeSet<(String, String)>>>,
    planless_f: BTreeSet<String>,
) -> impl Fn(usize, usize, &str, &str, &str, &str, &cadaddy_mepfix::tagid::Sim) -> FrameCheck
where
    T: Fn(&str) -> Vec<cadaddy_geom::Vec2>,
{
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
            json!({"sheet": number, key::LEVEL: level, "onto": onto, "method": "frame", "transform": {"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty},
                "linework_on_plan": share.map(|s| s.0), "plan_on_linework": share.map(|s| s.1), "used": holds, "alone": alone, "why_not": why_not}),
        );
        let check = FrameCheck { holds, alone };
        if let Ok(mut c) = frame_checks.lock() {
            c.insert(id, check);
        }
        check
    }
}

/// The sheet's placement by its grid lines, its tags or its frame; `true` with a frame that
/// doesn't hold alone (Q6908; a maker of [`arch_placer`]'s).
fn place_by_registration<H, I, R, K>(
    frame_holds: H,
    inside: I,
    is_ref: R,
    level_key: K,
    grid_said: std::sync::Mutex<BTreeSet<(usize, String)>>,
    grid: std::sync::Arc<super::grids::GridPlacer>,
    log_g: PlacerLog,
    not_plan: Vec<[f64; 4]>,
    plan_views: Vec<[f64; 4]>,
    reg: super::identity::Registration,
    sheets: Vec<super::identity::SheetBox>,
    view_rects: Vec<(String, [f64; 4])>,
) -> impl Fn([f64; 2], &str) -> Option<(cadaddy_mepfix::tagid::Sim, bool)>
where
    H: Fn(usize, usize, &str, &str, &str, &str, &cadaddy_mepfix::tagid::Sim) -> FrameCheck,
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    R: Fn(&super::identity::SheetBox) -> bool,
    K: Fn(&str) -> String,
{
    move |p: [f64; 2], level: &str| -> Option<(cadaddy_mepfix::tagid::Sim, bool)> {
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
                log_sheet(&log_g, json!({"sheet": sheet.number, key::LEVEL: level, "method": "grid", "scale": k, "used": true}));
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
    }
}

fn view_level_of_views<C, T, K>(
    cut_of: &std::sync::Arc<C>,
    target_v: &T,
    log: &PlacerLog,
    sheet_names: &[String],
    trade_views: std::sync::Arc<Vec<TitledViews>>,
    level_key: K,
) -> std::sync::Arc<impl Fn(usize, Option<[f64; 2]>, &str) -> ViewLevel + use<C, T, K>>
where
    C: Fn(usize) -> std::sync::Arc<Vec<super::view_scales::SheetCut>>,
    T: Fn(&str) -> Vec<cadaddy_geom::Vec2> + Clone,
    K: Fn(&str) -> String,
{
    {
        let (cut_of, target, log, names) = (cut_of.clone(), target_v.clone(), log.clone(), sheet_names.to_vec());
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
                    json!({"sheet": number, key::LEVEL: level, "method": "views by level", "level_views": titles(true), "other_views": titles(false),
                        "used": true, "why": "a sheet of this level's view beside another level's plan: never registered whole onto this level"}),
                );
            }
            v
        })
    }
}

fn placed_on_plans<I, K, D, O, P, F, B, W>(
    inside: I,
    level_key: K,
    lands_at: std::sync::Arc<D>,
    on_plan_at: O,
    place: P,
    view_fit: F,
    by_outline: B,
    view_level_of: std::sync::Arc<W>,
    enlarged: Vec<EnlargedFit>,
    grid_v: std::sync::Arc<super::grids::GridPlacer>,
    lines_pl: std::sync::Arc<super::sheetreg::SheetLines>,
    sheet_rects: Vec<(String, [f64; 4])>,
    shelled: BTreeSet<String>,
) -> impl Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>
where
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    K: Fn(&str) -> String,
    D: Fn(&str, [f64; 2]) -> bool,
    O: Fn(&str, [f64; 2]) -> bool,
    P: Fn([f64; 2], &str, &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool) -> Option<cadaddy_mepfix::tagid::Sim>,
    F: Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
    B: Fn(usize, &str, &str, &cadaddy_mepfix::tagid::Sim, [f64; 2]) -> Option<cadaddy_mepfix::tagid::Sim>,
    W: Fn(usize, Option<[f64; 2]>, &str) -> ViewLevel,
{
    move |p: [f64; 2], level: &str| {
        let key = level_key(level);
        let lands = |m: &cadaddy_mepfix::tagid::Sim| lands_at(&key, m.apply(p));
        let on_plan = |m: &cadaddy_mepfix::tagid::Sim| on_plan_at(&key, m.apply(p));
        // The registered enlarged view holding the point, and its placement: onto its overall plan
        // by the sheet map's fit, then from there as that plan's points go.
        let sheet = sheet_rects.iter().find(|(_, r)| inside(r, p)).map(|(n, _)| n.as_str());
        let view_here = |e: &&EnlargedFit| {
            sheet.is_some_and(|sh| cadaddy_mepfix::printlinks::norm_sheet(&e.sheet) == sh)
                && inside(&e.reach, p)
                && !e.inner.iter().any(|r| inside(r, p))
        };
        let by_view = |e: &EnlargedFit, lands: &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool| {
            let q = e.fit.apply(p);
            let lands_q = |m: &cadaddy_mepfix::tagid::Sim| lands(&e.fit.then(m));
            place(q, level, &lands_q).map(|m| e.fit.then(&m))
        };
        let rule = lines_pl.sheet_at(p).map_or(ViewLevel::Free, |i| view_level_of(i, Some(p), level));
        if rule == ViewLevel::Never {
            // A view of this level the sheet map registered (its callout drawn on this level's
            // plan), beside the sheet's views titled for other levels (an equipment room's
            // enlarged plan among every floor's room views, Q6958): placed by that
            // registration alone. Anything else on such a sheet is another level's.
            let e = enlarged.iter().filter(view_here).find(|e| !e.level.is_empty() && level_key(&e.level) == key)?;
            return by_view(e, &lands).or_else(|| if shelled.contains(&key) { by_view(e, &on_plan) } else { None });
        }
        let whole_sheet = rule == ViewLevel::Free;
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
                    enlarged.iter().find(view_here).and_then(|e| by_view(e, lands))
                })
                // Else the plan view holding it, on its own (Q6640): last, after the enlarged views the
                // sheet map registered (its registration of a view is the job's, by the box round it).
                .or_else(|| view_fit(p, level).filter(|m| lands(m)))
        };
        let got = ways(&lands).or_else(|| if shelled.contains(&key) { ways(&on_plan) } else { None });
        // A trade plan whose placement lays its outline well off its level's, while its own outline
        // lies decisively on the level's: by its outline (Q6933). Never a point no way places (a
        // sheet left out stays out: another building's plan draws the same outline).
        if whole_sheet
            && let Some(used) = got.as_ref()
            && let Some(i) = lines_pl.sheet_at(p)
            && let Some(o) = by_outline(i, level, &key, used, p)
            && (lands(&o) || (shelled.contains(&key) && on_plan(&o)))
        {
            return Some(o);
        }
        got
    }
}

fn level_view_fit_of(
    level_views: &std::sync::Arc<Vec<(String, [f64; 4], Vec<cadaddy_geom::Vec2>)>>,
    view_fits: std::sync::Mutex<std::collections::HashMap<usize, Option<cadaddy_mepfix::tagid::Sim>>>,
    plan_lines_v: Vec<(String, Vec<cadaddy_geom::Vec2>)>,
    k_in: f64,
) -> std::sync::Arc<impl Fn(usize, &str) -> Option<cadaddy_mepfix::tagid::Sim> + use<>> {
    {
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
    }
}

fn own_fit_of<P, T, V>(
    plan_sheet: P,
    target: T,
    parts: std::sync::Arc<Vec<BTreeSet<(String, String)>>>,
    plan_upf: std::sync::Arc<Vec<Option<f64>>>,
    sheet_fits: std::sync::Mutex<std::collections::HashMap<(usize, String), Option<cadaddy_mepfix::tagid::Sim>>>,
    lines: &std::sync::Arc<super::sheetreg::SheetLines>,
    log_p: &PlacerLog,
    sheet_names: &[String],
    upf: f64,
    one_view_fit: V,
) -> impl Fn(usize, &str, &str) -> Option<cadaddy_mepfix::tagid::Sim> + use<P, T, V>
where
    P: Fn(&str) -> Option<usize>,
    T: Fn(&str) -> Vec<cadaddy_geom::Vec2>,
    V: Fn(usize, &str, &str) -> Option<cadaddy_mepfix::tagid::Sim>,
{
    {
        let lines = lines.clone();
        let log_p = log_p.clone();
        let sheet_names = sheet_names.to_vec();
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
            // A fit flat over scales is not decisive of the sheet's scale or place: where the
            // sheet's one view of the level fits on its own, at its printed scale, that fit wins
            // (Q6984: a plumbing plan placed 3.5% small, its fixtures' tags landing feet from
            // the same fixtures' tags on the water plan, each built twice).
            let view = fit.as_ref().filter(|f| f.flat_over_scales()).and_then(|_| one_view_fit(i, level, key));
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
                            "; drawn {:.1}% {} than its printed scale (placed at the scale it is drawn at{})",
                            (k - 1.0).abs() * 100.0,
                            if k < 1.0 { "smaller" } else { "larger" },
                            f.plateau.map_or_else(String::new, |(lo, hi)| format!("; it fits as well from {lo:.2} to {hi:.2} of it"))
                        ))
                    )
                ),
                started.elapsed().as_secs_f64()
            ));
            log_sheet(
                &log_p,
                match &fit {
                    Some(f) => {
                        json!({"sheet": number, key::LEVEL: level, "method": "linework", "transform": {"a": f.sim.a, "b": f.sim.b, "tx": f.sim.tx, "ty": f.sim.ty},
                        "scale": f.sim.scale(), "ratio": ratio, "score": f.score, "margin": f.margin, "drawn_off_scale": f.off_scale, "lead": f.lead, "used": view.is_none()})
                    }
                    None => json!({"sheet": number, key::LEVEL: level, "method": "none", "used": false, "ratio": ratio,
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
            if let (Some(f), Some(m)) = (&fit, &view) {
                progress_line(&format!(
                    "  placer: {number} on {level} by its view's fit (scale {:.3}, offset [{:.0}, {:.0}]): its whole sheet's fit is flat over scales ({:.0}% at {:.3}, {:.0} points over the scales away from it): not decisive",
                    m.scale(),
                    m.tx,
                    m.ty,
                    f.score * 100.0,
                    f.sim.scale(),
                    f.lead.unwrap_or(0.0) * 100.0
                ));
                log_sheet(
                    &log_p,
                    json!({"sheet": number, key::LEVEL: level, "method": "level view", "transform": {"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty}, "used": true,
                        "whole_sheet_fit": {"scale": f.sim.scale(), "score": f.score, "lead": f.lead, "used": false,
                            "why_not": "flat over scales: no clear peak says the scale it is drawn at"}}),
                );
            }
            let got = view.or_else(|| fit.map(|f| f.sim));
            sheet_fits.lock().ok()?.insert(id, got);
            got
        }
    }
}

fn beside_fit_of<I, K>(
    inside: I,
    level_key: K,
    beside_views: std::sync::Arc<Vec<BesideViews>>,
    k_in0: f64,
    log: &PlacerLog,
    sheet_names: &[String],
) -> impl Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> + use<I, K>
where
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    K: Fn(&str) -> String,
{
    {
        let (log, names) = (log.clone(), sheet_names.to_vec());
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
                json!({"sheet": number, key::LEVEL: level, "method": "plan view beside the plan", "view": view,
                    "transform": got.map(|m| json!({"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty})),
                    "score": fit.map(|f| f.2), "margin": fit.map(|f| f.3), "used": got.is_some(),
                    "why_not": got.is_none().then_some("its linework doesn't lie on the plan beside it at the sheet's scale")}),
            );
            fits.lock().ok()?.insert((bi, vi), got);
            got
        }
    }
}

fn fit_of_sheets<I, M, D, V, O, P, W>(
    inside: I,
    mid: M,
    lands_c: std::sync::Arc<D>,
    level_view_fit_c: std::sync::Arc<V>,
    own_fit: O,
    plan_of: P,
    view_level_c: std::sync::Arc<W>,
    chained: std::sync::Mutex<std::collections::HashMap<(usize, String), Option<cadaddy_mepfix::tagid::Sim>>>,
    level_views_c: std::sync::Arc<Vec<(String, [f64; 4], Vec<cadaddy_geom::Vec2>)>>,
    lines_c: std::sync::Arc<super::sheetreg::SheetLines>,
    log_c: PlacerLog,
    names_c: Vec<String>,
    parts_c: std::sync::Arc<Vec<BTreeSet<(String, String)>>>,
    sheet_boxes: Vec<[f64; 4]>,
    sheet_levels: Vec<String>,
) -> impl Fn(usize, &str, &str) -> Option<cadaddy_mepfix::tagid::Sim>
where
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    M: Fn(&[f64; 4]) -> [f64; 2],
    D: Fn(&str, [f64; 2]) -> bool,
    V: Fn(usize, &str) -> Option<cadaddy_mepfix::tagid::Sim>,
    O: Fn(usize, &str, &str) -> Option<cadaddy_mepfix::tagid::Sim>,
    P: Fn(&str) -> Option<usize>,
    W: Fn(usize, Option<[f64; 2]>, &str) -> ViewLevel,
{
    move |i: usize, level: &str, key: &str| -> Option<cadaddy_mepfix::tagid::Sim> {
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
                    json!({"sheet": name(i), key::LEVEL: level, "method": "sibling", "onto": name(j), "transform": {"a": s.a, "b": s.b, "tx": s.tx, "ty": s.ty},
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
                    json!({"sheet": name(i), key::LEVEL: level, "method": "sibling", "onto": name(j), "transform": {"a": s.a, "b": s.b, "tx": s.tx, "ty": s.ty},
                        "linework_on_sheet": on, "sheet_on_linework": under, "on_building": l, "used": true}),
                );
                Some(s)
            }
            (None, None) => None,
        };
        chained.lock().ok()?.insert(id, got);
        got
    }
}

/// A view's screened background laid on its level's floor plan; once per background and level
/// (a maker of [`arch_placer`]'s).
fn background_fit_of<K, R>(
    level_key: K,
    ratio_bg: R,
    backgrounds: std::sync::Arc<super::grids::Backgrounds>,
    bases: Vec<(String, [f64; 2])>,
    fits: std::sync::Mutex<std::collections::HashMap<(i64, i64, String), Option<(cadaddy_mepfix::tagid::Sim, bool)>>>,
    k_in: f64,
    lines: std::sync::Arc<super::sheetreg::SheetLines>,
    log_bg: PlacerLog,
    plan_lines: Vec<(String, Vec<cadaddy_geom::Vec2>)>,
) -> impl Fn([f64; 2], &str) -> Option<(cadaddy_mepfix::tagid::Sim, bool)>
where
    K: Fn(&str) -> String,
    R: Fn(usize, &str) -> f64,
{
    move |p: [f64; 2], level: &str| -> Option<(cadaddy_mepfix::tagid::Sim, bool)> {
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
            let got = f.map(|(m, flat)| (cadaddy_mepfix::tagid::Sim { tx: m.tx + to[0] - from[0], ty: m.ty + to[1] - from[1], ..m }, flat));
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
            json!({"background": at, key::LEVEL: level, "method": "background", "used": fitd.is_some(),
                "near_tie": !matches!(whole, super::grids::ViewFit::Decisive(_)), "how": how}),
        );
        // 90% of both ways, and 3 points over the best placement 10' or more away: a floor of
        // repeating bays one bay over scores close behind (only its ends differ).
        let part = part_of_plan(&pts, tgt);
        // A part of the floor fitted a few percent off one to one: its sampling's error (a
        // few rooms can't tell 3% apart), so one to one about the view's middle.
        let mid = pts.iter().fold(cadaddy_geom::Vec2::new(0.0, 0.0), |a, q| a + *q) * (1.0 / pts.len().max(1) as f64);
        // A near tie over every scale settled off the scale its sheet prints is flat over scales
        // (Q6984): a view's own fit that holds wins over it ([`later_ways_of`]).
        let flat = whole.settled_off_scale(ratio);
        let got = fit.filter(|f| (f.2 >= 0.9 || (f.2 >= LEVEL_VIEW_F1 && part)) && f.3 >= 0.03).map(|(s, t, _, _)| {
            let (s, t) = if part && (s - 1.0).abs() < 0.05 { (1.0, t + mid * (s - 1.0)) } else { (s, t) };
            (cadaddy_mepfix::tagid::Sim::scale_offset(s, [t.x, t.y]), flat)
        });
        fits.lock().ok()?.insert(id, got);
        got
    }
}

/// The ways after the sheet's grid lines, tags and frame ([`Ways`]; a maker of [`arch_placer`]'s).
fn later_ways_of<I, M, K, B, V, S, F>(
    inside: I,
    mid: M,
    level_key: K,
    background_fit: B,
    level_view_fit: std::sync::Arc<V>,
    beside_fit: S,
    fit_of: F,
    backgrounds_w: std::sync::Arc<super::grids::Backgrounds>,
    level_views: std::sync::Arc<Vec<(String, [f64; 4], Vec<cadaddy_geom::Vec2>)>>,
    lines_lw: std::sync::Arc<super::sheetreg::SheetLines>,
) -> impl Fn([f64; 2], &str, &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool, Ways) -> Vec<(&'static str, cadaddy_mepfix::tagid::Sim)>
where
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    M: Fn(&[f64; 4]) -> [f64; 2],
    K: Fn(&str) -> String,
    B: Fn([f64; 2], &str) -> Option<(cadaddy_mepfix::tagid::Sim, bool)>,
    V: Fn(usize, &str) -> Option<cadaddy_mepfix::tagid::Sim>,
    S: Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim>,
    F: Fn(usize, &str, &str) -> Option<cadaddy_mepfix::tagid::Sim>,
{
    move |p: [f64; 2], level: &str, lands: &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool, ways_of: Ways| {
        let key = level_key(level);
        if ways_of == Ways::Sheet {
            let (rect, outlines) = backgrounds_w.outlines_at(p, MAX_WEIGHED_BACKGROUNDS).unwrap_or(([p[0], p[1], p[0], p[1]], Vec::new()));
            let mut got: Vec<(&'static str, cadaddy_mepfix::tagid::Sim)> = Vec::new();
            got.extend(
                outlines.iter().filter_map(|b| background_fit([b.center().x, b.center().y], level)).map(|(m, _)| ("its view's background fit", m)),
            );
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
        // A level's view on a sheet of several levels' plans: its whole linework laid on the
        // level's plan.
        let level_view = || level_view_fit(level_views.iter().position(|(k, r, _)| *k == key && inside(r, p))?, level);
        let ways: [(&'static str, &dyn Fn() -> Option<cadaddy_mepfix::tagid::Sim>); 4] = [
            // A background fit flat over scales gives way to the level view's fit, where that
            // holds and lands the point (Q6984).
            ("its view's background fit", &|| {
                background_fit(p, level).filter(|(_, flat)| !flat || level_view().is_none_or(|m| !lands(&m))).map(|(m, _)| m)
            }),
            ("its level view's fit", &level_view),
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
    }
}

/// The placement by the sheet's grid lines, tags or frame, a frame that doesn't hold alone
/// weighed against the later ways (Q6908), else the first of the later ways that lands the
/// point (a maker of [`arch_placer`]'s).
fn place_by_fits<P, W, K, D>(
    place: P,
    later_ways: W,
    level_key: K,
    land_memo: std::sync::Mutex<std::collections::HashMap<(usize, String, [u64; 4]), Option<f64>>>,
    weighed_said: std::sync::Mutex<BTreeSet<(usize, String, [i64; 2])>>,
    verdicts: std::sync::Mutex<std::collections::HashMap<(usize, String), bool>>,
    lines_w: std::sync::Arc<super::sheetreg::SheetLines>,
    lands_w: std::sync::Arc<D>,
    log_w: PlacerLog,
    names_w: Vec<String>,
) -> impl Fn([f64; 2], &str, &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool) -> Option<cadaddy_mepfix::tagid::Sim>
where
    P: Fn([f64; 2], &str) -> Option<(cadaddy_mepfix::tagid::Sim, bool)>,
    W: Fn([f64; 2], &str, &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool, Ways) -> Vec<(&'static str, cadaddy_mepfix::tagid::Sim)>,
    K: Fn(&str) -> String,
    D: Fn(&str, [f64; 2]) -> bool,
{
    move |p: [f64; 2], level: &str, lands: &dyn Fn(&cadaddy_mepfix::tagid::Sim) -> bool| {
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
                    json!({"sheet": number, key::LEVEL: level, "method": "frame weighed", "frame": {"transform": tf(&fm), "on_building": on_frame},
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
                json!({"sheet": number, key::LEVEL: level, "method": "frame given way", "transform": tf(&used),
                    "others": weighed.iter().map(|(n, m, l)| json!({"way": n, "transform": tf(m), "on_building": l})).collect::<Vec<_>>()}),
            );
        }
        Some(used)
    }
}

fn view_fit_of<C, I, M, P, T, K>(
    cut_of: std::sync::Arc<C>,
    inside: I,
    mid: M,
    plan_sheet_v: P,
    target_v: T,
    lines: &std::sync::Arc<super::sheetreg::SheetLines>,
    log: &PlacerLog,
    other_level: &'static [&'static str],
    parts_v: std::sync::Arc<Vec<BTreeSet<(String, String)>>>,
    plan_upf_v: std::sync::Arc<Vec<Option<f64>>>,
    sheet_names: &[String],
    upf: f64,
    view_rects_v: Vec<(String, [f64; 4])>,
    room_types: RoomTypes,
    level_key: K,
) -> impl Fn([f64; 2], &str) -> Option<cadaddy_mepfix::tagid::Sim> + use<C, I, M, P, T, K>
where
    K: Fn(&str) -> String,
    C: Fn(usize) -> std::sync::Arc<Vec<super::view_scales::SheetCut>>,
    I: Fn(&[f64; 4], [f64; 2]) -> bool,
    M: Fn(&[f64; 4]) -> [f64; 2],
    P: Fn(&str) -> Option<usize>,
    T: Fn(&str) -> Vec<cadaddy_geom::Vec2>,
{
    {
        let (lines, log, names) = (lines.clone(), log.clone(), sheet_names.to_vec());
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
                json!({"sheet": number, key::LEVEL: level, "method": "linework view", "view": v.title, "region": region,
                    "view_points": v.pts.len(), "plan_points": tgt.len(), "ratio": ratio,
                    "transform": got.map(|m| json!({"a": m.a, "b": m.b, "tx": m.tx, "ty": m.ty})),
                    "scale": got.map(|m| m.scale()), "score": fit.as_ref().ok().map(|f| f.score), "margin": fit.as_ref().ok().map(|f| f.margin),
                    "drawn_off_scale": fit.as_ref().ok().and_then(|f| f.off_scale), "used": got.is_some(), "why_not": fit.err()}),
            );
            fits.lock().ok()?.insert(id, got);
            got
        }
    }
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

/// Outline cells, in feet (Q6933).
const OUTLINE_CELL_FT: f64 = 0.25;
/// A trade plan's outline fit places it when this share of its outline lies on its level's...
const OUTLINE_F1: f64 = 0.3;
/// ...and this much over the best placement 10' or more away (a plan's outline slid along its
/// own long walls lies partly on them all the same).
const OUTLINE_MARGIN: f64 = 0.1;
/// A placement whose sheet's outline lies this much less on its level's than the sheet's own
/// outline fit gives way to it (Q6933: a low-voltage plan laid 8' off its floor both ways by its
/// interior lines, 1% of its outline on the floor's walls against 42%; a roof power plan laid
/// point by point by three background fits, 8-10% against 63%). Placements a few inches apart
/// lie within a few points of each other.
const OUTLINE_GAIN: f64 = 0.15;
/// A placement the outline fit moves a point less than this (feet) stays: the sheet's own fit
/// weighs finer lines than the outline's cells (Q6933: a roof power plan's background fit a foot
/// off its outline's).
const OUTLINE_MIN_MOVE_FT: f64 = 3.0;
/// A trade plan's outline is its level's whole outline drawn again when it is this share of its
/// size each way at least (a part of the floor, an enlarged view, is not)...
const OUTLINE_MIN_SPAN: f64 = 0.8;
/// ...and this much at most (its tags, leaders and title rule round it).
const OUTLINE_MAX_SPAN: f64 = 1.6;

/// Each trade sheet's plan outline and each level's (Q6933, [`super::super::outline`]): a level
/// with a shell, its exterior walls; else (the roof) its plan's edge.
struct LevelOutlines {
    sheets: Vec<Option<super::super::outline::Outline>>,
    levels: Vec<(String, super::super::outline::Target, bool)>,
    upf: f64,
}

impl LevelOutlines {
    fn new(
        d: &cadaddy_doc::Drawing,
        sheets: &[super::identity::SheetBox],
        others: &[[f64; 4]],
        lines: &super::sheetreg::SheetLines,
        plans: &[(String, [f64; 4])],
        shells: &[(String, Vec<[cadaddy_geom::Vec2; 2]>)],
        upf: f64,
    ) -> Self {
        use super::super::outline::{Outline, Raster, Target};
        let cell = OUTLINE_CELL_FT * upf;
        // Each trade sheet's plan: its biggest block of lines (its legend, notes and title stand
        // apart), a foot round; and each level with no shell's plan.
        let mut rects: Vec<([f64; 4], Option<usize>, Option<String>)> = Vec::new();
        for (i, b) in sheets.iter().enumerate() {
            if !others.contains(&b.rect) {
                continue;
            }
            if let Some(r) = lines.plan_block(i) {
                rects.push(([r[0] - upf, r[1] - upf, r[2] + upf, r[3] + upf], Some(i), None));
            }
        }
        for (k, r) in plans {
            if !shells.iter().any(|(s, _)| s == k) && !rects.iter().any(|(_, _, l)| l.as_ref() == Some(k)) {
                rects.push((*r, None, Some(k.clone())));
            }
        }
        let mut rasters: Vec<Option<Raster>> = rects.iter().map(|(r, _, _)| Raster::new(*r, cell)).collect();
        // One walk of the drawing, each line into the rasters holding its middle.
        let mut order: Vec<usize> = (0..rects.len()).collect();
        order.sort_by(|a, b| rects[*a].0[0].total_cmp(&rects[*b].0[0]));
        let lefts: Vec<f64> = order.iter().filter_map(|i| rects.get(*i).map(|r| r.0[0])).collect();
        for e in super::bspec::plan_objects(d) {
            let segs: Vec<(cadaddy_geom::Vec2, cadaddy_geom::Vec2)> = match &e.kind {
                cadaddy_doc::EntityKind::Line(l) => vec![(l.a.xy(), l.b.xy())],
                cadaddy_doc::EntityKind::LwPolyline(pl) => {
                    let mut v: Vec<_> = pl.vertices.windows(2).filter_map(|w| Some((w.first()?.p, w.get(1)?.p))).collect();
                    if pl.closed
                        && pl.vertices.len() > 2
                        && let (Some(a), Some(b)) = (pl.vertices.last(), pl.vertices.first())
                    {
                        v.push((a.p, b.p));
                    }
                    v
                }
                _ => continue,
            };
            let Some(c) = super::bspec::centre(d, e) else { continue };
            let upto = lefts.partition_point(|x| *x <= c.x);
            for &j in order.iter().take(upto).rev().take(64) {
                let Some((r, _, _)) = rects.get(j) else { continue };
                if c.x >= r[0]
                    && c.x <= r[2]
                    && c.y >= r[1]
                    && c.y <= r[3]
                    && let Some(Some(ra)) = rasters.get_mut(j)
                {
                    for (a, b) in &segs {
                        ra.mark_segment(*a, *b);
                    }
                }
            }
        }
        let mut out = LevelOutlines { sheets: vec![None; sheets.len()], levels: Vec::new(), upf };
        for ((_, i, level), ra) in rects.iter().zip(rasters.iter_mut()) {
            let Some(ra) = ra.take() else { continue };
            let o = ra.outline();
            if o.pts.is_empty() {
                continue;
            }
            match (i, level) {
                (Some(i), _) => {
                    if let Some(s) = out.sheets.get_mut(*i) {
                        *s = Some(o);
                    }
                }
                (None, Some(k)) => {
                    if let Some(t) = Target::new(o) {
                        out.levels.push((k.clone(), t, false));
                    }
                }
                _ => {}
            }
        }
        for (k, r) in shells {
            if let Some(t) = Outline::of_rects(r, cell).and_then(Target::new) {
                out.levels.push((k.clone(), t, true));
            }
        }
        out
    }

    /// Sheet `i` laid on level `key`'s outline by its own at `ratio`, when that is decisive and its
    /// outline draws the level's whole.
    fn fit(&self, i: usize, key: &str, ratio: f64) -> Option<super::super::outline::OutlineFit> {
        let src = self.sheets.get(i)?.as_ref()?;
        let (_, tgt, _) = self.levels.iter().find(|(k, _, _)| k == key)?;
        if !super::super::outline::spans_alike(src, &tgt.outline, ratio, OUTLINE_MIN_SPAN, OUTLINE_MAX_SPAN) {
            return None;
        }
        super::super::outline::fit(src, tgt, ratio, self.upf).filter(|f| f.score >= OUTLINE_F1 && f.margin >= OUTLINE_MARGIN)
    }

    /// The share of sheet `i`'s outline that `m` lays on level `key`'s.
    fn share(&self, i: usize, key: &str, m: &cadaddy_mepfix::tagid::Sim) -> f64 {
        match (self.sheets.get(i).and_then(Option::as_ref), self.levels.iter().find(|(k, _, _)| k == key)) {
            (Some(src), Some((_, tgt, _))) => tgt.share(src, m),
            _ => 0.0,
        }
    }

    /// What level `key`'s outline is, for the log.
    fn what(&self, key: &str) -> &'static str {
        match self.levels.iter().find(|(k, _, _)| k == key) {
            Some((_, _, true)) => "its exterior walls",
            _ => "its plan's edge",
        }
    }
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
        let level_of = e.get(key::LEVEL).and_then(Value::as_str).unwrap_or("");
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
