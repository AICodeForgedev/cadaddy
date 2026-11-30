//! BIM build: the site work step (site sheets and civil utilities read, built, said) and the finished grade.

use super::*;
use cadaddy_mepfix::key;

/// A spare circuit of the nearest electrical panel on `level` to `at` (sheet units): the panel,
/// the circuit (the schedule's spares, then its spaces, else a new breaker `X1`…) and what the
/// breaker is. `taken`: how many each panel gave already. `None`: no panel on that level.
pub(super) fn spare_on_nearest_panel(
    sp: &cadaddy_walk3d::BuildingSpec,
    level: &str,
    at: [f64; 2],
    taken: &mut BTreeMap<String, usize>,
) -> Option<(String, String, String)> {
    let kinds = &super::conduitroute::rules().gear.kinds;
    let panel = sp
        .mep
        .equipment
        .iter()
        .filter(|e| same_level_name(&e.level, level))
        .filter(|e| {
            let k = format!("{} {}", e.kind, e.title).to_ascii_lowercase();
            kinds.iter().any(|w| k.contains(w.as_str()))
        })
        .map(|e| {
            let c = [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0];
            ((c[0] - at[0]).abs() + (c[1] - at[1]).abs(), e)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))?
        .1;
    let (spare, space) = super::conduitroute::gap::spare_circuits(sp, &panel.tag);
    let free: Vec<String> = spare.into_iter().chain(space).collect();
    let n = taken.entry(panel.tag.to_ascii_uppercase()).or_default();
    let got = match free.get(*n) {
        Some(c) => (panel.tag.clone(), c.clone(), format!("spare {c}")),
        None => (panel.tag.clone(), format!("X{}", n.saturating_sub(free.len()) + 1), "no spare listed: a new breaker".to_string()),
    };
    *n += 1;
    Some(got)
}

/// The pull boxes the field sets on panels whose entry window can't take their raceways (the
/// routing's entry `conflicts` with a raceway count): one per panel and side, as wide as the panel
/// or the raceways need (`E-ENTRY-PULLBOX`: NEC 314.28(A)(2) for an angle pull, six times the
/// largest raceway plus the others), built inferred over (under) the panel. The conflicts they
/// settle.
pub(super) fn entry_pull_boxes(s: &mut Session, report: &Value) -> usize {
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return 0 };
    let rule = super::provenance::rule("E-ENTRY-PULLBOX");
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // By panel, level and side: the raceways that don't fit and the most the window holds.
    let mut by: BTreeMap<(String, String, String), (usize, usize, usize)> = BTreeMap::new();
    for c in report["conflicts"].as_array().into_iter().flatten().take(10_000) {
        let (Some(gear), Some(level)) = (c["gear"].as_str(), c[key::LEVEL].as_str()) else { continue };
        let Some(raceways) = c["raceways"].as_u64() else { continue };
        let e = by.entry((gear.to_string(), level.to_string(), c["side"].as_str().unwrap_or("top").to_string())).or_default();
        e.0 += 1;
        e.1 = e.1.max(raceways as usize);
        e.2 = e.2.max(c["holds"].as_u64().unwrap_or(0) as usize);
    }
    let mut new_equipment: BTreeSet<String> = BTreeSet::new();
    let mut settled = 0usize;
    for ((gear, level, side), (n, raceways, holds)) in by {
        // A build run again: the box an earlier run set is there already.
        if sp
            .mep
            .equipment
            .iter()
            .any(|e| e.kind == "pull_box" && e.tag.eq_ignore_ascii_case(&format!("{gear}-PB")) && same_level_name(&e.level, &level))
        {
            settled += n;
            continue;
        }
        let Some(g) = sp.mep.equipment.iter().find(|e| e.tag.eq_ignore_ascii_case(&gear) && same_level_name(&e.level, &level)).cloned() else {
            continue;
        };
        let largest = rule.default_size_in.max(0.5);
        let need_in = 6.0 * largest + (raceways.saturating_sub(1) as f64) * largest;
        let gear_w_in = ((g.max[0] - g.min[0]).abs().max((g.max[1] - g.min[1]).abs())) / upf * 12.0;
        let w = gear_w_in.max(need_in);
        let (cx, cy) = ((g.min[0] + g.max[0]) / 2.0, (g.min[1] + g.max[1]) / 2.0);
        // As wide as it needs along the panel's long side, 6" deep (else the panel's depth).
        let along_x = (g.max[0] - g.min[0]).abs() >= (g.max[1] - g.min[1]).abs();
        let depth = (if along_x { g.max[1] - g.min[1] } else { g.max[0] - g.min[0] }).abs().max(0.5 * upf);
        let (hw, hd) = if along_x { (w / 24.0 * upf, depth / 2.0) } else { (depth / 2.0, w / 24.0 * upf) };
        let height_ft = rule.reach_ft.max(1.0);
        let bottom = if side == "bottom" { (g.bottom_ft - height_ft).max(0.0) } else { g.bottom_ft + g.height_ft };
        let tag = format!("{gear}-PB");
        let mut props: BTreeMap<String, String> = BTreeMap::new();
        props.insert("STATUS".into(), "inferred".into());
        props.insert("BASIS".into(), rule.basis_for(&format!("{raceways} raceways into {gear}'s {side}, whose window holds {holds}")));
        props.insert("FEEDS".into(), gear.clone());
        props.insert("SIZE".into(), format!("{w:.0}\" x {:.0}\" x 6\"", height_ft * 12.0));
        props.insert("DESIGN".into(), format!("{raceways} raceways straight into the panel's {side} window ({holds} fit)"));
        let mut sources = BTreeMap::new();
        sources.insert("position".to_string(), format!("on {gear}'s {side} (trade practice)"));
        sp.mep.equipment.push(cadaddy_walk3d::MepEquipment {
            tag: tag.clone(),
            kind: "pull_box".into(),
            level: g.level.clone(),
            min: [cx - hw, cy - hd],
            max: [cx + hw, cy + hd],
            bottom_ft: bottom,
            height_ft,
            systems: vec!["E-BRANCH".into()],
            title: format!("Pull box (inferred: {})", rule.id),
            properties: props,
            sources,
            confidence: 0.5,
            ..Default::default()
        });
        new_equipment.insert(tag.to_ascii_uppercase());
        settled += n;
    }
    if new_equipment.is_empty() || build_new_mep(s, sp, Vec::new(), &new_equipment).is_err() {
        return 0;
    }
    settled
}

/// The sheet numbers of the generated underground plans, by trade.
pub(super) const UNDERGROUND_SHEETS: [(&str, &str, &str); 2] =
    [("E", "E-UG", "ELECTRICAL UNDERGROUND PLAN (GENERATED)"), ("P", "P-UG", "PLUMBING UNDERGROUND PLAN (GENERATED)")];
/// RFIs the underground proposals add, at most.
pub(super) const MAX_UG_RFIS: usize = 60;

/// Each site plan laid by its site whose building outline is stale, asked: what the sheet's
/// outline says against the building's walls and the civil sheets' site lines, and the placement
/// kept (the site's). Returns each item's line.
pub(super) fn stale_outline_rfis(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    slab: &str,
    stale: &[(String, super::sitework::Fit)],
    upf: f64,
) -> Vec<String> {
    let mut out = Vec::new();
    for (sheet, fit) in stale.iter().take(MAX_SITE_RFIS) {
        let Some(c) = fit.site.as_ref() else { continue };
        let off = c.outline_off_in.unwrap_or(0.0);
        // Where the outline strays most from the footprint's edge.
        let fp = super::ugplan::slab_box(sp, slab);
        let edge_d = |p: [f64; 2]| fp.map_or(0.0, |b| super::sitework::dist(p, super::ugplan::nearest_edge(b, p).0));
        let worst = fit.outline.iter().copied().max_by(|a, b| edge_d(*a).total_cmp(&edge_d(*b)));
        let ob = super::sitework::bbox_of(&fit.outline);
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in sheet.to_ascii_uppercase().bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-SO{:08x}", h as u32);
        let refs = c.refs.join(", ");
        let shift = c
            .outline_reg
            .as_ref()
            .map(|o| {
                fit.sheet_outline.iter().map(|p| super::sitework::dist(o.to_project(*p), fit.reg.to_project(*p))).fold(0.0, f64::max) / upf * 12.0
            })
            .unwrap_or(0.0);
        let issue = format!(
            "{sheet} prints a building outline up to {off:.0} in off the building's walls, while the site lines it shares with {refs} ({} lines, {:.0} ft) agree with them within {:.1} in: its outline is an older footprint than the building's.",
            c.features, c.matched_ft, c.residual_in
        );
        let assumed = format!(
            "The site work on {sheet} is placed by its site lines (as {refs} lay it); its outline is not used. Laid by the outline alone ({}), it would stand up to {shift:.0} in away.",
            c.outline_method
        );
        let mut rfi = cadaddy_walk3d::Rfi::new(
            cadaddy_walk3d::RfiKind::Conflict,
            slab,
            worst.unwrap_or([0.0, 0.0]),
            format!("site plan {sheet}: building outline"),
            issue,
            assumed,
        );
        rfi.id = id.clone();
        rfi.topic = "site: building outline".into();
        rfi.extent = Some([[ob[0], ob[1]], [ob[2], ob[3]]]).filter(|e| e.iter().flatten().all(|v| v.is_finite()));
        rfi.sheets = std::iter::once(sheet.clone()).chain(c.refs.iter().cloned()).chain(std::iter::once(fit.reg.reference.clone())).collect();
        rfi.sides = vec![
            cadaddy_walk3d::RfiSide { document: sheet.clone(), says: format!("its building outline, up to {off:.0} in off the building's walls") },
            cadaddy_walk3d::RfiSide { document: refs.clone(), says: format!("the site lines {sheet} shares, within {:.1} in", c.residual_in) },
            cadaddy_walk3d::RfiSide { document: fit.reg.reference.clone(), says: "the building's walls".into() },
        ];
        rfi.proposed = Some(format!("Reissue {sheet} on the current building footprint; the site work stays where its site lines put it"));
        let line = format!(
            "{id}: {sheet} outline {off:.0} in off the walls, site lines within {:.1} in of {refs}; outline alone up to {shift:.0} in away",
            c.residual_in
        );
        let room = sp.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS;
        match sp.rfis.iter_mut().find(|r| r.id == id) {
            Some(old) => *old = rfi,
            None if room => sp.rfis.push(rfi),
            None => continue,
        }
        out.push(line);
    }
    out
}

/// The trades' plans of the site built (Q6358): each site plan an electrical or MEP set issues (or,
/// when the set has none, a site sheet carrying a trade's content), laid onto the slab level by
/// the building outline it draws; its pole lights on their poles and bases, its site equipment
/// where it is drawn (the gear step's transformer moved there), the runs drawn or called between
/// them, buried, and each site circuit's home run. The panel schedules' site loads no site plan
/// carries are asked about. A rerun replaces what an earlier one built.
/// The pole lights a sheet's labels mark (`labels`: label → heads), at its heads
/// ([`super::sitework::photometric_poles`]; `upf` the sheet's units a foot), none in its luminaire
/// table (the table's own sample symbols).
pub(super) fn pole_lights_drawn(
    page: &cadaddy_doc::Drawing,
    number: &str,
    area: [f64; 4],
    labels: &BTreeMap<String, usize>,
    upf: f64,
) -> Vec<super::sitework::Light> {
    let texts = cadaddy_mepfix::sheet_facts::texts(page);
    let tables: Vec<[f64; 4]> = luminaire_schedules(&texts, || super::gridtable::segments(page), number, true).iter().map(|t| t.extent).collect();
    let in_table =
        |p: [f64; 2]| tables.iter().any(|t| p[0] >= t[0].min(t[2]) && p[0] <= t[0].max(t[2]) && p[1] >= t[1].min(t[3]) && p[1] <= t[1].max(t[3]));
    super::sitework::photometric_poles(page, area, labels, upf, &in_table)
}

/// Photometric plans of the site read for their pole lights, at most.
pub(super) const MAX_PHOTOMETRIC_SHEETS: usize = 4;
/// A page scaled to its printed scale by at most this (1" = 100' in inches is 1,200).
pub(super) const MAX_PAGE_FACTOR: f64 = 100_000.0;

/// The photometric plans of the site (Q6787): each sheet a luminaire table labelling site pole
/// lights was read from (`sp.mep.pole_lights`' sources) that is none of the site sheets read
/// (`done`, upper case), read again off its file, scaled from paper size to its printed scale (its
/// scale note) and laid on the slab level by the building it draws (the civil sheets' site lines,
/// `site_refs`). Only the pole
/// lights its labels mark are taken: the table's own sample symbols left out, its other linework
/// the site's base drawing (no runs, no equipment). Not laid on the building: its labels are not
/// used, and said so (`lines`).
pub(super) fn photometric_site_reads(
    job: &GuidedJob,
    sp: &cadaddy_walk3d::BuildingSpec,
    slab: &str,
    lum_types: &BTreeSet<String>,
    done: &BTreeSet<String>,
    site_refs: &[super::sitereg::SiteRef],
    lines: &mut Vec<String>,
) -> Vec<(String, super::sitework::SiteRead, super::sitework::Fit)> {
    use super::sitework;
    let labels: BTreeMap<String, usize> =
        sp.mep.pole_lights.iter().filter(|p| !p.label.is_empty()).map(|p| (p.label.clone(), usize::try_from(p.heads).unwrap_or(1))).collect();
    let sources: BTreeSet<String> = sp
        .mep
        .pole_lights
        .iter()
        .filter_map(|p| p.source.split_whitespace().next())
        .map(|n| n.trim().to_ascii_uppercase())
        .filter(|n| !n.is_empty() && !done.contains(n))
        .collect();
    if sources.is_empty() || labels.is_empty() {
        return Vec::new();
    }
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let pages = pages_where(job, &|number, _, _, _| sources.contains(&number.trim().to_ascii_uppercase()));
    let mut out = Vec::new();
    for (number, mut page) in pages.into_iter().take(MAX_PHOTOMETRIC_SHEETS) {
        // Read at its printed scale (its scale note): its building outline is then laid by its
        // size, its site lines by the civil sheets'. The page comes in at paper size.
        let printed = cadaddy_mepfix::sheet_facts::sheet_plan_print_scale(&page)
            .map(|(k, _)| (k, "its plan view's scale note".to_string()))
            .or_else(|| cadaddy_mepfix::sheet_reader::scale_note(&page).map(|(t, k)| (k, format!("its scale note {t}"))));
        let per_foot = printed.as_ref().map(|(k, _)| k * super::perceive::units_per_inch(&page)).filter(|u| u.is_finite() && *u > 0.0);
        let Some((per_foot, how)) = per_foot.zip(printed.map(|(_, how)| how)) else {
            lines.push(format!("{number} (photometric plan): no scale note to read it at its printed scale: its pole light labels are not used"));
            continue;
        };
        let factor = upf / per_foot;
        if !(factor.is_finite() && factor > 1.0 && factor <= MAX_PAGE_FACTOR) {
            continue;
        }
        let m = cadaddy_geom::Mat3::scale(factor, factor);
        for h in page.model.handles() {
            let _ = page.modify_entity(h, |e| e.kind.transform(&m));
        }
        let b = page.extents(&cadaddy_doc::Space::Model);
        if b.is_empty() {
            continue;
        }
        let area = [b.min.x, b.min.y, b.max.x, b.max.y];
        let imported = SheetScale { sheet: number.clone(), kind: String::new(), scale: factor, source: how, plan_scale: None, paper: None };
        let (mut read, fit) = sitework::read_laid(&number, &page, area, lum_types, sp, slab, Some(&imported), site_refs);
        // Its pole lights where its labels mark their heads.
        read.lights = pole_lights_drawn(&page, &number, area, &labels, upf);
        read.equipment.clear();
        read.tags.clear();
        read.notes.clear();
        read.segs.clear();
        if !fit.fitted() {
            lines.push(format!("{number} (photometric plan): not laid on the building ({}): its pole light labels are not used", fit.why));
            continue;
        }
        if read.lights.is_empty() {
            lines.push(format!("{number} (photometric plan, {}): no pole light its table labels is drawn on it", fit.method));
            continue;
        }
        lines.push(format!("{number} (photometric plan, {}; {}): {} pole light(s) labelled", fit.method, fit.why, read.lights.len()));
        out.push((number, read, fit));
    }
    out
}

pub(crate) fn site_work_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) -> crate::Result<()> {
    use super::sitework;
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let Some(slab) = super::ugplan::slab_level(&sp) else { return Ok(()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let rules = sitework::rules();
    // The luminaire types the set's fixture schedule lists (a number alone is no type), and the
    // labels its luminaire tables give its site pole lights (`SA 2@180`, Q6787).
    let mut lum_types: BTreeSet<String> = sp
        .mep
        .fixture_schedule
        .iter()
        .map(|f| f.tag.clone())
        .chain(job.luminaire_types.iter().cloned())
        .map(|t| super::lightsched::type_of(&t))
        .filter(|t| !t.is_empty() && t.len() <= 8 && t.chars().any(|c| c.is_ascii_alphabetic()))
        .collect();
    lum_types.extend(sp.mep.pole_lights.iter().map(|p| p.label.clone()).filter(|l| !l.is_empty()));
    // The site sheets: a trade's by its number or title; when the set has none, a site sheet its
    // content makes a trade's.
    let refs = job_sheet_refs(job);
    // A job classified before site work (a checkpoint's): its trade site plans by their number
    // and title, as the import marks them now.
    let classified: Vec<Value> = job.sheets.as_ref().and_then(|v| v.get("sheets")).and_then(Value::as_array).cloned().unwrap_or_default();
    let title_of = |n: &str| {
        classified
            .iter()
            .find(|c| c.get("number").and_then(Value::as_str).is_some_and(|x| x.split('/').next().unwrap_or(x).trim().eq_ignore_ascii_case(n)))
            .and_then(|c| c.get("title").and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    };
    // An existing-conditions or demolition site plan (its sheet's or view's title) draws what is
    // there already: no new site work is read off it (Q6710).
    let existing_plan =
        |r: &SheetRegion| sitework::existing_sheet(&title_of(&r.number)) || r.view.as_ref().is_some_and(|v| sitework::existing_sheet(&v.title));
    let mut existing_plans: Vec<String> = Vec::new();
    for r in job.sheet_regions.iter_mut() {
        if r.not_built == "site/civil" && sitework::trade_site_sheet(&r.discipline, &title_of(&r.number)) && !existing_plan(r) {
            r.not_built = sitework::SITE_WORK.to_string();
            r.level = sitework::SITE_LEVEL.to_string();
        }
    }
    let mut picked: Vec<usize> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (i, r) in job.sheet_regions.iter().enumerate() {
        if matches!(r.not_built.as_str(), sitework::SITE_WORK | "site/civil") && existing_plan(r) {
            if !existing_plans.contains(&r.number) {
                existing_plans.push(r.number.clone());
            }
            continue;
        }
        if r.not_built == sitework::SITE_WORK && seen.insert(r.number.to_ascii_uppercase()) {
            picked.push(i);
        }
    }
    let mut promoted: Vec<String> = Vec::new();
    if picked.is_empty() {
        let d = s.doc()?;
        for (i, r) in job.sheet_regions.iter().enumerate() {
            if r.not_built != "site/civil"
                || seen.contains(&r.number.to_ascii_uppercase())
                || picked.len() >= rules.max_sheets.max(1)
                || existing_plan(r)
            {
                continue;
            }
            let Some(sh) = refs.get(i) else { continue };
            let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            let area = r.area.unwrap_or(r.rect);
            let texts: Vec<cadaddy_mepfix::sheet_facts::TextItem> = cadaddy_mepfix::sheet_facts::texts_with_tags(&page)
                .into_iter()
                .filter(|t| {
                    t.at.x >= area[0].min(area[2])
                        && t.at.x <= area[0].max(area[2])
                        && t.at.y >= area[1].min(area[3])
                        && t.at.y <= area[1].max(area[3])
                })
                .collect();
            if let Some(why) = sitework::trade_content(&texts, &lum_types) {
                seen.insert(r.number.to_ascii_uppercase());
                picked.push(i);
                promoted.push(format!("{}: {why}", r.number));
            }
        }
        for i in &picked {
            if let Some(r) = job.sheet_regions.get_mut(*i) {
                r.not_built = sitework::SITE_WORK.to_string();
                r.level = sitework::SITE_LEVEL.to_string();
            }
        }
    }
    // What an earlier pass built goes (the spec's and the model's).
    let forgot = sitework::forget(&mut sp);
    {
        let d = s.doc_mut()?;
        let stale: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).is_some() && cadaddy_doc::props::read(&e.common.xdata).get(sitework::MARK).is_some())
            .map(|e| e.handle)
            .collect();
        for h in stale {
            d.model.remove(h);
        }
    }
    // The civil sheets, each read once and laid on the slab level by the building it draws: their
    // site lines (mains, property lines, curbs) lay the trades' site plans (Q6785), and their
    // services are built below (Q6597).
    let texts_in = |page: &cadaddy_doc::Drawing, area: [f64; 4]| -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
        cadaddy_mepfix::sheet_facts::texts_with_tags(page)
            .into_iter()
            .filter(|t| {
                t.at.x >= area[0].min(area[2]) && t.at.x <= area[0].max(area[2]) && t.at.y >= area[1].min(area[3]) && t.at.y <= area[1].max(area[3])
            })
            .collect()
    };
    type CivilRead = (sitework::SiteRead, Vec<cadaddy_mepfix::sheet_facts::TextItem>, sitework::Fit);
    let mut civil_read: BTreeMap<usize, CivilRead> = BTreeMap::new();
    let mut civil_lines: Vec<String> = Vec::new();
    let mut site_refs: Vec<super::sitereg::SiteRef> = Vec::new();
    site_civil_read(s, job, &mut sp, &texts_in, &mut civil_lines, &mut civil_read, &lum_types, &picked, &refs, &mut site_refs, &slab, upf)?;
    let mut seq = sitework::Seq::default();
    let mut all = sitework::Built::default();
    let mut lines: Vec<String> = Vec::new();
    let mut unfitted: Vec<String> = Vec::new();
    let mut stale_outlines: Vec<(String, sitework::Fit)> = Vec::new();
    let mut reads: Vec<(String, sitework::SiteRead, sitework::Fit)> = Vec::new();
    let pole_labels: BTreeMap<String, usize> =
        sp.mep.pole_lights.iter().filter(|p| !p.label.is_empty()).map(|p| (p.label.clone(), usize::try_from(p.heads).unwrap_or(1))).collect();
    let pole_sources: BTreeSet<String> =
        sp.mep.pole_lights.iter().filter_map(|p| p.source.split_whitespace().next()).map(|n| n.trim().to_ascii_uppercase()).collect();
    site_sheets_read(
        s,
        job,
        &mut sp,
        &texts_in,
        &title_of,
        &mut lines,
        &lum_types,
        &picked,
        &pole_labels,
        &pole_sources,
        &mut reads,
        &refs,
        rules,
        &site_refs,
        &slab,
    )?;
    // A sheet that is a photometric plan whole beside another sheet's site plan: laid onto that
    // site plan by the poles both draw, its poles that site plan's (fix-site-poles-followup).
    let mut merged: BTreeSet<usize> = BTreeSet::new();
    for j in 0..reads.len() {
        let Some((number, photo, _)) = reads.get(j).filter(|(_, x, _)| x.photometric_view).map(|(n, x, f)| (n.clone(), x.clone(), f.clone())) else {
            continue;
        };
        let Some(i) = reads.iter().position(|(n, x, _)| !x.photometric_view && !n.eq_ignore_ascii_case(&number)) else { continue };
        let Some((site_number, site_read, _)) = reads.get_mut(i) else { continue };
        if let Some((shift, matched, added)) = sitework::merge_view(site_read, &photo, &number) {
            lines.push(format!(
                "{number} (photometric plan): laid on {site_number}'s site plan by the poles both draw (moved {:.0} ft, {:.0} ft): {matched} pole(s) the same, {added} only it draws added ({})",
                shift[0] / site_read.upf.max(1e-9),
                shift[1] / site_read.upf.max(1e-9),
                rules.views_source
            ));
            merged.insert(j);
        }
    }
    let reads: Vec<(String, sitework::SiteRead, sitework::Fit)> =
        reads.into_iter().enumerate().filter(|(j, _)| !merged.contains(j)).map(|(_, x)| x).collect();
    // The photometric plans of the site (Q6787): the sheet of a luminaire table labelling its
    // pole lights, read for where it labels them. A site plan's pole there is that pole light (its
    // type, heads and heights); one no site plan draws is built where the photometric plan puts it.
    let site_numbers: BTreeSet<String> = reads.iter().map(|(n, ..)| n.to_ascii_uppercase()).collect();
    let photometric = photometric_site_reads(job, &sp, &slab, &lum_types, &site_numbers, &site_refs, &mut lines);
    let mut spots: Vec<([f64; 2], String, String)> = Vec::new();
    for (number, read, fit) in &photometric {
        seq.photometric.insert(number.clone());
        for l in read.lights.iter().filter(|l| !l.existing && !l.mark.is_empty()).take(sitework::MAX_ITEMS) {
            spots.push((fit.to_model(l.at), l.mark.clone(), number.clone()));
        }
    }
    seq.assigned = sitework::assign_labels(&sp, &reads, &spots);
    seq.claimed = seq.assigned.values().filter_map(|(.., si)| spots.get(*si).map(|x| x.0)).collect();
    site_built(&mut sp, &mut all, &mut lines, &photometric, &reads, &mut seq, &slab, &mut stale_outlines, &mut unfitted, upf)?;
    // The site loads the panel schedules name that no site plan carries: each out of its panel to
    // the site, proposed (Q6348: generated where the documents draw no route; where the load
    // stands is still asked).
    let carried: BTreeSet<String> = all.circuits.keys().map(|k| k.to_ascii_uppercase()).collect();
    let loads = sitework::site_loads(&sp, &carried);
    let (load_runs, load_lines) = sitework::proposed_site_loads(&sp, &slab, &loads);
    all.runs.extend(load_runs);
    // Each buried circuit's conductors and raceway by them, its tag in the spec (Q6348).
    let minimum = super::ugcircuit::spec_minimum(s.doc()?);
    let sized = super::ugcircuit::assign(&mut sp, &mut all.runs, minimum);
    // Into the spec.
    let new_tags: BTreeSet<String> =
        all.equipment.iter().map(|e| e.tag.to_ascii_uppercase()).chain(all.moved.iter().map(|m| m.0.to_ascii_uppercase())).collect();
    for (tag, lo, hi, why) in &all.moved {
        if let Some(e) = sp.mep.equipment.iter_mut().find(|e| e.tag.eq_ignore_ascii_case(tag)) {
            let was = e.sources.get("position").cloned().unwrap_or_default();
            e.min = *lo;
            e.max = *hi;
            e.sources.insert("position".into(), format!("drawn: {why}"));
            e.sources.insert("status".into(), "drawn".into());
            e.properties.insert("PLACEMENT".into(), format!("drawn: {why}"));
            if !was.is_empty() {
                e.properties.insert("RULE PLACEMENT".into(), was);
            }
        }
    }
    sp.tags.extend(all.tags.iter().cloned());
    sp.mep.equipment.extend(all.equipment.iter().cloned());
    sp.concrete.elements.extend(all.concrete.iter().cloned());
    sp.concrete.pads.extend(all.pads.iter().cloned());
    if !all.runs.is_empty() && !sp.mep.systems.iter().any(|y| y.name.eq_ignore_ascii_case(super::ugplan::E_UG)) {
        sp.mep.systems.push(cadaddy_walk3d::MepSystem {
            name: super::ugplan::E_UG.into(),
            layer: super::ugplan::E_UG.into(),
            kind: cadaddy_walk3d::MepKind::Conduit,
            size_in: [1.0, 0.0],
            bottom_ft: -2.0,
            show: true,
            duct_type: None,
            color_index: 1,
        });
    }
    // The site loads the panel schedules name that no site plan carries: the breakers' review
    // item for each row asks where it is (its feed runs underground once it is located).
    let asked: Vec<String> = loads.iter().take(MAX_SITE_RFIS).map(|l| format!("{}-{} {}", l.panel, l.number, l.description)).collect();
    // A site plan whose building outline is an older footprint than the building's (its site
    // lines agree with the civil sheets, its outline doesn't with the walls): asked, the site's
    // placement kept (Q6785).
    let stale_asked = stale_outline_rfis(&mut sp, &slab, &stale_outlines, upf);
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    // Built: the luminaires, then the concrete and the gear and runs, moved as the build moved
    // the slab level to stack it; each element marked as site work. Only this step's own
    // devices (Q6439): the building's were corrected on the model just before (lights at their
    // RCP spots, boxes at their ceilings, keynotes' boxes raised), not in the spec, and a whole
    // rebuild would put them back where the plans read them while the report kept the moves.
    if !all.tags.is_empty() || forgot > 0 {
        let mine = |t: &cadaddy_walk3d::tags::ElementTag| t.fields.contains_key(sitework::MARK);
        super::propfill::rebuild_devices_where(s, "bim_build", Some(&mine))?;
    }
    let before: BTreeSet<cadaddy_doc::Handle> = s.doc()?.model.handles().into_iter().collect();
    site_tags_into_spec(s, &mut sp, &all, &new_tags, &slab)?;
    // The civil utility plans' services into the building (Q6597): each site/civil sheet that
    // labels a water, fire, sewer or gas service, laid on the slab level by the building it
    // draws; the services carried to the wall, joined to the building's entries and split at the
    // point of connection. The sheet labelling the most first: a line two sheets draw is built once.
    let mut civil_runs: Vec<cadaddy_walk3d::MepRun> = Vec::new();
    let mut civil_findings: Vec<String> = Vec::new();
    let mut civil_feet: BTreeMap<String, f64> = BTreeMap::new();
    site_civil_built(job, &mut sp, &mut civil_feet, &mut civil_findings, &mut civil_lines, &civil_read, &mut civil_runs, &slab, upf)?;
    super::civilsvc::systems(&mut sp, &civil_runs);
    let mut runs = all.runs.clone();
    runs.extend(civil_runs.iter().cloned());
    if !runs.is_empty() || !new_tags.is_empty() {
        let _ = build_new_mep(s, sp, runs, &new_tags)?;
    }
    {
        let d = s.doc_mut()?;
        let fresh: Vec<cadaddy_doc::Handle> = d.model.handles().into_iter().filter(|h| !before.contains(h)).collect();
        for h in fresh {
            let _ = d.modify_entity(h, |e| {
                let mut store = cadaddy_doc::props::read(&e.common.xdata);
                store.set(sitework::MARK, cadaddy_doc::props::Prop::new("site plan", cadaddy_doc::props::Source::computed()));
                e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &store).into();
            });
        }
    }
    s.touch();
    site_findings(
        &lines,
        &promoted,
        &unfitted,
        job,
        &all,
        &asked,
        &stale_asked,
        &civil_lines,
        &civil_findings,
        result,
        &existing_plans,
        &load_lines,
        &sized,
        rules,
        &civil_runs,
        &civil_feet,
    )?;
    Ok(())
}

/// The site work's lines, findings (unfitted sheets, the built objects', the stale outlines', the civil runs') and its result (a step of [`site_work_step`]).
pub(super) fn site_findings(
    lines: &[String],
    promoted: &[String],
    unfitted: &[String],
    job: &mut GuidedJob,
    all: &crate::cmd::sitework::Built,
    asked: &[String],
    stale_asked: &[String],
    civil_lines: &[String],
    civil_findings: &[String],
    result: &mut Value,
    existing_plans: &[String],
    load_lines: &[String],
    sized: &[Value],
    rules: &crate::cmd::sitework::Rules,
    civil_runs: &[cadaddy_walk3d::MepRun],
    civil_feet: &BTreeMap<String, f64>,
) -> Result<()> {
    // Said: what was built, how each sheet was placed, what is asked.
    for l in lines {
        progress_line(&format!("  site work: {l}"));
    }
    if !promoted.is_empty() {
        progress_line(&format!("  site work: site sheets that are a trade's by their content: {}", promoted.join("; ")));
    }
    if !unfitted.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} site plan(s) not laid on the building by its outline", unfitted.len()),
            &unfitted.join("; "),
            3,
            vec!["Check where the site work stands against the building; give the site plan's scale or the building's outline".into()],
            None,
            false,
        );
    }
    if !all.findings.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("Site work: {} item(s) to check", all.findings.len()),
            &all.findings.iter().take(20).cloned().collect::<Vec<_>>().join("; "),
            2,
            vec!["review.list {}".into()],
            None,
            false,
        );
    }
    if !asked.is_empty() {
        progress_line(&format!("  site work: site loads no site plan carries (the breakers' review asks where each is): {}", asked.join("; ")));
    }
    if !stale_asked.is_empty() {
        progress_line(&format!("  site work: site plans laid by their site, their building outlines stale (asked): {}", stale_asked.join("; ")));
        job.add_finding(
            StageName::BimBuild,
            &format!("{} site plan(s) print an older building outline", stale_asked.len()),
            &stale_asked.join("; "),
            2,
            vec!["review.list {}".into()],
            None,
            false,
        );
    }
    for l in civil_lines {
        progress_line(&format!("  site services: {l}"));
    }
    if !civil_findings.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!("Site services: {} item(s) to check", civil_findings.len()),
            &civil_findings.iter().take(20).cloned().collect::<Vec<_>>().join("; "),
            2,
            vec!["review.list {}".into()],
            None,
            false,
        );
    }
    result["site_work"] = json!({
        "sheets": lines,
        "promoted": promoted,
        "unfitted": unfitted,
        "luminaires": all.tags.len(),
        "poles": all.equipment.iter().filter(|e| e.kind == "pole").count(),
        "existing_plans": existing_plans,
        "existing_left_out": all.existing,
        "on_building_by_mount": all.lights_mounted_on_building,
        "equipment": all.equipment.iter().filter(|e| e.kind != "pole").count(),
        "moved": all.moved.iter().map(|m| m.0.clone()).collect::<Vec<_>>(),
        "runs": all.runs.iter().filter(|r| r.points.len() >= 2).count(),
        "stub_ups": all.runs.iter().filter(|r| r.top_ft.is_some()).count(),
        "circuits": all.circuits,
        "site_loads_asked": asked,
        "stale_outlines": stale_asked,
        "site_loads_proposed": load_lines,
        "buried_circuits": sized,
        "findings": all.findings,
        "basis": [rules.trade_source.clone(), rules.register.source.clone(), rules.line_source.clone()],
        "civil_services": {
            "sheets": civil_lines,
            "runs": civil_runs.len(),
            "feet": civil_feet,
            "findings": civil_findings,
            "basis": [super::civilsvc::rules().line_source.clone(), super::civilsvc::rules().scope_source.clone()],
        },
    });
    Ok(())
}

/// The civil sheets read for the site's utilities, each fitted onto the site plan (a step of
/// [`site_work_step`]).
pub(super) fn site_civil_read(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    texts_in: &dyn Fn(&cadaddy_doc::Drawing, [f64; 4]) -> Vec<cadaddy_mepfix::sheet_facts::TextItem>,
    civil_lines: &mut Vec<String>,
    civil_read: &mut BTreeMap<usize, (super::sitework::SiteRead, Vec<cadaddy_mepfix::sheet_facts::TextItem>, super::sitework::Fit)>,
    lum_types: &BTreeSet<String>,
    picked: &[usize],
    refs: &[super::printmep::SheetRef],
    site_refs: &mut Vec<super::sitereg::SiteRef>,
    slab: &str,
    upf: f64,
) -> Result<()> {
    {
        let d = s.doc()?;
        let mut civil_seen: BTreeSet<String> = BTreeSet::new();
        for (i, r) in job.sheet_regions.iter().enumerate() {
            if r.not_built != "site/civil" || picked.contains(&i) || !civil_seen.insert(r.number.to_ascii_uppercase()) {
                continue;
            }
            if civil_read.len() >= MAX_CIVIL_SHEETS_READ {
                break;
            }
            let Some(sh) = refs.get(i) else { continue };
            let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            let area = r.area.unwrap_or(r.rect);
            let texts = texts_in(&page, area);
            // Read whole only when a trade's site plan may be laid by it, or it labels services.
            let services = super::civilsvc::is_utility_plan(&texts);
            if picked.is_empty() && services == 0 {
                civil_lines.push(format!("{}: {services} service label(s)", r.number));
                continue;
            }
            let sheet_real = job
                .sheet_scales
                .iter()
                .find(|x| x.sheet.split('/').next().unwrap_or(&x.sheet).trim().eq_ignore_ascii_case(&r.number))
                .is_some_and(|x| x.scale > 1.0);
            let read = sitework::read(&r.number, &page, area, lum_types, upf);
            let fit = sitework::register(&read, sp, slab, sheet_real);
            // A building outline drawn in pieces (no closed line its size): by its linework.
            let fit = if fit.fitted() { fit } else { super::civilsvc::register_by_linework(&read, &texts, sp, slab, sheet_real).unwrap_or(fit) };
            if site_refs.len() < super::sitereg::rules().max_ref_sheets.max(1)
                && let Some(x) = super::sitereg::site_ref(&read, &fit, sp, slab)
            {
                site_refs.push(x);
            }
            civil_read.insert(i, (read, texts, fit));
        }
    }
    Ok(())
}

/// Each site sheet's poles, luminaires and runs read and fitted, with their labels and sources (a
/// step of [`site_work_step`]).
pub(super) fn site_sheets_read(
    s: &mut Session,
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    texts_in: &dyn Fn(&cadaddy_doc::Drawing, [f64; 4]) -> Vec<cadaddy_mepfix::sheet_facts::TextItem>,
    title_of: &dyn Fn(&str) -> String,
    lines: &mut Vec<String>,
    lum_types: &BTreeSet<String>,
    picked: &[usize],
    pole_labels: &BTreeMap<String, usize>,
    pole_sources: &BTreeSet<String>,
    reads: &mut Vec<(String, super::sitework::SiteRead, super::sitework::Fit)>,
    refs: &[super::printmep::SheetRef],
    rules: &super::sitework::Rules,
    site_refs: &[super::sitereg::SiteRef],
    slab: &str,
) -> Result<()> {
    {
        let d = s.doc()?;
        for i in picked.iter().take(rules.max_sheets.max(1)) {
            let (Some(r), Some(sh)) = (job.sheet_regions.get(*i), refs.get(*i)) else { continue };
            let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            let area = r.area.unwrap_or(r.rect);
            let imported = job.sheet_scales.iter().find(|x| x.sheet.split('/').next().unwrap_or(&x.sheet).trim().eq_ignore_ascii_case(&r.number));
            // A sheet printing its site plan beside its photometric plan: each view read and laid
            // by itself, the site plan first (fix-site-poles-followup); else the sheet whole.
            let views = sitework::site_views(&page, area, lum_types);
            // A sheet that is a photometric plan whole (its title, or its views' titles all name
            // one): laid on another sheet's site plan below.
            let sheet_photometric = sitework::photometric_title(&title_of(&r.number)) || {
                let texts = texts_in(&page, area);
                let titled: Vec<String> =
                    cadaddy_mepfix::sheet_facts::view_titles(&page, &texts).into_iter().filter(|v| v.region.is_some()).map(|v| v.title).collect();
                !titled.is_empty() && titled.iter().all(|t| sitework::photometric_title(t))
            };
            let areas: Vec<([f64; 4], bool)> = if views.is_empty() { vec![(area, sheet_photometric)] } else { views };
            let first = reads.len();
            let has_site_view = areas.iter().any(|(_, p)| !*p);
            for (view_area, photometric_view) in areas {
                let (mut read, fit) = sitework::read_laid(&r.number, &page, view_area, lum_types, sp, slab, imported, site_refs);
                read.photometric_view = photometric_view;
                // A photometric plan beside the site plan: laid onto the site plan's view by the
                // poles both draw, its poles that site plan's (else laid by itself below).
                if photometric_view
                    && has_site_view
                    && let Some((_, site_read, _)) = reads.get_mut(first)
                    && let Some((shift, matched, added)) = sitework::merge_view(site_read, &read, &format!("{} photometric view", r.number))
                {
                    lines.push(format!(
                        "{}: its photometric view laid on its site plan view by the poles both draw (moved {:.0} ft, {:.0} ft): {matched} pole(s) the same, {added} only it draws added ({})",
                        r.number,
                        shift[0] / read.upf.max(1e-9),
                        shift[1] / read.upf.max(1e-9),
                        rules.views_source
                    ));
                    continue;
                }
                // A site plan that is a luminaire table's photometric plan: its pole lights at the
                // heads its labels mark (Q6787).
                if pole_sources.contains(&r.number.split('/').next().unwrap_or(&r.number).trim().to_ascii_uppercase()) {
                    let drawn = pole_lights_drawn(&page, &r.number, view_area, pole_labels, read.upf);
                    if !drawn.is_empty() {
                        read.lights.retain(|l| !pole_labels.contains_key(&l.mark));
                        read.lights.extend(drawn);
                    }
                }
                reads.push((r.number.clone(), read, fit));
            }
            // A type whose tags on this sheet print one mounting height (`S1 @ 25'`) has it on the
            // tags that print none (the site plan's beside the photometric plan's).
            let mut heights: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
            for (_, read, _) in reads.iter().skip(first) {
                for l in read.lights.iter().filter(|l| !l.mark.is_empty()) {
                    if let Some(m) = l.mount_ft {
                        heights.entry(l.mark.clone()).or_default().insert((m * 12.0).round() as i64);
                    }
                }
            }
            for (_, read, _) in reads.iter_mut().skip(first) {
                for l in read.lights.iter_mut().filter(|l| l.mount_ft.is_none()) {
                    if let Some([inches]) = heights.get(&l.mark).map(|s| s.iter().copied().collect::<Vec<_>>()).as_deref() {
                        l.mount_ft = Some(*inches as f64 / 12.0);
                        l.mount_from = Some(format!("{}'s tags of type {}", r.number, l.mark));
                    }
                }
            }
        }
    }
    Ok(())
}

/// The site reads built: poles, bases, luminaires, runs, the photometric copies and the stale
/// outlines (a step of [`site_work_step`]).
pub(super) fn site_built(
    sp: &mut cadaddy_walk3d::BuildingSpec,
    all: &mut super::sitework::Built,
    lines: &mut Vec<String>,
    photometric: &[(String, super::sitework::SiteRead, super::sitework::Fit)],
    reads: &[(String, super::sitework::SiteRead, super::sitework::Fit)],
    seq: &mut super::sitework::Seq,
    slab: &str,
    stale_outlines: &mut Vec<(String, super::sitework::Fit)>,
    unfitted: &mut Vec<String>,
    upf: f64,
) -> Result<()> {
    {
        for (number, read, fit) in reads.iter().chain(photometric.iter()) {
            let built = sitework::plan(sp, read, fit, slab, seq);
            if !fit.fitted() {
                unfitted.push(format!("{number}: {}", fit.why));
            }
            if fit.site.as_ref().is_some_and(|c| c.stale) {
                stale_outlines.push((number.clone(), fit.clone()));
            }
            let ug_ft: f64 = built
                .runs
                .iter()
                .filter(|x| x.points.len() >= 2)
                .map(|x| {
                    x.points
                        .windows(2)
                        .filter_map(|w| match w {
                            [a, b] => Some((a[0] - b[0]).hypot(a[1] - b[1])),
                            _ => None,
                        })
                        .sum::<f64>()
                })
                .sum::<f64>()
                / upf;
            lines.push(format!(
                "{} ({}): {} luminaire(s) ({} luminaire(s) and {} equipment on the building left to its plans, {} of the luminaires mounted on it), {} pole(s) and base(s) carrying {} head(s), {} existing left out, {} site equipment ({} moved to where it is drawn; {} box mark(s) read: {} box(es) built one per drawn symbol, {} at an outline no box symbol's size and {} with no symbol by them not built, {} in a legend or note), {} drawn run(s), {} called, {} inferred, {:.0} ft of buried conduit; circuits {:?}; sizes on the sheet {}",
                number,
                fit.method,
                built.tags.len(),
                built.lights_on_building,
                built.equipment_on_building,
                built.lights_mounted_on_building,
                built.poles,
                built.heads,
                built.existing,
                built.equipment.iter().filter(|e| e.kind != "pole").count() + built.moved.len(),
                built.moved.len(),
                read.boxes.read,
                read.boxes.built,
                read.boxes.refused,
                read.boxes.bare,
                read.boxes.legend,
                built.drawn_runs,
                built.called_runs,
                built.inferred_runs,
                ug_ft,
                built.circuits,
                read.feet
            ));
            all.tags.extend(built.tags);
            all.equipment.extend(built.equipment);
            all.moved.extend(built.moved);
            all.concrete.extend(built.concrete);
            all.pads.extend(built.pads);
            all.runs.extend(built.runs);
            for (k, v) in built.circuits {
                *all.circuits.entry(k).or_default() += v;
            }
            all.findings.extend(built.findings);
            all.existing += built.existing;
            all.lights_mounted_on_building += built.lights_mounted_on_building;
            all.heads += built.heads;
        }
    }
    Ok(())
}

/// The site's built objects into the spec by their tags (a step of [`site_work_step`]).
pub(super) fn site_tags_into_spec(
    s: &mut Session,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    all: &super::sitework::Built,
    new_tags: &BTreeSet<String>,
    slab: &str,
) -> Result<()> {
    {
        let d = s.doc_mut()?;
        // The moved gear and its pad come down from where the gear step built them.
        let old: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| {
                super::bimlook::made_tag(e, "tag").is_some_and(|t| {
                    let t = t.trim().to_ascii_uppercase();
                    all.moved.iter().any(|m| m.0.eq_ignore_ascii_case(&t) || format!("PAD-{}", m.0).eq_ignore_ascii_case(&t))
                })
            })
            .map(|e| e.handle)
            .collect();
        for h in old {
            d.model.remove(h);
        }
        let mut part =
            cadaddy_walk3d::BuildingSpec { units_per_foot: sp.units_per_foot, levels: sp.levels.clone(), ..cadaddy_walk3d::BuildingSpec::default() };
        part.mep.equipment = sp.mep.equipment.iter().filter(|e| new_tags.contains(&e.tag.to_ascii_uppercase())).cloned().collect();
        part.concrete.elements = all.concrete.clone();
        part.concrete.pads = sp.concrete.pads.iter().filter(|p| new_tags.contains(&p.equipment.trim().to_ascii_uppercase())).cloned().collect();
        let top = d.model.iter().map(|e| e.handle.0).max().unwrap_or(0);
        if !part.concrete.elements.is_empty() || !part.concrete.pads.is_empty() {
            let _ = super::concrete::build(d, &part);
        }
        let made: Vec<cadaddy_doc::Handle> = d.model.iter().filter(|e| e.handle.0 > top).map(|e| e.handle).collect();
        let off = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .find(|e| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(slab)))
            .map(|e| super::bspec::stacked_by(e))
            .unwrap_or(cadaddy_geom::Vec2::ZERO);
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            for h in made {
                let _ = d.modify_entity(h, |e| {
                    e.kind.transform(&m);
                    e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
                });
            }
        }
    }
    Ok(())
}

/// The civil utilities' runs built, their feet and findings (a step of [`site_work_step`]).
pub(super) fn site_civil_built(
    job: &mut GuidedJob,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    civil_feet: &mut BTreeMap<String, f64>,
    civil_findings: &mut Vec<String>,
    civil_lines: &mut Vec<String>,
    civil_read: &BTreeMap<usize, (super::sitework::SiteRead, Vec<cadaddy_mepfix::sheet_facts::TextItem>, super::sitework::Fit)>,
    civil_runs: &mut Vec<cadaddy_walk3d::MepRun>,
    slab: &str,
    upf: f64,
) -> Result<()> {
    {
        use super::civilsvc;
        let mut candidates: Vec<(usize, usize)> = Vec::new();
        for (i, (_, texts, _)) in civil_read {
            let Some(r) = job.sheet_regions.get(*i) else { continue };
            let n = civilsvc::is_utility_plan(texts);
            if n > 0 {
                candidates.push((n, *i));
            }
            civil_lines.push(format!("{}: {n} service label(s)", r.number));
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, i) in candidates.into_iter().take(civilsvc::rules().max_sheets.max(1)) {
            let (Some(r), Some((read, texts, fit))) = (job.sheet_regions.get(i), civil_read.get(&i)) else { continue };
            let built = civilsvc::runs(sp, read, texts, fit, slab);
            civil_lines.push(format!("{}: laid on {slab} by {} ({}); {} run(s)", r.number, fit.method, fit.why, built.runs.len()));
            // A line an earlier sheet built (the same service on two sheets) once.
            let earlier = civil_runs.len();
            for run in built.runs {
                if !civil_runs.iter().take(earlier).any(|x| civilsvc::same_service(x, &run, 2.0 * upf)) {
                    civil_runs.push(run);
                }
            }
            for (k, v) in built.feet {
                *civil_feet.entry(k).or_default() += v;
            }
            civil_lines.extend(built.lines);
            civil_findings.extend(built.findings);
        }
    }
    Ok(())
}

/// The buried runs outside the building laid to finished grade (Q6786): the site's grades read
/// off the civil and site sheets that print them (a grading plan's spot grades and contour
/// labels), each sheet laid on the model by its own fit, the printed finished floor their datum;
/// every buried run on the slab level re-laid at its cover below grade along the run, its stub-ups
/// carried down to it, and its model objects built again. No grade read: the runs stay as laid
/// from the floor, marked unsure, and the job says so.
pub(crate) fn grade_step(s: &mut Session, job: &mut GuidedJob, result: &mut Value) -> crate::Result<()> {
    use super::{civilsvc, sitegrade, sitework};
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let Some(slab) = super::ugplan::slab_level(&sp) else { return Ok(()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    // Nothing buried on the slab level: nothing to lay.
    let buried = |r: &cadaddy_walk3d::MepRun| {
        r.level.eq_ignore_ascii_case(&slab) && (r.system.eq_ignore_ascii_case(super::ugplan::E_UG) || civilsvc::is_service_system(&r.system))
    };
    // Nor a site pole to stand on grade (Q6787).
    let poles = sp.mep.equipment.iter().any(|e| e.kind == "pole" && e.level.eq_ignore_ascii_case(&slab) && super::utilityxfmr::is_site(e));
    if !sp.mep.runs.iter().any(buried) && !poles {
        return Ok(());
    }
    let refs = job_sheet_refs(job);
    let texts_in = |page: &cadaddy_doc::Drawing, area: [f64; 4]| -> Vec<cadaddy_mepfix::sheet_facts::TextItem> {
        cadaddy_mepfix::sheet_facts::texts_with_tags(page)
            .into_iter()
            .filter(|t| {
                t.at.x >= area[0].min(area[2]) && t.at.x <= area[0].max(area[2]) && t.at.y >= area[1].min(area[3]) && t.at.y <= area[1].max(area[3])
            })
            .collect()
    };
    // Each civil or site sheet: its finished floor, and on a grading sheet its grades laid on the
    // model.
    let mut lines: Vec<String> = Vec::new();
    let mut floors: Vec<(String, f64, String)> = Vec::new();
    let mut graded: Vec<(String, Vec<cadaddy_mepfix::sheet_facts::TextItem>, sitework::Fit, Option<(f64, String)>)> = Vec::new();
    {
        let d = s.doc()?;
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for (i, r) in job.sheet_regions.iter().enumerate() {
            if !matches!(r.not_built.as_str(), sitework::SITE_WORK | "site/civil") || !seen.insert(r.number.to_ascii_uppercase()) {
                continue;
            }
            // An existing-conditions plan's grades are not the finished ones.
            if r.view.as_ref().is_some_and(|v| sitework::existing_sheet(&v.title)) {
                continue;
            }
            let Some(sh) = refs.get(i) else { continue };
            let page = super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh.clone() });
            let area = r.area.unwrap_or(r.rect);
            let texts = texts_in(&page, area);
            if let Some((v, t)) = civilsvc::finished_floor(&texts, &[]) {
                floors.push((r.number.clone(), v, t));
            }
            let words = sitegrade::grading_words(&texts);
            if words.is_empty() {
                continue;
            }
            let sheet_real = job
                .sheet_scales
                .iter()
                .find(|x| x.sheet.split('/').next().unwrap_or(&x.sheet).trim().eq_ignore_ascii_case(&r.number))
                .is_some_and(|x| x.scale > 1.0);
            let read = sitework::read(&r.number, &page, area, &BTreeSet::new(), upf);
            let fit = sitework::register(&read, &sp, &slab, sheet_real);
            let fit = if fit.fitted() { fit } else { civilsvc::register_by_linework(&read, &texts, &sp, &slab, sheet_real).unwrap_or(fit) };
            if !(fit.fitted() || fit.method == "building linework") {
                lines.push(format!(
                    "{}: grading words ({}) but not laid on the building ({}): its grades not used",
                    r.number,
                    words.join(", "),
                    fit.why
                ));
                continue;
            }
            let ff = civilsvc::finished_floor(&texts, &fit.sheet_outline);
            // The grades are read once the datum is known (below).
            graded.push((r.number.clone(), texts, fit, ff));
        }
    }
    // The datum: the grading sheet's own finished floor (the one by its building), else another
    // site sheet's.
    let mut pts: Vec<[f64; 3]> = Vec::new();
    let mut used: Vec<String> = Vec::new();
    let mut datum_text = String::new();
    for (number, texts, fit, ff) in &graded {
        let Some((datum, dt)) = ff.clone().or_else(|| floors.first().map(|(n, v, t)| (*v, format!("{t} ({n})")))) else {
            lines.push(format!("{number}: grades printed but no finished floor on any site sheet to tie them to the building"));
            continue;
        };
        let got = sitegrade::read(texts, datum);
        if got.samples.len() < sitegrade::rules().min_samples.max(1) {
            lines.push(format!("{number}: {} grade(s) read: too few for a surface", got.samples.len()));
            continue;
        }
        let spots = got.samples.iter().filter(|x| x.kind == "spot").count();
        lines.push(format!(
            "{number} ({}): {} spot grade(s), {} contour label(s), datum {dt} = the floor of {slab}",
            fit.method,
            spots,
            got.samples.len() - spots
        ));
        for x in &got.samples {
            let p = fit.to_model(x.at);
            pts.push([p[0], p[1], x.elevation_ft - datum]);
        }
        used.push(number.clone());
        if datum_text.is_empty() {
            datum_text = format!("finished floor {dt}");
        }
    }
    let grade = (!pts.is_empty()).then(|| sitegrade::Grade::new(pts, upf, used.clone(), datum_text.clone()));
    // The runs re-laid in the spec, and their model objects built again.
    let done = sitegrade::regrade(&mut sp, &slab, grade.as_ref());
    // The site poles, their bases and heads on grade (Q6787).
    let poles = sitegrade::poles_on_grade(&mut sp, &slab, grade.as_ref());
    let changed: Vec<cadaddy_walk3d::MepRun> = done.changed.iter().filter_map(|i| sp.mep.runs.get(*i).cloned()).collect();
    let bases: BTreeSet<String> = changed.iter().map(super::mep::run_base).collect();
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    if !poles.moved.is_empty() {
        rebuild_site_poles(s, &sp, &slab, &poles.moved)?;
    }
    if !bases.is_empty() {
        let d = s.doc_mut()?;
        let of_run = |id: &str| bases.iter().any(|b| id.strip_prefix(b.as_str()).is_some_and(|rest| rest.starts_with('/') || rest.starts_with('#')));
        let old: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(&slab)))
            .filter(|e| super::bimlook::made_tag(e, key::MEPID).is_some_and(of_run))
            .map(|e| e.handle)
            .collect();
        for h in old {
            d.model.remove(h);
        }
        // Every run of the spec those objects were made for (two runs may share a name).
        let again: Vec<cadaddy_walk3d::MepRun> =
            sp.mep.runs.iter().filter(|r| r.level.eq_ignore_ascii_case(&slab) && bases.contains(&super::mep::run_base(r))).cloned().collect();
        let _ = build_runs(s, &sp, again, &BTreeSet::new())?;
    }
    for l in &lines {
        progress_line(&format!("  finished grade: {l}"));
    }
    progress_line(&format!(
        "  buried runs to finished grade: {} run(s) re-laid, {} stub-up(s) carried down; outside the building {} segment(s) short of cover before, {} after; above grade {} before, {} after",
        done.changed.len(),
        done.risers,
        done.before.short_segments,
        done.after.short_segments,
        done.before.above_segments,
        done.after.above_segments
    ));
    if !done.after.short.is_empty() {
        progress_line(&format!("  buried runs still short of cover: {}", Value::Array(done.after.short.clone())));
    }
    if poles.laid + poles.unsure > 0 {
        progress_line(&format!(
            "  site poles on finished grade: {} laid on the grade read ({} moved), {} with no grade near (on the floor of {slab}, unsure)",
            poles.laid,
            poles.moved.len(),
            poles.unsure
        ));
    }
    if grade.is_none() && done.unsure > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} buried run(s) outside the building at a depth from the floor, not finished grade", done.unsure),
            &format!(
                "No grading plan's grades (spot grades or contour labels with the finished floor) were read{}; their cover below finished grade is not known",
                if lines.is_empty() { String::new() } else { format!(": {}", lines.join("; ")) }
            ),
            2,
            vec!["Check the site's finished grade along the buried runs (the grading plan), or give it".into()],
            None,
            false,
        );
    } else if done.unsure > 0 {
        job.add_finding(
            StageName::BimBuild,
            &format!("{} buried run(s) partly outside the grades read: their depth there is unsure", done.unsure),
            &format!("Finished grade read from {}: no grade near part of each run", used.join(", ")),
            1,
            vec!["Check the finished grade along those runs".into()],
            None,
            false,
        );
    }
    let mut report = done.json();
    if let Some(o) = report.as_object_mut() {
        o.insert("sheets".into(), json!(lines));
        o.insert("grades".into(), json!(grade.as_ref().map_or(0, |g| g.pts.len())));
        o.insert("grades_left_out".into(), json!(grade.as_ref().map_or(0, |g| g.dropped)));
        o.insert("datum".into(), json!(datum_text));
        o.insert("basis".into(), json!([sitegrade::rules().source.clone(), sitegrade::rules().spot_source.clone()]));
        o.insert("poles".into(), json!({"laid": poles.laid, "moved": poles.moved.len(), "unsure": poles.unsure}));
    }
    result["finished_grade"] = report;
    s.touch();
    Ok(())
}

/// The site poles `tags` names (upper case) built again from `sp` after they were laid on
/// grade (Q6787): their heads (devices), their bases (concrete) and the poles, each moved as the
/// build moved the slab level to stack it and marked as site work.
pub(super) fn rebuild_site_poles(s: &mut Session, sp: &cadaddy_walk3d::BuildingSpec, slab: &str, tags: &BTreeSet<String>) -> crate::Result<()> {
    use super::sitework;
    let heads = |t: &cadaddy_walk3d::tags::ElementTag| {
        t.fields.contains_key(sitework::MARK) && t.fields.get("pole").is_some_and(|v| tags.contains(&v.value.trim().to_ascii_uppercase()))
    };
    super::propfill::rebuild_devices_where(s, "bim_build", Some(&heads))?;
    let bases: Vec<cadaddy_walk3d::ConcreteElement> =
        sp.concrete.elements.iter().filter(|c| c.kind == "pole_base" && tags.contains(&c.equipment.trim().to_ascii_uppercase())).cloned().collect();
    let ids: BTreeSet<String> = bases.iter().map(|c| c.id.trim().to_ascii_uppercase()).collect();
    let before: BTreeSet<cadaddy_doc::Handle> = s.doc()?.model.handles().into_iter().collect();
    {
        let d = s.doc_mut()?;
        let old: Vec<cadaddy_doc::Handle> = d
            .model
            .iter()
            .filter(|e| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(slab)))
            .filter(|e| super::wallgen::made_as(e).as_deref() != Some("device"))
            .filter(|e| {
                super::bimlook::made_tag(e, "tag").is_some_and(|t| {
                    let t = t.trim().to_ascii_uppercase();
                    tags.contains(&t) || ids.contains(&t)
                })
            })
            .map(|e| e.handle)
            .collect();
        for h in old {
            d.model.remove(h);
        }
        let off = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .find(|e| super::bspec::made_level(e).is_some_and(|l| l.eq_ignore_ascii_case(slab)))
            .map(|e| super::bspec::stacked_by(e))
            .unwrap_or(cadaddy_geom::Vec2::ZERO);
        let part = cadaddy_walk3d::BuildingSpec {
            units_per_foot: sp.units_per_foot,
            levels: sp.levels.clone(),
            concrete: cadaddy_walk3d::Concrete { elements: bases, ..cadaddy_walk3d::Concrete::default() },
            ..cadaddy_walk3d::BuildingSpec::default()
        };
        let top = d.model.iter().map(|e| e.handle.0).max().unwrap_or(0);
        if !part.concrete.elements.is_empty() {
            let _ = super::concrete::build(d, &part);
        }
        if off.len() > 1e-9 {
            let m = cadaddy_geom::Mat3::translate(off);
            let made: Vec<cadaddy_doc::Handle> = d.model.iter().filter(|e| e.handle.0 > top).map(|e| e.handle).collect();
            for h in made {
                let _ = d.modify_entity(h, |e| {
                    e.kind.transform(&m);
                    e.common.xdata = super::bspec::with_stacked(&e.common.xdata, off).into();
                });
            }
        }
    }
    let _ = build_runs(s, sp, Vec::new(), tags)?;
    let d = s.doc_mut()?;
    let fresh: Vec<cadaddy_doc::Handle> = d.model.handles().into_iter().filter(|h| !before.contains(h)).collect();
    for h in fresh {
        let _ = d.modify_entity(h, |e| {
            if super::wallgen::made_as(e).as_deref() == Some("device") {
                return;
            }
            let mut store = cadaddy_doc::props::read(&e.common.xdata);
            store.set(sitework::MARK, cadaddy_doc::props::Prop::new("site plan", cadaddy_doc::props::Source::computed()));
            e.common.xdata = cadaddy_doc::props::write(&e.common.xdata, &store).into();
        });
    }
    s.touch();
    Ok(())
}

/// The trades' plans of the site built as site work, as `E-001: built as site work: 2
/// luminaires, …` (the report's).
pub(super) fn site_work_sheets(s: &Session, job: &GuidedJob) -> Vec<String> {
    let mut numbers: Vec<&str> = Vec::new();
    for r in job.sheet_regions.iter().filter(|r| r.not_built == super::sitework::SITE_WORK) {
        if !numbers.iter().any(|n| n.eq_ignore_ascii_case(&r.number)) {
            numbers.push(&r.number);
        }
    }
    if numbers.is_empty() {
        return Vec::new();
    }
    let sp = super::bspec::current(s, "job.report").ok().map(|(sp, _)| sp).unwrap_or_default();
    numbers
        .iter()
        .take(MAX_QUESTIONS_PER_STAGE)
        .map(|n| {
            let of = |v: &str| {
                v.eq_ignore_ascii_case(n)
                    || v.starts_with(&format!("{n} "))
                    || v.eq_ignore_ascii_case(&format!("{}{n}", super::sitework::SOURCE_PREFIX))
            };
            let lights = sp
                .tags
                .iter()
                .filter(|t| t.fields.contains_key(super::sitework::MARK) && t.fields.get("sheet").is_some_and(|f| of(&f.value)))
                .count();
            let equipment = sp.mep.equipment.iter().filter(|e| e.sources.get(super::sitework::MARK).is_some_and(|v| of(v)));
            let (poles, other) = equipment.fold((0usize, 0usize), |a, e| if e.kind == "pole" { (a.0 + 1, a.1) } else { (a.0, a.1 + 1) });
            let runs = sp.mep.runs.iter().filter(|r| r.points.len() >= 2 && of(&r.source_sheet)).count();
            format!("{n}: built as site work: {lights} luminaire(s), {poles} pole(s), {other} site equipment, {runs} buried run(s)")
        })
        .collect()
}
