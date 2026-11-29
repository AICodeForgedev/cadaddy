//! BIM build: the underground step: the plumbing and underground pages, the under-slab proposals and the underground sheets.

use super::*;
use cadaddy_mepfix::key;

pub(super) fn underground_step(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    result: &mut Value,
) -> crate::Result<()> {
    use super::ugplan::{self, Callout};
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let Some(slab) = ugplan::slab_level(&sp) else { return Ok(()) };
    // (a) What the documents call for, and whether the set issues each trade's plan.
    // The slab level's reference plan: its registration's, else its architectural sheet (the
    // registrations are made later in the build).
    let slab_sheets: Vec<&cadaddy_walk3d::levels::SheetLink> =
        sp.sheets.iter().filter(|l| l.level.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(&slab))).collect();
    let reference = slab_sheets
        .iter()
        .find_map(|l| l.registration.as_ref().map(|r| r.reference.clone()))
        .or_else(|| slab_sheets.iter().find(|l| l.discipline.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("A"))).map(|l| l.number.clone()));
    let mut issued: BTreeMap<&str, String> = BTreeMap::new();
    let mut callouts: Vec<Callout> = Vec::new();
    // The level's plan's scale: its reference plan's view title (an architectural sheet).
    let mut scale: Option<String> = reference.as_deref().and_then(|rf| {
        let d = s.doc().ok()?;
        let want = cadaddy_mepfix::printlinks::norm_sheet(rf);
        let sh = job_sheet_refs(job)
            .into_iter()
            .find(|r| cadaddy_mepfix::printlinks::norm_sheet(r.number.split('/').next().unwrap_or_default()) == want)?;
        plan_scale(&cadaddy_mepfix::sheet_facts::texts(&super::printmep::sheet_drawing(d, &super::printmep::SheetRef { view: None, ..sh })))
    });
    let mut scale_from_reference = scale.is_some();
    let mut scale_sheet: Option<String> = if scale.is_some() { reference.clone() } else { None };
    let plumbing = s.doc().map(|d| discipline_pages(d, job, "P")).unwrap_or_default();
    underground_pages_read(
        pages,
        &plumbing,
        &mut issued,
        &mut callouts,
        &slab_sheets,
        &reference,
        &mut scale,
        &mut scale_from_reference,
        &mut scale_sheet,
    )?;
    // The documents route the slab level's branch homeruns below the slab (Q6348): kept with the
    // wiring methods, so every routing carries them under the floor.
    let homeruns_below = callouts
        .iter()
        .find(|c| c.trade == "E" && c.what == "branch_below" && c.said_buried)
        .map(|c| format!("{}: {}", c.cite(), c.text.trim().chars().take(160).collect::<String>()))
        .unwrap_or_default();
    let homeruns_changed = {
        let d = s.doc_mut()?;
        let mut m = super::conduitroute::Methods::stored(d);
        let changed = m.below_slab_homeruns != homeruns_below;
        if changed {
            m.below_slab_homeruns.clone_from(&homeruns_below);
            m.store(d);
        }
        changed
    };
    // A rerun: what this step built before goes.
    sp.mep.runs.retain(|r| !ugplan::made_here(r));
    // (c) The called work CADaddy can locate. A keynote's buried conduit is the keynotes step's.
    let keynote_built = |c: &Callout| {
        super::sitework::built_callout(&sp, c)
            || c.from == key::KEYNOTE
                && c.mark.as_ref().is_some_and(|m| {
                    let key = format!("{} keynote {m} ", c.sheet);
                    // Or a floor box's circuit took it on as its own buried raceway (its routing).
                    sp.mep.runs.iter().any(|r| {
                        (r.system == ugplan::E_UG && r.height_source.contains(&key))
                            || (r.system == super::conduitroute::BRANCH_SYSTEM && r.size_source.contains(&key))
                    })
                })
    };
    let rooms: Vec<ugplan::Room> = {
        let d = s.doc()?;
        let offsets: BTreeMap<cadaddy_doc::Handle, cadaddy_geom::Vec2> = d
            .model
            .iter()
            .filter(|e| super::wallgen::made_as(e).as_deref() == Some("room"))
            .map(|e| (e.handle, super::bspec::stacked_by(e)))
            .collect();
        super::bspec::room_elements(d)
            .into_iter()
            .take(20_000)
            .map(|r| {
                let off = offsets.get(&r.handle).copied().unwrap_or(cadaddy_geom::Vec2::ZERO);
                let name = match &r.number {
                    Some(n) => format!("{} {n}", r.name.to_ascii_uppercase()),
                    None => r.name.to_ascii_uppercase(),
                };
                // The names other trades give it, and its function's (Q6180).
                let tag = |k: &str| d.model.get(r.handle).and_then(|e| super::bspec::room_tag(e, k)).filter(|v| !v.is_empty()).map(str::to_string);
                let function = tag("function:");
                let aka = [tag("other_name:"), function.as_deref().and_then(super::traderooms::function_rule).map(|f| f.label.clone())]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("; ")
                    .to_ascii_uppercase();
                ugplan::Room { level: r.level.clone(), name, outline: r.outline.iter().map(|p| [p.x - off.x, p.y - off.y]).collect(), aka, function }
            })
            .collect()
    };
    let (mut called_runs, fates) = ugplan::place(&sp, &rooms, &callouts, &keynote_built);
    // The called site circuits' conductors and raceway by them (Q6348).
    let minimum = super::ugcircuit::spec_minimum(s.doc()?);
    let buried_circuits = super::ugcircuit::assign(&mut sp, &mut called_runs, minimum);
    let vent_below = callouts.iter().any(|c| c.trade == "P" && c.what == "vent");
    let bases = ugplan::stack_bases(&sp, vent_below);
    // (d) What else should be underground.
    let (framing, method) = {
        let d = s.doc()?;
        (ugplan::framing_above(d, &sp), ugplan::below_method(d))
    };
    let proposals = ugplan::weigh(&sp, framing.as_ref(), method.as_deref());
    let proposed_runs: Vec<cadaddy_walk3d::MepRun> = proposals.iter().flat_map(|p| ugplan::proposal_runs(&sp, p)).collect();
    let mut rfis = Vec::new();
    underground_proposals_built(&proposals, &mut rfis, &mut sp, &slab)?;
    // (c) Called work the model has nowhere to put (the room its note names isn't in the model):
    // asked, never guessed.
    let room_left = cadaddy_walk3d::rfi::MAX_RFIS.saturating_sub(sp.rfis.len());
    let mut unplaced: Vec<(String, String)> = Vec::new();
    for rfi in ugplan::unplaced_rfis(&sp, &callouts, &fates, MAX_UG_RFIS.min(room_left)) {
        unplaced.push((rfi.id.clone(), rfi.issue.clone()));
        match sp.rfis.iter_mut().find(|r| r.id == rfi.id) {
            Some(old) => {
                old.issue = rfi.issue;
                old.assumed = rfi.assumed;
            }
            None => sp.rfis.push(rfi),
        }
    }
    // (e) Into the model, below the slab at their depths, their systems' own.
    for r in called_runs.iter().chain(&bases).chain(&proposed_runs) {
        if !sp.mep.systems.iter().any(|y| y.name.eq_ignore_ascii_case(&r.system)) {
            let pipe = r.system.to_ascii_uppercase().starts_with(&format!("{}-", ugplan::P_UG));
            sp.mep.systems.push(cadaddy_walk3d::MepSystem {
                name: r.system.clone(),
                layer: r.system.clone(),
                kind: if pipe { cadaddy_walk3d::MepKind::Pipe } else { cadaddy_walk3d::MepKind::Conduit },
                size_in: [r.size_in[0], 0.0],
                bottom_ft: r.bottoms_ft.first().copied().unwrap_or(-1.5),
                show: true,
                duct_type: None,
                color_index: if pipe { 3 } else { 1 },
            });
        }
    }
    let new_runs: Vec<cadaddy_walk3d::MepRun> = called_runs.iter().chain(&bases).chain(&proposed_runs).cloned().collect();
    let n_called = called_runs.len();
    let n_bases = bases.len();
    let n_proposed_runs = proposed_runs.len();
    build_new_mep(s, sp, new_runs, &BTreeSet::new())?;
    // The homeruns routed again under the slab (or back overhead) where the documents' word on them
    // changed.
    let homeruns_rerouted = if homeruns_changed && s.doc().is_ok_and(|d| d.model.iter().any(|e| super::mepatoms::is_atom(e))) {
        match super::conduitroute::reroute(s) {
            Ok(_) => true,
            Err(e) => {
                result["underground_reroute_error"] = json!(e.to_string());
                false
            }
        }
    } else {
        false
    };
    // (b) Each trade with buried work and no plan of its own gets its generated sheet.
    let check = s.execute("ugsheets.check", &json!({}))?;
    // The required services the drawings don't show become RFIs (review items), not silent
    // errors; the proposed routes too close to another trade's buried line are coordination items
    // for those proposals (Q6653).
    let reviewed = s.execute("ugsheets.review", &json!({})).unwrap_or(Value::Null);
    let review_rfis: Vec<Value> = reviewed["rfis"].as_array().cloned().unwrap_or_default();
    let mut trades = serde_json::Map::new();
    let mut lines: Vec<String> = Vec::new();
    let mut built_sheets: Vec<String> = Vec::new();
    underground_sheets_read(&callouts, &check, &issued, &fates, &proposals, &slab, &scale, s, &mut built_sheets, &mut lines, &mut trades)?;
    if lines.is_empty() {
        return Ok(());
    }
    let under: Vec<&ugplan::Proposal> = proposals.iter().filter(|p| p.decision == "under_slab").collect();
    let n_cross =
        |sev: &str| check["findings"].as_array().map_or(0, |a| a.iter().filter(|f| f["check"] == "crossing" && f["severity"] == sev).count());
    lines.push(format!(
        "crossings with other trades' buried lines: {} too close (errors), {} proposed routes too close (coordination items with their routes), {} to pothole (warnings); {} new RFIs",
        n_cross("error"),
        n_cross("review"),
        n_cross("warning"),
        review_rfis.len()
    ));
    lines.push(format!(
        "proposed under the slab: {} of {} feeds weighed ({}); {} RFIs",
        under.len(),
        proposals.len(),
        under.iter().map(|p| p.subject.as_str()).take(12).collect::<Vec<_>>().join("; "),
        rfis.len()
    ));
    for line in &lines {
        let l = format!("  underground: {line}");
        report_progress(s, json!({"step": "underground"}), &l);
        s.echo(l);
    }
    for (id, ask) in &unplaced {
        let l = format!("  underground: not placed, asked ({id}): {ask}");
        report_progress(s, json!({"step": "underground"}), &l);
        s.echo(l);
    }
    if !unplaced.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &format!(
                "underground: {} called item(s) not placed, the model has nowhere to put them: {}",
                unplaced.len(),
                unplaced.iter().map(|(_, a)| a.as_str()).take(6).collect::<Vec<_>>().join(" | ")
            ),
            "the documents call for the work but the room or gear it goes to isn't in the model; CADaddy doesn't guess a place",
            2,
            unplaced.iter().map(|(id, _)| format!("Send {id} to the engineer, or add the missing room/gear to the model and rerun")).collect(),
            None,
            false,
        );
    }
    if !built_sheets.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            &lines.join(" | "),
            "work the documents call for under the slab or in the ground needs a plan before the pour; the set issues none for these trades",
            2,
            vec![format!("Have the engineer review the generated sheet(s) {} and answer the underground RFIs", built_sheets.join(", "))],
            None,
            false,
        );
    }
    result["underground"] = json!({
        "slab_level": slab,
        "trades": trades,
        "sheets": built_sheets,
        "called_runs": n_called,
        "buried_circuits": buried_circuits,
        "homeruns_below_slab": homeruns_below,
        "homeruns_rerouted": homeruns_rerouted,
        "by_kind": check["takeoff"]["E"]["by_kind"].clone(),
        "stack_bases": n_bases,
        "proposed_runs": n_proposed_runs,
        "proposals": proposals.iter().map(ugplan::Proposal::json).collect::<Vec<_>>(),
        "framing_above": framing.as_ref().map(|f| json!({key::KIND: f.kind, "item": f.item, "members": f.members, "source": f.source})),
        "below_slab_method": method,
        "scale": scale,
        "scale_sheet": scale_sheet,
        "rfis": rfis,
        "review_rfis": review_rfis,
        "coordination": reviewed["coordination"].as_array().map_or(0, Vec::len),
        "unplaced_rfis": unplaced.iter().map(|(id, ask)| json!({"id": id, "issue": ask})).collect::<Vec<_>>(),
        "sleeves": check["sleeves"].as_array().map_or(0, Vec::len),
        "findings": check["findings"].as_array().map(|a| a.iter().filter(|f| f["check"] == "bearing_plane" || f["check"] == "stub_undimensioned").cloned().collect::<Vec<_>>()),
    });
    // Kept with the drawing for `ugsheets.plan` (and Validate).
    if let Ok(b) = serde_json::to_vec(&result["underground"]) {
        s.doc_mut()?.embedded.insert(super::ugsheets::PLAN_FILE.into(), std::sync::Arc::new(b));
    }
    Ok(())
}

/// Each plumbing and underground page read for its under-slab runs, inverts and callouts (a step of [`underground_step`]).
pub(super) fn underground_pages_read(
    pages: &[(String, cadaddy_doc::Drawing)],
    plumbing: &[(String, cadaddy_doc::Drawing)],
    issued: &mut BTreeMap<&str, String>,
    callouts: &mut Vec<crate::cmd::ugplan::Callout>,
    slab_sheets: &[&cadaddy_walk3d::levels::SheetLink],
    reference: &Option<String>,
    scale: &mut Option<String>,
    scale_from_reference: &mut bool,
    scale_sheet: &mut Option<String>,
) -> Result<()> {
    for (number, sub) in pages.iter().chain(plumbing) {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        // A view title: short, taller than the sheet's usual text, naming buried work and a plan.
        let mut hs: Vec<f64> = texts.iter().map(|t| t.height).filter(|h| h.is_finite() && *h > 0.0).collect();
        hs.sort_by(f64::total_cmp);
        let usual = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
        for t in &texts {
            let up = t.value.to_ascii_uppercase();
            if t.height > usual * 1.2
                && up.len() <= 60
                && super::keynotes::buried(&up)
                && up.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w == "PLAN")
            {
                let trades: Vec<&str> = ugplan::plan_title_trade(number, &up).map_or_else(|| vec!["E", "P"], |t| vec![t]);
                for tr in trades {
                    issued.entry(tr).or_insert_with(|| number.clone());
                }
            }
        }
        for c in ugplan::callouts(number, &texts) {
            if callouts.len() < 400 && !callouts.iter().any(|o| o.text == c.text) {
                callouts.push(c);
            }
        }
        // The level's plan's scale: a sheet registered to the slab level (its reference first).
        let norm = cadaddy_mepfix::printlinks::norm_sheet(number);
        let on_slab = slab_sheets.iter().any(|l| cadaddy_mepfix::printlinks::norm_sheet(&l.number) == norm);
        let is_reference = reference.as_deref().is_some_and(|r| cadaddy_mepfix::printlinks::norm_sheet(r) == norm);
        if ((scale.is_none() && on_slab) || (is_reference && !*scale_from_reference))
            && let Some(sc) = plan_scale(&texts)
        {
            *scale = Some(sc);
            *scale_from_reference = is_reference;
            *scale_sheet = Some(number.clone());
        }
    }
    Ok(())
}

/// Each under-slab proposal built as a run of its system with its fittings (a step of [`underground_step`]).
pub(super) fn underground_proposals_built(
    proposals: &[crate::cmd::ugplan::Proposal],
    rfis: &mut Vec<String>,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    slab: &str,
) -> Result<()> {
    for p in proposals.iter().filter(|p| p.decision == "under_slab") {
        let issue = format!("Confirm underground routing for {}: {}.", p.subject, p.reasons.join("; "));
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in p.subject.bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-UG{:08x}", h as u32);
        if rfis.len() >= MAX_UG_RFIS || sp.rfis.len() >= cadaddy_walk3d::rfi::MAX_RFIS {
            break;
        }
        let at = sp
            .mep
            .equipment
            .iter()
            .find(|e| e.tag.eq_ignore_ascii_case(&p.from))
            .map_or([0.0, 0.0], |e| [(e.min[0] + e.max[0]) / 2.0, (e.min[1] + e.max[1]) / 2.0]);
        let kind = cadaddy_walk3d::RfiKind::PourHold;
        let rfi = cadaddy_walk3d::Rfi {
            id: id.clone(),
            kind: Some(kind),
            severity: kind.severity(),
            level: slab.to_string(),
            at,
            about: format!("underground routing: {}", p.subject),
            issue,
            assumed: format!("Shown dashed (proposed) on the generated underground sheet until answered; alternative: {}.", p.alternative),
            proposed: Some(format!("Route it under the slab ({} ft) as shown, stubbed up at each end", p.under_ft.round())),
            ..cadaddy_walk3d::Rfi::default()
        };
        match sp.rfis.iter_mut().find(|r| r.id == id) {
            Some(old) => {
                old.issue = rfi.issue;
                old.assumed = rfi.assumed;
            }
            None => sp.rfis.push(rfi),
        }
        rfis.push(id);
    }
    Ok(())
}

/// Each underground sheet the set holds read for its runs, structures and notes (a step of [`underground_step`]).
pub(super) fn underground_sheets_read(
    callouts: &[crate::cmd::ugplan::Callout],
    check: &Value,
    issued: &BTreeMap<&str, String>,
    fates: &[crate::cmd::ugplan::Fate],
    proposals: &[crate::cmd::ugplan::Proposal],
    slab: &str,
    scale: &Option<String>,
    s: &mut Session,
    built_sheets: &mut Vec<String>,
    lines: &mut Vec<String>,
    trades: &mut serde_json::Map<String, Value>,
) -> Result<()> {
    use super::ugplan::{self, Callout};
    for (trade, number, title) in UNDERGROUND_SHEETS {
        let mine: Vec<&Callout> = callouts.iter().filter(|c| c.trade == trade).collect();
        let take = &check["takeoff"][trade];
        let work = take["ft_called"].as_f64().unwrap_or(0.0) + take["ft_proposed"].as_f64().unwrap_or(0.0) + take["stub_ups"].as_f64().unwrap_or(0.0);
        if mine.is_empty() && work <= 0.0 {
            continue;
        }
        let plan = issued.get(trade).cloned();
        let placed: Vec<&ugplan::Fate> = fates.iter().filter(|f| callouts.get(f.callout).is_some_and(|c| c.trade == trade)).collect();
        let sources: Vec<Value> = mine
            .iter()
            .filter(|c| c.from != "legend")
            .map(|c| {
                let fate = fates.iter().zip(0..).find(|(f, _)| callouts.get(f.callout).is_some_and(|x| std::ptr::eq(x, *c))).map(|(f, _)| f);
                let status = fate.map_or_else(|| "listed".to_string(), |f| format!("{} - {}", f.status.replace('_', " "), f.how));
                json!({"sheet": c.cite(), "text": format!("{} [{}]", c.text, status.to_ascii_uppercase())})
            })
            .collect();
        let line_types: Vec<Value> = mine
            .iter()
            .filter(|c| c.from == "legend")
            .map(|c| json!({"sheet": c.sheet, "text": format!("{} {}", c.mark.clone().unwrap_or_default(), c.text)}))
            .collect();
        let alternatives: Vec<Value> = if trade == "E" {
            proposals
                .iter()
                .filter(|p| p.decision == "under_slab" && p.routed_over && !p.routed_under && p.path.len() >= 2)
                .map(|p| json!({"subject": p.subject, "points": p.path, "size_in": p.size_in, "conduits": p.conduits}))
                .collect()
        } else {
            Vec::new()
        };
        let mut sheet = Value::Null;
        if plan.is_none() {
            let mut params = json!({"trade": trade, "number": number, "title": title, key::LEVEL: slab, "sources": sources, "line_types": line_types, "alternatives": alternatives});
            if let Some(sc) = &scale {
                params["scale"] = json!(sc);
            }
            let built = s.execute("ugsheets.build", &params);
            let _ = s.execute("layout.set", &json!({"name": "Model"}));
            match built {
                Ok(b) => {
                    sheet = b["sheets"][0].clone();
                    built_sheets.push(number.to_string());
                }
                Err(e) => sheet = json!({"error": e.to_string()}),
            }
        }
        let n_placed = placed.iter().filter(|f| f.status != "not_placed").count();
        let line = format!(
            "{trade}: {} underground callouts, {}; {n_placed} placed, {} not placed; {} ft called, {} ft proposed, {} stub-ups, trench {} ft, {} sleeves",
            mine.len(),
            match &plan {
                Some(p) => format!("underground plan issued ({p})"),
                None => format!("no underground plan (generated {number})"),
            },
            placed.iter().filter(|f| f.status == "not_placed").count(),
            take["ft_called"].as_f64().unwrap_or(0.0).round(),
            take["ft_proposed"].as_f64().unwrap_or(0.0).round(),
            take["stub_ups"],
            take["trench_ft"].as_f64().unwrap_or(0.0).round(),
            take["sleeves"],
        );
        lines.push(line);
        trades.insert(
            trade.into(),
            json!({
                "callouts": mine.iter().map(|c| c.json()).collect::<Vec<_>>(),
                "plan_issued": plan,
                "sheet": sheet,
                "placed": placed.iter().map(|f| json!({"callout": callouts.get(f.callout).map(Callout::cite), "status": f.status, "runs": f.runs, "how": f.how})).collect::<Vec<_>>(),
                "takeoff": take,
            }),
        );
    }
    Ok(())
}
