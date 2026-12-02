//! BIM build: the lighting step: the luminaires' and controls' fields from the documents, the controls' links, the counts against the plans.

use super::*;
use cadaddy_mepfix::key;
use cadaddy_mepfix::kind::Kind;

/// The lighting step ([`super::lighting`]): each luminaire's product fields from its submittal,
/// else its fixture schedule row, else the specification's luminaire section, each with its
/// source; its controls (leg letters, 3-way mates, sensors; emergency and exit unswitched); and
/// every disagreement between the plans, the schedule, the submittal, the specification and the
/// energy code a review item of kind `conflict` citing both sides. The report: luminaires and
/// switches per level and per guest-room type against the plans' symbols, the conflicts by kind.
pub(super) fn lighting_step(s: &mut Session, job: &mut GuidedJob, pages: &[(String, cadaddy_doc::Drawing)], result: &mut Value) -> crate::Result<()> {
    use super::lighting::{self as lt, Conflict};
    let Ok((sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    let upf = if sp.units_per_foot.is_finite() && sp.units_per_foot > 0.0 { sp.units_per_foot } else { 12.0 };
    let (mut types, mut no_subs) = (sp.mep.fixture_schedule.clone(), result["fixture_schedule_no_substitutions"].as_bool().unwrap_or(false));
    if types.is_empty() {
        (types, no_subs) = fixture_schedule(pages, &|_| true, &plan_device_tags(job));
    }
    let (spec_light, control_lines, spec_says, submitted, submitted_qty, submittal_name) = lighting_documents(job, result, &types);
    let (on_plans, field_conflicts, lums, ctrls, others, handles, given_row, header_says) =
        lighting_fields_onto_elements(s, &types, &submittal_name, &spec_says, result)?;
    // The documents against each other: the types, each type's fields.
    let read = read_luminaires(job);
    let mut conflicts: Vec<Conflict> = lt::type_conflicts(&lt::TypeCheck {
        schedule: &types,
        submitted: &submitted,
        on_plans: &on_plans,
        read: &read,
        submitted_qty: &submitted_qty,
        submittal_name: &submittal_name,
    });
    for (ty, (named, why, doc, hs)) in &header_says {
        let Some(row) = types.iter().find(|t| &t.tag == ty) else { continue };
        conflicts.push(lt::header_conflict(ty, named, why, doc, row, hs));
    }
    for (ty, fcs) in &field_conflicts {
        let mut cs = lt::field_conflicts(ty, fcs, on_plans.get(ty).map_or(&[][..], Vec::as_slice));
        if no_subs {
            for c in cs.iter_mut().filter(|c| c.topic == "maker" || c.topic == "catalog number") {
                c.issue.push_str("; the schedule's notes allow no substitutions unless approved");
            }
        }
        conflicts.extend(cs);
    }
    // The controls.
    let mut codes: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for p in &sp.mep.panel_schedules {
        for c in &p.circuits {
            codes.insert((p.panel.to_ascii_uppercase(), c.number.clone()), c.protection.clone());
        }
    }
    let emergency: BTreeMap<String, lt::Emergency> = types.iter().filter_map(|t| Some((t.tag.clone(), lt::emergency_type(t)?))).collect();
    let plans = "the electrical plans";
    let emergency_circuits = lt::emergency_circuits(&sp);
    let links = lt::link_controls(
        &lums,
        &ctrls,
        &others,
        &lt::ControlDocs { codes: &codes, emergency: &emergency, emergency_circuits: &emergency_circuits, plans },
    );
    conflicts.extend(links.conflicts.iter().cloned());
    // Sensors the energy code or the specification asks for, and guest rooms' master controls.
    let rule = lt::sensor_rule();
    let year = {
        let d = s.doc()?;
        let mut texts: Vec<String> =
            pages.iter().flat_map(|(_, p)| cadaddy_mepfix::sheet_facts::texts(p).into_iter().map(|t| t.value)).take(500_000).collect();
        let mut y = lt::energy_code_year(texts.iter().map(String::as_str));
        if y.is_none() {
            texts = cadaddy_mepfix::sheet_facts::texts(d).into_iter().map(|t| t.value).take(2_000_000).collect();
            y = lt::energy_code_year(texts.iter().map(String::as_str));
        }
        if y.is_none() {
            for disc in ["G", "A"] {
                let pg = non_plan_pages(job, disc);
                y = lt::energy_code_year(
                    pg.iter()
                        .flat_map(|(_, p)| cadaddy_mepfix::sheet_facts::texts(p).into_iter().map(|t| t.value))
                        .collect::<Vec<_>>()
                        .iter()
                        .map(String::as_str),
                );
                if y.is_some() {
                    break;
                }
            }
        }
        y
    };
    let units: BTreeMap<String, String> = sp
        .unit_instances
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Some((i.get("number")?.as_str()?.trim().to_ascii_uppercase(), i.get("type").and_then(Value::as_str).unwrap_or_default().to_string()))
        })
        .collect();
    let rooms: Vec<lt::SensorRoom> = job_rooms(job)
        .into_iter()
        .filter(|(_, _, _, n)| !n.is_empty())
        .map(|(name, level, _, number)| {
            let unit_type = units.get(&number.to_ascii_uppercase()).cloned().filter(|t| !t.is_empty());
            lt::SensorRoom { number: number.to_ascii_uppercase(), name, level: level_key(&level), unit_type }
        })
        .collect();
    let spec_spaces = lt::spec_sensor_spaces(&rule, &control_lines);
    conflicts.extend(lt::sensor_conflicts(&rule, year.as_deref(), &spec_spaces, &rooms, &lums, &ctrls, plans));
    // The enlarged unit plans against the floor plans (read when the typical rooms were stamped).
    let diffs: Vec<lt::PlanDiff> =
        result["typical_plan_diffs"].as_array().into_iter().flatten().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect();
    conflicts.extend(lt::plan_diff_conflicts(&diffs));
    lighting_links_written(s, &links, &ctrls, &handles, &control_lines)?;
    // What the documents answer themselves (an approved substitution, a copied page header, a
    // code minimum exceeded, Q6653) is recorded, never asked.
    let (records, conflicts): (Vec<Conflict>, Vec<Conflict>) = conflicts.into_iter().partition(|c| c.record);
    let per_record = lt::by_topic(&records);
    for (topic, n) in &per_record {
        let mine: Vec<&Conflict> = records.iter().filter(|c| &c.topic == topic).collect();
        let shown: Vec<String> = mine.iter().take(6).map(|c| c.issue.clone()).collect();
        let more = if mine.len() > shown.len() { format!(" (and {} more)", mine.len() - shown.len()) } else { String::new() };
        job.add_finding(
            StageName::BimBuild,
            &format!("Lighting records, {topic}: {n}: {}{more}", shown.join("; ")),
            "the documents answer these themselves: recorded, not a question for the design team",
            1,
            Vec::new(),
            None,
            false,
        );
    }
    // Every conflict a review item (an RFI of kind `conflict`): this build's replace the last
    // build's open ones; answered ones stay.
    let Ok((mut sp, true)) = super::bspec::current(s, "bim_build") else { return Ok(()) };
    sp.rfis.retain(|r| {
        let ours = r.kind == Some(cadaddy_walk3d::RfiKind::Lighting)
            || (r.kind == Some(cadaddy_walk3d::RfiKind::Conflict) && r.topic.starts_with("lighting:"));
        !(ours && r.status == cadaddy_walk3d::RfiStatus::Open)
    });
    let per_topic = lt::by_topic(&conflicts);
    let mut kept: BTreeMap<&str, usize> = BTreeMap::new();
    let mut rfis = 0usize;
    for c in &conflicts {
        let n = kept.entry(c.topic.as_str()).or_default();
        *n += 1;
        if *n > lt::MAX_PER_TOPIC || sp.rfis.len() >= cadaddy_walk3d::rfi::MAX_RFIS {
            continue;
        }
        let mut r = c.to_rfi("lighting");
        r.at = c.at.map_or([0.0, 0.0], |p| [p[0] * upf, p[1] * upf]);
        if !sp.rfis.iter().any(|x| x.id == r.id) {
            sp.rfis.push(r);
            rfis += 1;
        }
    }
    // One job finding per kind of conflict; a field the documents disagree on is built with the
    // approved submittal's value, the schedule's kept beside it (corrected for the field).
    let field_topics: BTreeSet<&str> = lt::FIELDS.iter().map(|(_, l)| *l).collect();
    for (topic, n) in &per_topic {
        let mine: Vec<&Conflict> = conflicts.iter().filter(|c| &c.topic == topic).collect();
        let shown: Vec<String> = mine.iter().take(6).map(|c| c.issue.clone()).collect();
        let more = if mine.len() > shown.len() { format!(" (and {} more)", mine.len() - shown.len()) } else { String::new() };
        let fix = mine.first().map(|c| c.fix.clone()).unwrap_or_default();
        let fixed = if field_topics.contains(topic.as_str()) { *n } else { 0 };
        job.add_conflict(
            StageName::BimBuild,
            &format!("Lighting conflicts, {topic}: {n}: {}{more}", shown.join("; ")),
            if fixed > 0 {
                "the lighting documents disagree: each luminaire is built with the approved submittal's value, the schedule's kept beside it as the design value (tradepractice.json G-DOC-ORDER)"
            } else {
                "the lighting documents disagree"
            },
            1,
            vec![fix],
            *n,
            fixed,
        );
    }
    s.doc_mut()?.building_spec = Some(sp.to_json()).into();
    s.touch();
    let (by_level, by_type) = lighting_counts(job, result, &lums, &ctrls, &units);
    let line = format!(
        "  lighting: fixture schedule {} types ({}){}; luminaires given their row {given_row}; on the plans {:?}; controls {:?}; unswitched {}; 3-way pairs {}; energy code {}; conflicts {} ({rfis} review items): {:?}",
        types.len(),
        types.iter().map(|t| t.tag.as_str()).collect::<Vec<_>>().join(", "),
        if no_subs { ", no substitutions" } else { "" },
        on_plans.iter().map(|(k, v)| (k.clone(), v.len())).collect::<BTreeMap<_, _>>(),
        links.tally,
        links.unswitched.len(),
        links.three_way_with.len() / 2,
        year.as_deref().unwrap_or("not named"),
        conflicts.len(),
        per_topic
    );
    report_progress(s, json!({"step": "lighting"}), &line);
    s.echo(line);
    result["lighting"] = json!({
        "types": types.len(),
        "luminaires": given_row,
        "on_plans": on_plans.iter().map(|(k, v)| (k.clone(), v.len())).collect::<BTreeMap<_, _>>(),
        "spec_section": spec_light.section,
        "energy_code": year,
        "controls": links.tally,
        "unswitched": links.unswitched.len(),
        "three_way": links.three_way_with.len(),
        "by_level": by_level,
        "by_unit_type": by_type,
        "conflicts": per_topic,
        "records": per_record,
        "review_items": rfis,
    });
    Ok(())
}

/// The specification's luminaire and lighting control sections read, and the luminaire submittals'
/// products by mark with their quantities (a step of [`lighting_step`]).
pub(super) fn lighting_documents(
    job: &GuidedJob,
    result: &Value,
    types: &[cadaddy_walk3d::FixtureType],
) -> (
    super::lighting::SpecLighting,
    Vec<(String, String)>,
    BTreeMap<&'static str, super::lighting::Said>,
    BTreeMap<String, (String, String, String)>,
    BTreeMap<String, (u32, String)>,
    String,
) {
    use super::lighting as lt;
    // The specification's luminaire and lighting control sections (`26 51 xx`, `26 09 xx`).
    let specs = job_specs(job);
    let mut spec_light = lt::SpecLighting::default();
    let mut control_lines: Vec<(String, String)> = Vec::new();
    for f in super::products::spec_files(&specs, &[]).into_iter().take(400) {
        let name = std::path::Path::new(&f).file_stem().map_or_else(|| f.clone(), |n| n.to_string_lossy().to_string());
        let digits: String = name.chars().filter(char::is_ascii_digit).take(6).collect();
        let (lum, ctl) = (digits.starts_with("2651"), digits.starts_with("2609"));
        if !lum && !ctl {
            continue;
        }
        let Ok(text) = crate::readfile::read(&f).map_err(|e| e.to_string()).and_then(|b| {
            if f.to_ascii_lowercase().ends_with(".pdf") {
                super::spec_import::pdf_text(&b, &f).map_err(|e| e.to_string())
            } else {
                String::from_utf8(b).map_err(|e| e.to_string())
            }
        }) else {
            continue;
        };
        if lum && spec_light.said.is_empty() {
            spec_light = lt::read_spec_lighting(&text, &name);
        }
        if ctl {
            control_lines.extend(text.lines().map(str::trim).filter(|l| !l.is_empty()).take(20_000).map(|l| (l.to_string(), name.clone())));
        }
    }
    let spec_says = spec_light.says();
    // The submittal's products by type (every type it has, on a plan or not).
    let mut submitted: BTreeMap<String, (String, String, String)> = BTreeMap::new();
    let mut submitted_qty: BTreeMap<String, (u32, String)> = BTreeMap::new();
    for (mark, p) in result["submittal_products"].as_object().into_iter().flatten() {
        let m = cadaddy_walk3d::marks::bare_mark(mark).to_ascii_uppercase();
        // A type is a short tag (`A`, `Q2`, `QX`); a word the reader took for one (a column's
        // heading, `QTY`) isn't (Q6745: the schedules' one rule).
        let word = cadaddy_mepfix::sheet_facts::no_schedule_mark(&m);
        if m.is_empty() || m.len() > 6 || m.contains(' ') || word {
            continue;
        }
        let g = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        // A luminaire's cut sheet, a scheduled type, or a product of a lighting package.
        let lighting = p.get("category").and_then(Value::as_str) == Some("luminaire")
            || types.iter().any(|t| t.tag == m)
            || g("doc").to_ascii_uppercase().contains("LIGHT");
        if !lighting {
            continue;
        }
        if let Some(q) = p.get("quantity").and_then(Value::as_u64).and_then(|q| u32::try_from(q).ok()) {
            submitted_qty.insert(m.clone(), (q, g("doc")));
        }
        submitted.insert(m, (g("manufacturer"), g("catalog_number"), g("doc")));
    }
    // The submittal the luminaires are in (its name without the page).
    let submittal_name = submitted
        .values()
        .map(|(_, _, doc)| doc.split(" p.").next().unwrap_or(doc).trim().to_string())
        .find(|d| !d.is_empty())
        .unwrap_or_else(|| "the submittals".to_string());
    (spec_light, control_lines, spec_says, submitted, submitted_qty, submittal_name)
}

/// Each luminaire and control element: its fields from the documents in order (schedule,
/// submittal, specification), with their sources, written onto it; the devices sorted for the
/// checks (a step of [`lighting_step`]).
pub(super) fn lighting_fields_onto_elements(
    s: &mut Session,
    types: &[cadaddy_walk3d::FixtureType],
    submittal_name: &str,
    spec_says: &BTreeMap<&'static str, super::lighting::Said>,
    result: &mut Value,
) -> Result<(
    BTreeMap<String, Vec<String>>,
    BTreeMap<String, Vec<super::lighting::FieldConflict>>,
    Vec<super::lighting::Dev>,
    Vec<super::lighting::Dev>,
    Vec<super::lighting::Dev>,
    BTreeMap<String, cadaddy_doc::Handle>,
    usize,
    BTreeMap<String, (String, String, String, Vec<String>)>,
)> {
    use super::lighting::{self as lt, Dev};
    use cadaddy_doc::props::{self, SourceKind};
    // Each luminaire: its fields from the documents in order, with their sources.
    let d = s.doc()?;
    let mut changes: Vec<(cadaddy_doc::Handle, props::Props)> = Vec::new();
    let doc_order = super::provenance::rule("G-DOC-ORDER");
    let mut on_plans: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut field_conflicts: BTreeMap<String, Vec<lt::FieldConflict>> = BTreeMap::new();
    let mut lums: Vec<Dev> = Vec::new();
    let mut ctrls: Vec<Dev> = Vec::new();
    let mut others: Vec<Dev> = Vec::new();
    let mut handles: BTreeMap<String, cadaddy_doc::Handle> = BTreeMap::new();
    let mut given_row = 0usize;
    // Each type's submittal page header its own cut sheet contradicts: (named, why, document,
    // its luminaires).
    let mut header_says: BTreeMap<String, (String, String, String, Vec<String>)> = BTreeMap::new();
    for (e, base) in super::elemprops::elements(d).take(2_000_000) {
        let kind = super::elemprops::reported_kind(e, base.clone());
        let is_lum = matches!(kind.as_str(), "luminaire" | "wall_luminaire" | "light_fixture");
        let is_ctl = matches!(kind.as_str(), "switch" | "3way_switch" | "dimmer" | "occupancy_sensor");
        let way_out = matches!(kind.as_str(), "exit_sign" | "emergency_light");
        if !is_lum && !is_ctl && !way_out && !super::elemprops::is_device_kind(&base) && base != Kind::Equipment {
            continue;
        }
        let mut store = props::read(&e.common.xdata);
        let text = |st: &props::Props, k: &str| st.get(k).filter(|p| p.has_value()).map(|p| p.text().trim().to_string()).unwrap_or_default();
        let mark = {
            let m = text(&store, key::TYPE_MARK);
            lt_type(if m.is_empty() { text(&store, "type") } else { m })
        };
        // An exit sign or emergency unit built by its own kind whose mark the fixture schedule
        // lists is one of the schedule's luminaires (Q6906): in the count, unswitched by its row,
        // never a scheduled type on no plan.
        let is_lum = is_lum || (way_out && !mark.is_empty() && types.iter().any(|t| t.tag == mark));
        let circuit = text(&store, key::CIRCUIT);
        let number = circuit.rsplit_once(['-', '/', '.']).map_or(String::new(), |(_, n)| n.trim().to_string());
        let hex = e.handle.hex();
        let dv = Dev {
            h: hex.clone(),
            room: text(&store, key::ROOM).to_ascii_uppercase(),
            leg: text(&store, key::SWITCH_LEG).to_ascii_lowercase(),
            mark: mark.clone(),
            kind: kind.to_string(),
            dimming: text(&store, key::DIMMING),
            product: format!(
                "{} {} {} {} {}",
                text(&store, "product"),
                text(&store, "configuration"),
                text(&store, "required_features"),
                text(&store, key::DEVICE_TYPE),
                text(&store, "catalog_number")
            )
            .to_ascii_uppercase(),
            circuit: (text(&store, key::PANEL).to_ascii_uppercase(), number),
            // Its level (a built device's is the level it was made on).
            level: level_key(&{
                let l = text(&store, key::LEVEL);
                if l.is_empty() { super::bspec::made_level(e).unwrap_or_default() } else { l }
            }),
            at: {
                let v: Vec<f64> = text(&store, "location").split(',').filter_map(|x| x.trim().parse::<f64>().ok()).collect();
                (v.len() >= 2).then(|| [v[0], v[1]])
            },
        };
        handles.insert(hex.clone(), e.handle);
        if is_ctl {
            ctrls.push(dv);
            continue;
        }
        if !is_lum {
            if !dv.leg.is_empty() {
                others.push(dv);
            }
            continue;
        }
        if mark.is_empty() {
            lums.push(dv);
            continue;
        }
        on_plans.entry(mark.clone()).or_default().push(hex.clone());
        lums.push(dv);
        let Some(row) = types.iter().find(|t| t.tag == mark) else { continue };
        given_row += 1;
        // A submittal page header its own cut sheet contradicts (Q6336): not built, a conflict.
        if let Some(h) = store.get("submittal_header").filter(|p| p.has_value() && p.source.kind == SourceKind::Submittal) {
            let entry = header_says.entry(mark.clone()).or_insert_with(|| {
                (h.text().trim().to_string(), h.note.clone().unwrap_or_default(), h.source.doc.clone().unwrap_or_default(), Vec::new())
            });
            entry.3.push(hex.clone());
        }
        let before = store.clone();
        // Its documents' fields, its schedule row's own (shared with `bim.props.fill`, Q6590).
        let fcs = lt::apply_row(&mut store, row, spec_says, submittal_name, &doc_order.id);
        if store != before {
            changes.push((e.handle, store));
        }
        if !fcs.is_empty() {
            field_conflicts.entry(mark).or_insert(fcs);
        }
    }
    let d = s.doc_mut()?;
    for (h, store) in &changes {
        let _ = d.modify_entity(*h, |e| e.common.xdata = props::write(&e.common.xdata, store).into());
    }
    // The luminaires' boxes follow what their rows and submittals now say of how they mount (a
    // recessed or canless type has its own junction box).
    if !changes.is_empty() && d.embedded.contains_key(super::mepatoms::INDEX_FILE) {
        let (gone, needed) = super::mepatoms::build::sync_luminaire_boxes(d);
        result["luminaire_boxes_removed"] = json!(gone);
        result["luminaire_boxes_needed"] = json!(needed);
    }
    Ok((on_plans, field_conflicts, lums, ctrls, others, handles, given_row, header_says))
}

/// The controls' links onto the elements, both ways: each luminaire's controls and each control's
/// luminaires, with the power pack the specification calls for (a step of [`lighting_step`]).
pub(super) fn lighting_links_written(
    s: &mut Session,
    links: &super::lighting::Links,
    ctrls: &[super::lighting::Dev],
    handles: &BTreeMap<String, cadaddy_doc::Handle>,
    control_lines: &[(String, String)],
) -> Result<()> {
    use super::lighting as lt;
    use cadaddy_doc::props::{self, Prop, Source, SourceKind};
    // The links onto the elements: both ways.
    let d = s.doc()?;
    let mut writes: Vec<(cadaddy_doc::Handle, props::Props)> = Vec::new();
    let joined = |v: &[String]| v.iter().take(60).cloned().collect::<Vec<_>>().join(", ");
    let ctrl_hexes: BTreeSet<&String> = ctrls.iter().map(|c| &c.h).collect();
    // What the specification's lighting control section says powers its sensors (a separate
    // power pack, Q6352): on each sensor, for the power pack rule.
    let spec_pack = super::powerpacks::spec_says(&super::powerpacks::rule(), control_lines);
    let sensor_hexes: BTreeSet<&String> =
        ctrls.iter().filter(|c| matches!(c.kind.as_str(), "occupancy_sensor" | "vacancy_sensor")).map(|c| &c.h).collect();
    let linked: BTreeSet<&String> =
        links.control.keys().chain(links.controls.keys()).chain(links.three_way_with.keys()).chain(ctrl_hexes.iter().copied()).collect();
    for hex in linked {
        let Some(h) = handles.get(hex) else { continue };
        let Some(e) = d.model.get(*h) else { continue };
        let mut st = props::read(&e.common.xdata);
        let before = st.clone();
        let put = |st: &mut props::Props, k: &str, v: String, src: Source| {
            if !v.is_empty() && !st.get(k).is_some_and(|o| o.source.kind == SourceKind::User) {
                st.set(k, Prop::new(v, src));
            }
        };
        if let Some((text, kind, doc, _)) = links.control.get(hex) {
            put(&mut st, "control", text.clone(), if doc.is_empty() { Source::computed() } else { Source::from_doc(*kind, doc) });
        }
        let by_plan = Source::from_doc(SourceKind::Print, "switch leg letters on the plans");
        if let Some(v) = links.controlled_by.get(hex) {
            put(&mut st, "controlled_by", joined(v), by_plan.clone());
        }
        if let Some(v) = links.controls.get(hex) {
            put(&mut st, "controls", joined(v), by_plan.clone());
        }
        if let Some(v) = links.three_way_with.get(hex) {
            put(&mut st, "three_way_with", joined(v), by_plan.clone());
        }
        if let Some(why) = links.unswitched.get(hex) {
            put(&mut st, "unswitched", "yes".into(), Source::from_doc(SourceKind::Schedule, why));
        }
        // A control's catalog number its legend line names (no submittal for it).
        if links.controls.contains_key(hex) || links.three_way_with.contains_key(hex) || ctrl_hexes.contains(hex) {
            let ty = st.get("type").filter(|p| p.has_value() && p.source.kind == SourceKind::Print).map(|p| p.text());
            if let Some(cat) = ty.as_deref().and_then(lt::legend_catalog)
                && st.get("catalog_number").is_none_or(|p| !p.has_value())
            {
                put(&mut st, "catalog_number", cat, Source::from_doc(SourceKind::Legend, &format!("the legend: {}", ty.unwrap_or_default())));
            }
        }
        if let Some(why) = links.emergency.get(hex) {
            put(&mut st, "emergency", "yes".into(), Source::from_doc(SourceKind::Schedule, why));
        }
        if let Some(line) = spec_pack.as_ref().filter(|_| sensor_hexes.contains(hex)) {
            put(&mut st, super::powerpacks::CONTROL_POWER, "power pack".into(), Source::from_doc(SourceKind::Spec, line));
        }
        if st != before {
            writes.push((*h, st));
        }
    }
    let d = s.doc_mut()?;
    for (h, st) in &writes {
        let _ = d.modify_entity(*h, |e| e.common.xdata = props::write(&e.common.xdata, st).into());
    }
    Ok(())
}

/// The luminaires and controls the plans' symbols give against the built ones, by level, by typical
/// room and by unit type (a step of [`lighting_step`]).
pub(super) fn lighting_counts(
    job: &GuidedJob,
    result: &Value,
    lums: &[super::lighting::Dev],
    ctrls: &[super::lighting::Dev],
    units: &BTreeMap<String, String>,
) -> (BTreeMap<String, Value>, BTreeMap<String, Value>) {
    use super::lighting::Dev;
    // The report: luminaires and switches per level and per guest-room type against the plans'
    // symbols, and the conflicts by kind.
    let is_lum_kind = |k: &str| k.contains("luminaire") || k.contains("light fixture") || k == "light";
    let is_ctl_kind = |k: &str| k.contains("switch") || k.contains("dimmer") || k.contains("sensor");
    let mut symbols: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for dv in &job.devices {
        let k = device_kind_of(dv).to_ascii_lowercase();
        let e = symbols.entry(level_key(&dv.level)).or_default();
        if is_lum_kind(&k) {
            e.0 += 1;
        } else if is_ctl_kind(&k) {
            e.1 += 1;
        }
    }
    let mut built: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for l in lums {
        built.entry(l.level.clone()).or_default().0 += 1;
    }
    for c in ctrls {
        built.entry(c.level.clone()).or_default().1 += 1;
    }
    // Each guest-room type's enlarged views' luminaires and controls (the typical rooms' table),
    // and so what each level's typical rooms should hold.
    let mut views: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for t in result["devices"]["unit_devices"].as_array().into_iter().flatten() {
        let Some(name) = t.get("unit_type").and_then(Value::as_str) else { continue };
        let mut n = (0usize, 0usize);
        for (k, v) in t.get("kinds").and_then(Value::as_object).into_iter().flatten() {
            let c = v.get("sheets").and_then(Value::as_u64).map_or(0, |c| usize::try_from(c).unwrap_or(0));
            if is_lum_kind(k) {
                n.0 += c;
            } else if is_ctl_kind(k) {
                n.1 += c;
            }
        }
        views.insert(name.to_string(), n);
    }
    let room_level: BTreeMap<String, String> = job_rooms(job)
        .into_iter()
        .filter(|r| !r.3.is_empty())
        .map(|(_, level, _, number)| (number.to_ascii_uppercase(), level_key(&level)))
        .collect();
    let mut typical: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (number, t) in units {
        if let (Some(level), Some(v)) = (room_level.get(number), views.get(t)) {
            let e = typical.entry(level.clone()).or_default();
            e.0 += v.0;
            e.1 += v.1;
        }
    }
    let in_units = |d: &Dev| units.contains_key(&d.room);
    let mut built_units: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for l in lums.iter().filter(|d| in_units(d)) {
        built_units.entry(l.level.clone()).or_default().0 += 1;
    }
    for c in ctrls.iter().filter(|d| in_units(d)) {
        built_units.entry(c.level.clone()).or_default().1 += 1;
    }
    let levels: BTreeSet<&String> = symbols.keys().chain(built.keys()).collect();
    let by_level: BTreeMap<String, Value> = levels
        .into_iter()
        .map(|l| {
            let (sl, sc) = symbols.get(l).copied().unwrap_or_default();
            let (bl, bc) = built.get(l).copied().unwrap_or_default();
            let (tl, tc) = typical.get(l).copied().unwrap_or_default();
            let (ul, uc) = built_units.get(l).copied().unwrap_or_default();
            (
                l.clone(),
                json!({
                    "luminaires": bl, "switches": bc,
                    "plan_luminaire_symbols": sl, "plan_switch_symbols": sc,
                    "guest_rooms": {"luminaires": ul, "switches": uc, "enlarged_views_luminaires": tl, "enlarged_views_switches": tc},
                }),
            )
        })
        .collect();
    // Per guest-room type: each room's luminaires and controls (fewest..most), the rooms.
    let mut per_room: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for l in lums {
        if !l.room.is_empty() {
            per_room.entry(l.room.clone()).or_default().0 += 1;
        }
    }
    for c in ctrls {
        if !c.room.is_empty() {
            per_room.entry(c.room.clone()).or_default().1 += 1;
        }
    }
    let mut by_type: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for (number, t) in units {
        by_type.entry(t.clone()).or_default().push(per_room.get(number).copied().unwrap_or_default());
    }
    let by_type: BTreeMap<String, Value> = by_type
        .into_iter()
        .map(|(t, v)| {
            let range = |f: fn(&(usize, usize)) -> usize| json!([v.iter().map(f).min().unwrap_or(0), v.iter().map(f).max().unwrap_or(0)]);
            let (vl, vc) = views.get(&t).copied().unwrap_or_default();
            (
                t,
                json!({
                    "rooms": v.len(), "luminaires": range(|x| x.0), "switches": range(|x| x.1),
                    "views_luminaires": vl, "views_switches": vc,
                    "rooms_without_luminaires": v.iter().filter(|x| x.0 == 0).count(),
                }),
            )
        })
        .collect();
    (by_level, by_type)
}

/// The luminaires the plans show of each type as the job read them, built or not.
pub(crate) fn read_luminaires(job: &GuidedJob) -> BTreeMap<String, u32> {
    let mut out: BTreeMap<String, u32> = BTreeMap::new();
    for d in job.devices.iter().filter(|d| matches!(device_kind_of(d), "luminaire" | "wall luminaire")) {
        let n = out.entry(super::lightsched::type_of(&d.tag)).or_default();
        *n = n.saturating_add(1);
    }
    out
}

/// A luminaire's type from its mark (`luminaire QX` → `QX`), a control's mark as printed.
pub(super) fn lt_type(mark: String) -> String {
    super::lightsched::type_of(&mark)
}

/// `bim.coderules`' receptacle circuits in GFCI places on breakers that aren't: `A-13 RCPT - ELEVATOR PIT (NEC 620.6 …)`.
pub(super) fn gfci_places(v: &Value) -> Vec<String> {
    v.get("gfci_circuits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| {
            let g = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or_default();
            format!("{}-{} {} ({})", g(key::PANEL), g(key::CIRCUIT), g("description"), g("rule"))
        })
        .collect()
}
