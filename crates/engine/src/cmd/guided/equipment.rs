//! BIM build: the equipment step: its keynotes, its connection rows and loads onto their elements, the conflicts asked.

use super::*;
use cadaddy_mepfix::key;

/// The loads the one-line feeds (not panels) against their submittals ([`super::equipsub`]):
/// each one's data from its latest submittal's text, else an agent's reading (a job answer), else
/// a question; the checks' failures RFIs and findings; the data kept in `mep.equipment_electrical`.
pub(super) fn equipment_step(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    types: &[super::gearbuild::FeederType],
    panels: &[String],
    result: &mut Value,
) -> crate::Result<()> {
    let read = |f: &str| {
        crate::readfile::read(f).map_err(|e| e.to_string()).and_then(|b| super::spec_import::pdf_text(&b, f).map_err(|e| e.to_string())).ok()
    };
    equipment_step_reading(s, job, pages, types, panels, result, &read)
}

/// The plans' keynotes that say a unit brings its own disconnect (factory or unit mounted,
/// integral: rule `E-EQUIP-DISCONNECT`'s words), each onto the record of the unit whose tag its
/// marker stands by ([`super::equipdisc::keyed_units`]), on the electrical pages and the
/// mechanical ones, as the record's plan keynote. How many units took one.
pub(super) fn equipment_keynotes(s: &mut Session, job: &GuidedJob, pages: &[(String, cadaddy_doc::Drawing)]) -> crate::Result<usize> {
    use super::keynotes;
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(0) };
    let mut tags: Vec<String> = sp.mep.equipment.iter().map(|q| q.tag.trim().to_ascii_uppercase()).filter(|t| !t.is_empty()).collect();
    tags.sort();
    tags.dedup();
    if tags.is_empty() {
        return Ok(0);
    }
    let rule = super::equipdisc::Rule::read();
    let mech = discipline_pages(s.doc()?, job, "M");
    let mut keyed: Vec<(String, String)> = Vec::new();
    for (number, sub) in pages.iter().chain(mech.iter()).take(MAX_LEGEND_SHEETS * 4) {
        let texts = cadaddy_mepfix::sheet_facts::texts(sub);
        let lists = keynotes::lists(&texts);
        if !lists.iter().any(|l| l.notes.iter().any(|n| rule.says_integral(&n.text))) {
            continue;
        }
        let (segs, boxes, rounds) = keynote_marker_shapes(sub, &texts);
        let mut markers: Vec<(String, [f64; 2], f64)> = Vec::new();
        for (li, list) in lists.iter().enumerate() {
            if !list.notes.iter().any(|n| rule.says_integral(&n.text)) {
                continue;
            }
            for (num, at) in keynotes::owned_tags(&texts, &segs, &boxes, &rounds, &lists, li) {
                let Some(n) = list.notes.iter().find(|n| n.number == num && rule.says_integral(&n.text)) else { continue };
                let cite = format!("{number} keynote {num}: {}", n.text.chars().take(KEYNOTE_TEXT_CHARS).collect::<String>());
                markers.push((cite, at, 2.0 * KEYNOTE_REACH * list.number_h));
            }
        }
        for k in super::equipdisc::keyed_units(&texts, &markers, &tags) {
            if !keyed.contains(&k) {
                keyed.push(k);
            }
        }
    }
    let mut units: BTreeSet<String> = BTreeSet::new();
    for (tag, cite) in &keyed {
        for q in sp.mep.equipment.iter_mut().filter(|q| q.tag.trim().eq_ignore_ascii_case(tag)) {
            let v = q.properties.entry(super::equipdisc::PLAN_KEYNOTE.to_string()).or_default();
            if !v.contains(cite.as_str()) {
                if !v.is_empty() {
                    v.push_str(" | ");
                }
                v.push_str(cite);
            }
            units.insert(tag.clone());
        }
    }
    if !units.is_empty() {
        s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    }
    Ok(units.len())
}

/// [`equipment_step`] with the submittals' text read by `read` (a file's path → its text, or
/// none: unreadable).
pub(super) fn equipment_step_reading(
    s: &mut Session,
    job: &mut GuidedJob,
    pages: &[(String, cadaddy_doc::Drawing)],
    types: &[super::gearbuild::FeederType],
    panels: &[String],
    result: &mut Value,
    read: &dyn Fn(&str) -> Option<String>,
) -> crate::Result<()> {
    use super::equipsub;
    let type_tags: Vec<String> = types.iter().map(|t| t.tag.clone()).collect();
    let mut loads: Vec<equipsub::OnelineLoad> = Vec::new();
    for (_, d) in pages {
        for l in equipsub::oneline_loads(&cadaddy_mepfix::sheet_facts::texts(d), panels, &type_tags) {
            if !loads.iter().any(|x| x.tag.eq_ignore_ascii_case(&l.tag)) {
                loads.push(l);
            }
        }
    }
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let rule = super::coderules::rules().into_iter().find(|r| r.id == "E-EQUIP-ELEC").unwrap_or_default();
    // Every submittal PDF, in any folder under those given (revision folders: `Rev 1-1`).
    let mut files: Vec<String> = Vec::new();
    for root in &job.submittals {
        all_pdfs(std::path::Path::new(root.trim()), &mut files, 0);
    }
    // A load's submittals: those whose file name has its tag's letters (`LIFT-7` → `LIFT`: the
    // whole file is its), then those whose name has its kind's words (`EXHAUST FAN` for an
    // exhaust fan: a submittal of several units, only its own pages count). Latest revision first.
    let kind_words = |tag: &str| -> Vec<String> {
        let kind = sp.mep.equipment.iter().find(|q| q.tag.eq_ignore_ascii_case(tag)).map(|q| q.kind.to_ascii_lowercase()).unwrap_or_default();
        match rule.submittal_kind_words.get(&kind) {
            Some(w) => w.iter().map(|w| w.to_ascii_uppercase()).collect(),
            None => kind.split('_').filter(|w| w.len() >= 3).map(str::to_ascii_uppercase).collect(),
        }
    };
    let file_name = |f: &str| std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().to_ascii_uppercase()).unwrap_or_default();
    let candidates = |tag: &str| -> Vec<(String, bool)> {
        let st = equipsub::stem(tag);
        let words = kind_words(tag);
        let mut own: Vec<&String> = files.iter().filter(|f| st.as_ref().is_some_and(|st| file_name(f).contains(st.as_str()))).collect();
        let mut kind: Vec<&String> = files.iter().filter(|f| !own.contains(f) && words.iter().any(|w| file_name(f).contains(w.as_str()))).collect();
        own.sort_by(|a, b| equipsub::revision(b).cmp(&equipsub::revision(a)).then(a.cmp(b)));
        kind.sort_by(|a, b| equipsub::revision(b).cmp(&equipsub::revision(a)).then(a.cmp(b)));
        own.into_iter().map(|f| (f.clone(), true)).chain(kind.into_iter().map(|f| (f.clone(), false))).take(MAX_GEAR_SUBMITTALS).collect()
    };
    // And the equipment a panel schedule feeds by tag (`UNIT PTAC-7` on 20A/2P, #12, `EF-9`
    // on 20A/1P) that has a submittal: its breaker the drawings' protection, its branch wire the
    // conductors, its panel and circuit.
    let mut branch_wire: BTreeMap<String, String> = BTreeMap::new();
    let mut branch_row: BTreeMap<String, (String, String)> = BTreeMap::new();
    // The one-line's loads keep their record with or without a submittal (Validate reads them).
    let on_oneline: BTreeSet<String> = loads.iter().map(|l| l.tag.to_ascii_uppercase()).collect();
    for p in sp.mep.panel_schedules.iter().take(MAX_EQUIPMENT_LOADS) {
        for c in &p.circuits {
            let up = c.description.to_ascii_uppercase();
            let Some(tag) = up.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-').find(|w| {
                w.split_once('-').is_some_and(|(a, n)| {
                    a.len() >= 2 && a.chars().all(|ch| ch.is_ascii_alphabetic()) && !n.is_empty() && n.chars().all(|ch| ch.is_ascii_digit())
                })
            }) else {
                continue;
            };
            let breaker = c.breaker.trim().trim_end_matches(['A', 'a']).trim();
            if breaker.parse::<f64>().is_err() || c.poles == 0 || loads.iter().any(|x| x.tag.eq_ignore_ascii_case(tag)) || candidates(tag).is_empty()
            {
                continue;
            }
            loads.push(equipsub::OnelineLoad { tag: tag.to_string(), feeder: String::new(), ocpd: format!("{breaker}A/{}P", c.poles) });
            branch_wire.insert(tag.to_string(), c.wire.trim().trim_start_matches('#').to_string());
            // Its circuit as the plans label it (`E-36,38`: a breaker of two poles takes two).
            let circuit = c.number.trim().parse::<u32>().ok().map(|n| {
                let ns: Vec<String> = (0..c.poles.clamp(1, 3)).map(|k| (n + 2 * k).to_string()).collect();
                format!("{}-{}", p.panel, ns.join(","))
            });
            branch_row.insert(tag.to_string(), (p.panel.clone(), circuit.unwrap_or_default()));
        }
    }
    if loads.is_empty() {
        return Ok(());
    }
    let cands: BTreeMap<String, Vec<(String, bool)>> = loads.iter().take(MAX_EQUIPMENT_LOADS).map(|l| (l.tag.clone(), candidates(&l.tag))).collect();
    // Each submittal's text, read once.
    let mut texts: BTreeMap<String, Option<String>> = BTreeMap::new();
    let disc = super::equipdisc::Rule::read();
    let mut rows: Vec<cadaddy_walk3d::EquipmentElectrical> = Vec::new();
    let mut asked = 0usize;
    let mut conflicts_all: Vec<(String, equipsub::Conflict)> = Vec::new();
    // Each load's lacks (where on the plans) and what was built for them.
    let mut lacks_of: BTreeMap<String, Vec<equipsub::Lack>> = BTreeMap::new();
    let mut built_lacks: Vec<String> = Vec::new();
    equipment_loads_read(
        &loads,
        &mut sp,
        &branch_row,
        &cands,
        &mut texts,
        read,
        &rule,
        &on_oneline,
        job,
        s,
        &mut asked,
        types,
        &branch_wire,
        &mut conflicts_all,
        &disc,
        &mut built_lacks,
        &mut lacks_of,
        &mut rows,
    )?;
    // Its load goes on its schedule row too, for the panel's and the feeder's totals after.
    let sent_back = |e: &cadaddy_walk3d::EquipmentElectrical| {
        let st = e.status.to_ascii_lowercase();
        st.contains("resubmit") || st.contains("rejected")
    };
    equipment_rows_onto_elements(&mut rows, &sent_back, &mut sp, job, s, &conflicts_all)?;
    // The connections missing around a unit, built beside it: each of its lacks counted corrected.
    let lack_built = |tag: &str| lacks_of.contains_key(tag) && rows.iter().any(|e| e.tag == tag && !sent_back(e));
    for (tag, lacks) in &lacks_of {
        if !lack_built(tag) {
            continue;
        }
        let n = conflicts_all.iter().filter(|(t, c)| t == tag && equipsub::LACK_CHECKS.contains(&c.check)).count().max(1);
        let what: Vec<&str> = lacks.iter().map(|l| l.check).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        job.add_conflict(
            StageName::BimBuild,
            &format!("Equipment {tag}: {} built beside it ({} placed)", what.join(", "), lacks.len()),
            "its submittal and the code call for them; the plans draw none within reach: built, inferred, the rule on each",
            2,
            vec!["Each object carries \"not on the drawings\" as its design value and the rule".into()],
            n,
            n,
        );
    }
    // The other circuits its submittal calls for: built as objects. (In the rooms, and the
    // hoistways, stairs and corridors traced apart from them.)
    let mut rooms: Vec<(String, String, Vec<cadaddy_geom::Vec2>)> = job_rooms(job).into_iter().map(|(n, l, o, _)| (n, l, o)).collect();
    for c in &sp.circulation {
        for [a, b] in c.rects.iter().take(1) {
            let o = vec![
                cadaddy_geom::Vec2::new(a[0], a[1]),
                cadaddy_geom::Vec2::new(b[0], a[1]),
                cadaddy_geom::Vec2::new(b[0], b[1]),
                cadaddy_geom::Vec2::new(a[0], b[1]),
            ];
            rooms.push((c.name.clone(), c.level.clone(), o));
        }
    }
    // A fire alarm control panel no label gave a circuit: the schedules' row described as it (Q6732).
    let fa_panel = super::coderules::fire_alarm_panel_circuit(&mut sp);
    if !fa_panel.is_empty() {
        let line = format!("  fire alarm control panel's circuit from the panel schedules: {}", fa_panel.join("; "));
        report_progress(s, json!({"step": "code places"}), &line);
        s.echo(line);
    }
    // A receptacle a panel schedule calls for in a code place, no plan draws: built.
    let (built_silent, no_room_silent) = super::coderules::silent_place_receptacles(&mut sp, &rooms);
    if !built_silent.is_empty() {
        let line = format!("  receptacles the schedules call for and no plan draws, built: {}", built_silent.join("; "));
        report_progress(s, json!({"step": "code places"}), &line);
        s.echo(line);
        job.add_finding(
            StageName::BimBuild,
            "Receptacles built from the panel schedules",
            &format!(
                "No plan draws these; the schedule calls for them and the code's place sets their type. Placed on a wall of the room, to be set in the field: {}",
                built_silent.join("; ")
            ),
            2,
            vec!["Check the spot; the design value and the rule are on each object".into()],
            None,
            false,
        );
    }
    if !no_room_silent.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Receptacle circuits with nothing drawn and no room found to build them in",
            &no_room_silent.join("; "),
            3,
            vec!["Say which room each is in".into()],
            None,
            false,
        );
    }
    let (mut built_extra, mut no_room_extra) = (Vec::new(), Vec::new());
    for e in rows.iter().filter(|e| !e.extra_circuits.is_empty()) {
        let (b, n) = equipsub::extra_circuit_tags(&mut sp, e, &rooms, &rule.cite);
        built_extra.extend(b);
        no_room_extra.extend(n);
    }
    if !built_extra.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Circuits equipment submittals call for, built as objects",
            &format!("The drawings have no circuit for these: {}", built_extra.join("; ")),
            2,
            vec!["Each needs a breaker and a circuit: the design value and the basis are on the object".into()],
            None,
            false,
        );
    }
    if !no_room_extra.is_empty() {
        job.add_finding(
            StageName::BimBuild,
            "Circuits equipment submittals call for, with no room found",
            &no_room_extra.join("; "),
            3,
            vec!["Say which room each is in".into()],
            None,
            false,
        );
    }
    // Every difference between a submittal and the drawings is an RFI (once) with both documents
    // cited (Q6646), the corrected ones too: what the model is built to meanwhile is its
    // assumption. What no correction settles (a fault current study) is a finding as well.
    let mut rfis = Vec::new();
    let corrected_tag = |tag: &str| rows.iter().any(|e| e.tag == tag && !e.correction_reason.is_empty());
    equipment_conflicts_asked(&conflicts_all, &mut sp, &lacks_of, &mut rfis, job, &corrected_tag, &lack_built)?;
    let line = format!(
        "  equipment connections: {} on the one-line and the panel schedules ({}); submittal data for {}; asked {asked}; conflicts {}: {}",
        rows.len(),
        rows.iter().map(|r| format!("{} {} {}", r.tag, r.drawing_ocpd, r.feeder)).collect::<Vec<_>>().join(", "),
        rows.iter().filter(|r| super::equipsub::has_data(r)).count(),
        conflicts_all.len(),
        conflicts_all.iter().map(|(t, c)| format!("{t} {}", c.check)).collect::<Vec<_>>().join(", ")
    );
    sp.mep.equipment_electrical = rows;
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    if !built_extra.is_empty() || !built_silent.is_empty() || !built_lacks.is_empty() {
        super::propfill::rebuild_devices(s, "bim_build")?;
    }
    report_progress(s, json!({"step": "equipment connections"}), &line);
    s.echo(line);
    let corrected = sp.mep.equipment_electrical.iter().filter(|e| !e.correction_reason.is_empty()).count();
    result["equipment_electrical"] =
        json!({"conflicts": conflicts_all.len(), "corrected": corrected, "rfis": rfis, "asked": asked, "built_beside": built_lacks});
    Ok(())
}

/// The equipment's connection rows onto their elements: the loads, the corrections the submittals make and the rows sent back (a step of [`equipment_step_reading`]).
pub(super) fn equipment_rows_onto_elements(
    rows: &mut [cadaddy_walk3d::EquipmentElectrical],
    sent_back: &dyn Fn(&cadaddy_walk3d::EquipmentElectrical) -> bool,
    sp: &mut cadaddy_walk3d::BuildingSpec,
    job: &mut GuidedJob,
    s: &mut Session,
    conflicts_all: &[(String, crate::cmd::equipsub::Conflict)],
) -> Result<()> {
    for e in rows.iter().filter(|e| !sent_back(e)) {
        let Some(va) = equipsub::submitted_va(e) else { continue };
        let word = equipsub::stem(&e.tag).unwrap_or_else(|| e.tag.to_ascii_uppercase());
        let row = sp.mep.panel_schedules.iter_mut().find(|p| p.panel.eq_ignore_ascii_case(&e.source_panel)).and_then(|p| {
            p.circuits.iter_mut().find(|c| {
                let d = c.description.to_ascii_uppercase();
                d.contains(&e.tag.to_ascii_uppercase()) || d.contains(&word)
            })
        });
        if let Some(was) = row.and_then(|c| equipsub::take_submitted_load(c, va)) {
            job.add_finding(
                StageName::BimBuild,
                &format!("Equipment {} load from its submittal: {va:.0} VA, the schedule prints {was:.0} VA", e.tag),
                &format!("{} ({})", e.tag, e.source),
                2,
                vec!["The printed load stays beside it on the schedule row".into()],
                None,
                false,
            );
        }
    }
    // What is corrected goes on its schedule row (the print beside it), priced.
    for e in rows.iter_mut().filter(|e| !e.correction_reason.is_empty()) {
        // (A protection corrected: the conductors alone change no row's breaker.)
        let new = e.max_ocpd_a.filter(|_| !e.corrected_ocpd.is_empty());
        let (Some((amps, poles)), Some(new)) = (equipsub::ocpd_of(&e.drawing_ocpd), new) else { continue };
        let word = equipsub::stem(&e.tag).unwrap_or_else(|| e.tag.to_ascii_uppercase());
        let row = sp.mep.panel_schedules.iter_mut().find(|p| p.panel.eq_ignore_ascii_case(&e.source_panel)).and_then(|p| {
            p.circuits.iter_mut().find(|c| {
                let d = c.description.to_ascii_uppercase();
                d.contains(&e.tag.to_ascii_uppercase()) || d.contains(&word)
            })
        });
        if let Some(c) = row {
            c.design_breaker = c.breaker.clone();
            c.breaker = format!("{new:.0}");
        }
        let change = s.execute(
            "estimate.change",
            &json!({"lines": [
                {"item": "Circuit breaker", "size": format!("{new:.0}A {poles}P"), "qty": 1},
                {"item": "Circuit breaker", "size": format!("{amps:.0}A {poles}P"), "qty": -1},
            ], "why": e.correction_reason}),
        );
        if let Some(c) = change.ok().filter(|c| c.get("unpriced").and_then(Value::as_u64) == Some(0)) {
            e.change_material = c.pointer("/totals/material").and_then(Value::as_f64);
            e.change_labor_hours = c.pointer("/totals/labor_hours").and_then(Value::as_f64);
        }
    }
    for e in rows.iter().filter(|e| !e.correction_reason.is_empty()) {
        let parts: Vec<&str> = [e.corrected_ocpd.as_str(), e.corrected_conductors.as_str(), e.corrected_conduit.as_str()]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect();
        let cost = e
            .change_material
            .map_or_else(|| " (change unpriced)".to_string(), |m| format!(" (change ${m:.2}, {:.2} h)", e.change_labor_hours.unwrap_or(0.0)));
        // Each of its conflicts the correction settles (all but a fault current study), counted
        // corrected (Q6216).
        let n = conflicts_all.iter().filter(|(t, c)| *t == e.tag && equipsub::CORRECTED_CHECKS.contains(&c.check)).count().max(1);
        job.add_conflict(
            StageName::BimBuild,
            &format!("Equipment {} built to its submittal: {}{cost}", e.tag, parts.join(", ")),
            &format!("{} [{}]", e.correction_reason, e.correction_rule),
            2,
            vec!["The drawings' values stay beside it on the schedule row and the record".into()],
            n,
            n,
        );
    }
    Ok(())
}

/// Each piece of equipment whose documents disagree (schedule, submittal, one-line): asked or recorded with the rule (a step of [`equipment_step_reading`]).
pub(super) fn equipment_conflicts_asked(
    conflicts_all: &[(String, crate::cmd::equipsub::Conflict)],
    sp: &mut cadaddy_walk3d::BuildingSpec,
    lacks_of: &BTreeMap<String, Vec<crate::cmd::equipsub::Lack>>,
    rfis: &mut Vec<String>,
    job: &mut GuidedJob,
    corrected_tag: &dyn Fn(&str) -> bool,
    lack_built: &dyn Fn(&str) -> bool,
) -> Result<()> {
    for (tag, c) in conflicts_all {
        let settled =
            (equipsub::CORRECTED_CHECKS.contains(&c.check) && corrected_tag(tag)) || (equipsub::LACK_CHECKS.contains(&c.check) && lack_built(tag));
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in format!("{tag}|{}|{}", c.check, c.message).bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        let id = format!("RFI-E{:08x}", h as u32);
        if !sp.rfis.iter().any(|r| r.id == id) && sp.rfis.len() < cadaddy_walk3d::rfi::MAX_RFIS {
            let kind = cadaddy_walk3d::RfiKind::EquipmentElectrical;
            let side = |w: &str| {
                let (document, says) = w.split_once(": ").unwrap_or((w, ""));
                cadaddy_walk3d::RfiSide { document: document.to_string(), says: says.to_string() }
            };
            // Where on the plans, for what is missing around a unit.
            let at = lacks_of.get(tag).filter(|_| equipsub::LACK_CHECKS.contains(&c.check)).and_then(|ls| ls.iter().find(|l| l.check == c.check));
            sp.rfis.push(cadaddy_walk3d::Rfi {
                id: id.clone(),
                kind: Some(kind),
                severity: kind.severity(),
                level: at.map(|l| l.level.clone()).unwrap_or_default(),
                at: at.map_or([0.0; 2], |l| [(l.lo[0] + l.hi[0]) / 2.0, (l.lo[1] + l.hi[1]) / 2.0]),
                about: format!("{tag} ({})", c.check),
                issue: format!("Submittal against the drawings: {}", c.message),
                assumed: if settled {
                    format!("The model is built to the submittal meanwhile ({}); the drawings' value is kept beside it until answered.", c.fix)
                } else {
                    "The model follows the submittal; the drawings' value is kept beside it until answered.".into()
                },
                proposed: Some(c.fix.clone()),
                topic: format!("equipment: {}", c.check),
                sides: vec![side(&c.drawings), side(&c.submittal)],
                ..cadaddy_walk3d::Rfi::default()
            });
            rfis.push(id);
        }
        if settled {
            continue;
        }
        job.add_conflict(
            StageName::BimBuild,
            &format!("Equipment {tag} ({}): {}", c.check, c.message),
            "its approved submittal differs from the drawings",
            2,
            vec![c.fix.clone()],
            1,
            0,
        );
    }
    Ok(())
}

/// Each equipment load the schedules list, onto its element: its row, panel and circuit, the loads it lacks (a step of [`equipment_step_reading`]).
pub(super) fn equipment_loads_read(
    loads: &[crate::cmd::equipsub::OnelineLoad],
    sp: &mut cadaddy_walk3d::BuildingSpec,
    branch_row: &BTreeMap<String, (String, String)>,
    cands: &BTreeMap<String, Vec<(String, bool)>>,
    texts: &mut BTreeMap<String, Option<String>>,
    read: &dyn Fn(&str) -> Option<String>,
    rule: &crate::cmd::coderules::CodeRule,
    on_oneline: &BTreeSet<String>,
    job: &mut GuidedJob,
    s: &mut Session,
    asked: &mut usize,
    types: &[crate::cmd::gearbuild::FeederType],
    branch_wire: &BTreeMap<String, String>,
    conflicts_all: &mut Vec<(String, crate::cmd::equipsub::Conflict)>,
    disc: &crate::cmd::equipdisc::Rule,
    built_lacks: &mut Vec<String>,
    lacks_of: &mut BTreeMap<String, Vec<crate::cmd::equipsub::Lack>>,
    rows: &mut Vec<cadaddy_walk3d::EquipmentElectrical>,
) -> Result<()> {
    for l in loads.iter().take(MAX_EQUIPMENT_LOADS) {
        let (description, source_panel) = equipsub::schedule_row(sp, &l.tag).unwrap_or_default();
        let source_panel = if source_panel.is_empty() { branch_row.get(&l.tag).map(|r| r.0.clone()).unwrap_or_default() } else { source_panel };
        let mut e = cadaddy_walk3d::EquipmentElectrical {
            tag: l.tag.clone(),
            description,
            source_panel,
            drawing_ocpd: l.ocpd.clone(),
            feeder: l.feeder.clone(),
            ..Default::default()
        };
        let mut scanned: Vec<String> = Vec::new();
        let mut named = false;
        let mut own_file = false;
        for (f, own) in cands.get(&l.tag).cloned().unwrap_or_default() {
            let name = std::path::Path::new(f.as_str()).file_name().map_or_else(|| f.to_string(), |n| n.to_string_lossy().to_string());
            let text = texts.entry(f.clone()).or_insert_with(|| read(f.as_str())).clone();
            let Some(text) = text else { continue };
            // Its own pages (those naming it) first; the whole file only when it is its own.
            let mine = equipsub::tag_pages(&text, &l.tag);
            if mine.is_empty() && !own {
                continue;
            }
            named = true;
            own_file |= own;
            if e.status.is_empty() {
                e.status = equipsub::review_status(&text);
            }
            // A submittal of several models: the tag's own (its item line), else the text's data:
            // its pages', then (its own file) the whole text's for what they don't say.
            let mut got = equipsub::submittal_for_model(&text, &l.tag).filter(equipsub::has_data).unwrap_or_else(|| equipsub::text_electrical(&mine));
            if own {
                equipsub::merge(&mut got, &equipsub::text_electrical(&text));
            }
            if equipsub::has_data(&got) {
                equipsub::merge(&mut e, &got);
                equipsub::text_notes(&mut e, if own { &text } else { &mine }, rule);
                e.source = format!("submittal {name}");
                break;
            }
            // Its own file with no data in its text: a scan, for an agent to read. A kind's
            // submittal that names it with no data on its pages (a cover's list, a motor's own
            // amps) is no scan.
            if own {
                scanned.push(name);
            }
        }
        // A kind's submittal that names no page of it, or names it with no data, isn't one to
        // check it against: nothing to say of it.
        if !on_oneline.contains(&l.tag.to_ascii_uppercase()) && (!named || (!own_file && !equipsub::has_data(&e))) {
            continue;
        }
        if !equipsub::has_data(&e) {
            let key = format!("equip:{}", l.tag.to_ascii_uppercase());
            // An agent's reading in this job, else the project's: `custom/equipment_electrical.<TAG>`.
            let told = job.rules.iter().find(|r| r.key == key).and_then(|r| serde_json::from_str::<Value>(&r.value).ok()).or_else(|| {
                let name = format!("equipment_electrical.{}", l.tag);
                let rules = s.doc().ok()?.project_rules.list_domain(cadaddy_doc::projrules::RuleDomain::Custom);
                let r = rules.iter().find(|r| r.key.eq_ignore_ascii_case(&name))?;
                serde_json::from_str::<Value>(&r.active.value).ok()
            });
            match told {
                Some(a) => equipsub::merge(&mut e, &equipsub::from_answer(&a)),
                None if !scanned.is_empty() => {
                    equipment_question(job, &l.tag, &e, &scanned);
                    *asked += 1;
                }
                None => {}
            }
        }
        // The checks: the drawings' feeder conductors and the source's fault current.
        let ft = types.iter().find(|t| t.tag.eq_ignore_ascii_case(&l.feeder));
        let afc = sp
            .mep
            .panel_schedules
            .iter()
            .find(|p| p.panel.eq_ignore_ascii_case(&e.source_panel))
            .and_then(|p| p.header.get("afc value"))
            .and_then(|v| v.replace([',', 'A', 'a'], "").trim().parse::<f64>().ok());
        // A branch circuit's wire (copper) where a panel schedule feeds it.
        let wire = branch_wire.get(&l.tag).filter(|w| !w.is_empty());
        let conductors = ft.map(|t| (t.size.as_str(), t.material.as_str())).or(wire.map(|w| (w.as_str(), "cu")));
        for c in equipsub::check(&e, conductors, afc, rule) {
            conflicts_all.push((l.tag.clone(), c));
        }
        // An approved submittal's values are what is built; not one sent back: the drawings' stay.
        let sent_back = e.status.to_ascii_lowercase().contains("resubmit") || e.status.to_ascii_lowercase().contains("rejected");
        if !sent_back {
            equipsub::correct(&mut e, conductors, rule);
        }
        // Around it on its plans (Q6646): its disconnect within sight, the service receptacle and
        // data connection its submittal asks for; what is missing is built beside it.
        if equipsub::has_data(&e) {
            let lacks = equipsub::lacking(sp, &e, rule, disc);
            if !lacks.is_empty() {
                conflicts_all.extend(equipsub::lack_conflicts(&e, &lacks, rule).into_iter().map(|c| (l.tag.clone(), c)));
                if !sent_back {
                    let circuit = branch_row.get(&l.tag).map(|r| r.1.clone());
                    built_lacks.extend(equipsub::build_lacking(sp, &e, &lacks, circuit.as_deref(), rule));
                }
                lacks_of.insert(l.tag.clone(), lacks);
            }
        }
        rows.push(e);
    }
    Ok(())
}

/// Equipment connections looked at, at most.
pub(super) const MAX_EQUIPMENT_LOADS: usize = 200;

/// The PDFs under `p` (a file, or a folder searched down a few levels), at most a few thousand.
pub(super) fn all_pdfs(p: &std::path::Path, out: &mut Vec<String>, depth: usize) {
    if out.len() >= 5_000 || depth > 6 {
        return;
    }
    if p.is_file() {
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdf")) {
            out.push(p.to_string_lossy().to_string());
        }
        return;
    }
    let Ok(rd) = std::fs::read_dir(p) else { return };
    let mut entries: Vec<std::path::PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for e in entries {
        all_pdfs(&e, out, depth + 1);
    }
}

/// A question for the agent: the electrical data of a load whose submittal is scanned (no text),
/// with the files to read; answered, the build checks the drawings against it. Its default keeps
/// the drawings' values, so a job on its own goes on.
pub(super) fn equipment_question(job: &mut GuidedJob, tag: &str, e: &cadaddy_walk3d::EquipmentElectrical, files: &[String]) {
    let text = format!("{EQUIP_QUESTION}{tag}");
    if job.stages.iter().flat_map(|st| &st.questions).any(|q| q.question.starts_with(&text)) {
        return;
    }
    let qid = job.next_qid(StageName::BimBuild);
    let q = Question {
        id: qid,
        stage: StageName::BimBuild,
        question: format!(
            "{text}: its submittal is scanned (no text). Read its electrical data from {} (the latest approved revision; the data sheet: volts/phase, nameplate or full-load amps, minimum circuit amps, the most protection it allows and fuse class, acceleration amps, HP/kW, the controller's SCCR; its notes: copper conductors only, the least wire size, a disconnect on or in the unit, a service receptacle or a data connection it asks for) and answer {{volts, phase, nameplate_a, fla, mca, max_ocpd_a, fuse_class, accel_a, hp, kw, sccr_a, copper_only, min_wire, unit_disconnect, needs_receptacle, needs_data, source: \"<file> p.<n>\"}}. The drawings give it {} on feeder {} from {}.",
            files.join("; "),
            if e.drawing_ocpd.is_empty() { "no protection read" } else { &e.drawing_ocpd },
            if e.feeder.is_empty() { "?" } else { &e.feeder },
            if e.source_panel.is_empty() { "?" } else { &e.source_panel }
        ),
        why: "An equipment connection follows its approved submittal: protection, conductors and the controller's short-circuit rating are checked against it".into(),
        choices: vec!["Keep the drawings' values".into()],
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: None,
            at: None,
            values: Some(json!({"equipment": tag, "files": files, "drawings": {"ocpd": e.drawing_ocpd, "feeder": e.feeder, "source": e.source_panel}})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some("Keep the drawings' values".into()),
        answer_schema: Some(json!({"type": "object", "properties": {
            "volts": {"type": "number"}, "phase": {"type": "number"}, "nameplate_a": {"type": "number"}, "fla": {"type": "number"}, "mca": {"type": "number"},
            "max_ocpd_a": {"type": "number"}, "fuse_class": {"type": "string"}, "accel_a": {"type": "number"}, "hp": {"type": "number"}, "kw": {"type": "number"},
            "sccr_a": {"type": "number"}, "copper_only": {"type": "boolean"}, "min_wire": {"type": "string"}, "unit_disconnect": {"type": "boolean"},
            "needs_receptacle": {"type": "boolean"}, "needs_data": {"type": "boolean"}, "source": {"type": "string"}}})),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Completeness,
    };
    job.add_question_to_worklist(&q);
    if let Some(st) = job.stage_mut(StageName::BimBuild) {
        st.questions.push(q);
    }
}

/// Gear submittals read, at most.
pub(super) const MAX_GEAR_SUBMITTALS: usize = 40;

/// What a gear question begins with (its tag follows), for its answer to be learned.
pub(super) const GEAR_QUESTION: &str = "Gear size: ";

/// A question for the agent: the size (and conduit entry) of gear the documents give but the job
/// couldn't read, with where to look; answered, the build lays the gear out with it. Its default
/// leaves the gear unplaced, so a job running on its own goes on.
pub(super) fn gear_question(job: &mut GuidedJob, tag: &str, pages: Vec<String>, files: &[String]) {
    let text = format!("{GEAR_QUESTION}{tag}");
    let asked = job.stages.iter().flat_map(|st| &st.questions).any(|q| q.question.starts_with(&text));
    if asked {
        return;
    }
    let qid = job.next_qid(StageName::BimBuild);
    let look = if pages.is_empty() { files.join("; ") } else { pages.join("; ") };
    let q = Question {
        id: qid,
        stage: StageName::BimBuild,
        question: format!(
            "{text}: its box size isn't in a table the job reads. Read it from {look} (its elevation or dimension drawing) and answer {{height_in, width_in, depth_in, feed: \"top\"|\"bottom\", top_entry_in?: [w, d], bottom_entry_in?: [w, d]}}"
        ),
        why: "The electrical room is laid out and each piece of gear checked (entry plates, lugs, working space) from its size; without it the gear stays out of the model".into(),
        choices: vec!["Leave unplaced".into()],
        evidence: Some(QuestionEvidence {
            crop_png_path: None,
            sheet: None,
            at: None,
            values: Some(json!({key::PANEL: tag, "pages": pages, "files": files})),
            handles: Vec::new(),
            tiled_crops: None,
            leftovers: Vec::new(),
        }),
        default: Some("Leave unplaced".into()),
        answer_schema: Some(json!({"type": "object", "properties": {
            "height_in": {"type": "number"}, "width_in": {"type": "number"}, "depth_in": {"type": "number"},
            "feed": {"type": "string"}, "top_entry_in": {"type": "array"}, "bottom_entry_in": {"type": "array"}}})),
        answer: None,
        answered_by: None,
        answered_at: None,
        kind: QuestionKind::Completeness,
    };
    job.add_question_to_worklist(&q);
    if let Some(st) = job.stage_mut(StageName::BimBuild) {
        st.questions.push(q);
    }
}
